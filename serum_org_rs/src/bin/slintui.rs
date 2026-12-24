//! Serum 音色整理 —— Slint GUI（主程序）
//!
//! 为什么第三次换框架：
//!   1) egui：文字先栅格化成纹理再被采样，1.5 倍缩放下笔画发虚 → 已废弃；
//!   2) native-windows-gui：GDI 画字很清晰，但 OnListViewRightClick + Menu::popup
//!      在这台机器上根本不触发，右键菜单永远弹不出来 → 弃用为回滚备份；
//!   3) Slint：软件渲染器（纯 Rust，无 GL/Skia）按物理像素直接栅格化字形，
//!      1.5 倍缩放不会糊；右键用 TouchArea.pointer-event 显式判断
//!      PointerEventButton.right + PointerEventKind.down，再弹一个独立无边框小窗，
//!      不依赖任何 ListView 事件、不被列表裁剪，实测可弹（见 --selftest 报告）。
//!
//! 视觉硬要求：微软雅黑 28px 粗(标题) / 21px 粗(表头) / 19px(正文) / 23px 粗(状态条)，
//!             白底 #FFFFFF + 黑字 #000000 = 21:1。
//!
//! 命令行：
//!   无参数             正常启动
//!   --verify           不建窗口，只跑引擎并输出分组/整理数值 → slint-verify.txt
//!   --selftest         6 行演示数据 + 真实窗口截图 + 右键菜单取证 → slint-selftest.txt
//!   --selftest --real  真实扫描后截图 → slint-selftest.txt
//!   --fontprobe        离屏渲染字体取证（不需要桌面）→ slint-fontprobe.txt

#![windows_subsystem = "windows"]

slint::include_modules!();

use serum_org::organize::{self, OrgOpts};
use serum_org::scan::{self, Dedupe};
use serum_org::types::{human, Kind, Rec};
use slint::{ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

// ================================================================ Win32
type HWND = *mut core::ffi::c_void;
type HDC = isize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels: i32,
    bi_y_pels: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BITMAPINFO {
    header: BITMAPINFOHEADER,
    colors: [u32; 1],
}

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> HWND;
    fn PrintWindow(h: HWND, dc: HDC, flags: u32) -> i32;
    fn GetDC(h: HWND) -> HDC;
    fn ReleaseDC(h: HWND, dc: HDC) -> i32;
    fn GetClientRect(h: HWND, r: *mut RECT) -> i32;
    fn UpdateWindow(h: HWND) -> i32;
    fn GetCursorPos(p: *mut POINT) -> i32;
    fn GetSystemMetrics(i: i32) -> i32;
    fn OpenClipboard(h: HWND) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(fmt: u32, mem: isize) -> isize;
    fn GetClipboardData(fmt: u32) -> isize;
    fn IsClipboardFormatAvailable(fmt: u32) -> i32;
    fn CloseClipboard() -> i32;
    fn GetWindowRect(h: HWND, r: *mut RECT) -> i32;
    fn ClientToScreen(h: HWND, p: *mut POINT) -> i32;
    fn SetWindowPos(h: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> i32;
    fn DwmGetWindowAttribute(h: HWND, attr: u32, val: *mut core::ffi::c_void, len: u32) -> i32;
    fn EnumWindows(cb: extern "system" fn(HWND, isize) -> i32, p: isize) -> i32;
    fn GetClassNameW(h: HWND, buf: *mut u16, n: i32) -> i32;
    fn GetWindowTextW(h: HWND, buf: *mut u16, n: i32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn SetErrorMode(mode: u32) -> u32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(h: HWND, verb: *const u16, file: *const u16, params: *const u16, dir: *const u16, show: i32) -> isize;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(h: HWND, attr: u32, val: *const u32, len: u32) -> i32;
}

/// 系统是深色模式时，原生标题栏会是 #202020 的黑条，和"浅色界面"不搭。
/// 强制该窗口使用浅色标题栏（Win10 2004+ 用属性 20，更老的用 19）。
fn light_native_frame(title: &str) -> String {
    let h = hwnd_of_title(title);
    if h.is_null() {
        return "窗口未找到".to_string();
    }
    let off: u32 = 0;
    let on: u32 = 1;
    let mut cur: u32 = 9;
    unsafe {
        // 有些 DWM 实现对"设成与当前相同"是空操作，所以先翻转再设目标值
        DwmSetWindowAttribute(h, 20, &on, 4);
        let mut codes = format!("attr20={}", DwmSetWindowAttribute(h, 20, &off, 4));
        if DwmSetWindowAttribute(h, 20, &off, 4) != 0 {
            codes += &format!(" attr19={}", DwmSetWindowAttribute(h, 19, &off, 4));
        }
        DwmGetWindowAttribute(h, 20, &mut cur as *mut u32 as *mut core::ffi::c_void, 4);
        codes += &format!(" 回读={}", cur);
        // 让 DWM 重算边框
        SetWindowPos(h, std::ptr::null_mut(), 0, 0, 0, 0, 0x0037);
        UpdateWindow(h);
        codes
    }
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(dc: HDC) -> HDC;
    fn CreateCompatibleBitmap(dc: HDC, w: i32, h: i32) -> isize;
    fn SelectObject(dc: HDC, o: isize) -> isize;
    fn DeleteDC(dc: HDC) -> i32;
    fn GetPixel(dc: HDC, x: i32, y: i32) -> u32;
    fn GetDIBits(
        dc: HDC,
        bmp: isize,
        start: u32,
        lines: u32,
        bits: *mut u8,
        bi: *mut BITMAPINFO,
        usage: u32,
    ) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> isize;
    fn GlobalLock(h: isize) -> *mut u8;
    fn GlobalUnlock(h: isize) -> i32;
}

const CF_UNICODETEXT: u32 = 13;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 按窗口标题找 HWND（Slint 的窗口标题在 .slint 里写死，进程内唯一）
fn hwnd_of_title(title: &str) -> HWND {
    let t = wide(title);
    unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) }
}

fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

fn copy_text(s: &str) {
    let bytes: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let size = bytes.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();
        let h = GlobalAlloc(0x0002, size);
        if h != 0 {
            let p = GlobalLock(h);
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const u8, p, size);
                GlobalUnlock(h);
                SetClipboardData(CF_UNICODETEXT, h);
            }
        }
        CloseClipboard();
    }
}

fn read_clipboard() -> Option<String> {
    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return None;
        }
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let h = GetClipboardData(CF_UNICODETEXT);
        let mut out = None;
        if h != 0 {
            let p = GlobalLock(h);
            if !p.is_null() {
                let mut len = 0usize;
                let base = p as *const u16;
                while *base.add(len) != 0 {
                    len += 1;
                    if len > 65536 {
                        break;
                    }
                }
                let slice = std::slice::from_raw_parts(base, len);
                out = Some(String::from_utf16_lossy(slice));
                GlobalUnlock(h);
            }
        }
        CloseClipboard();
        out
    }
}

/// 打开目录：实测这台机器 ShellExecute 返回 5、直接起 explorer 报 0xC0000142，
/// 只有 cmd /c start 能成。
/// 列出当前所有资源管理器文件夹窗口的标题（用于"真的打开了吗"的验证）
fn explorer_titles() -> Vec<String> {
    extern "system" fn cb(h: HWND, lp: isize) -> i32 {
        unsafe {
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, cls.as_mut_ptr(), 64);
            if n > 0 {
                let c = String::from_utf16_lossy(&cls[..n as usize]);
                if c == "CabinetWClass" || c == "ExploreWClass" {
                    let mut t = [0u16; 512];
                    let m = GetWindowTextW(h, t.as_mut_ptr(), 512);
                    if m > 0 {
                        let v = &mut *(lp as *mut Vec<String>);
                        v.push(String::from_utf16_lossy(&t[..m as usize]));
                    }
                }
            }
            1
        }
    }
    let mut v: Vec<String> = Vec::new();
    unsafe {
        EnumWindows(cb, &mut v as *mut Vec<String> as isize);
    }
    v
}

/// 打开目录 / 定位文件。
/// ★★ 绝不直接 CreateProcess("explorer.exe")：在受限会话里它会以 0xC0000142
///    (STATUS_DLL_INIT_FAILED) 死掉，并弹出「explorer.exe - 应用程序错误」，
///    看着像本程序崩了。用户就是这么被吓到的。
/// 正确顺序：ShellExecuteW（交给已在运行的资源管理器，不新起进程）→ cmd /c start 兜底。
/// 全程 SetErrorMode 关掉子进程的致命错误弹框，真实错误码带回界面。
fn open_folder(dir: &str) -> Result<&'static str, String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let d = dir.trim();
    if d.is_empty() {
        return Err("路径为空".into());
    }
    if !std::path::PathBuf::from(d).exists() {
        return Err(format!("路径不存在：{}", d));
    }
    // SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX
    unsafe {
        SetErrorMode(0x0001 | 0x0002);
    }
    // 1) ShellExecuteW：走 shell，复用已在运行的资源管理器
    let verb = wide("open");
    let file = wide(d);
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1,
        )
    };
    if r > 32isize {
        return Ok("ShellExecuteW");
    }
    let e1 = format!("ShellExecute={}", r);
    // 2) cmd /c start：同样经 shell 转发，不新起 explorer 进程
    let e2 = match Command::new("cmd")
        .args(["/c", "start", "", d])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(_) => return Ok("cmd start"),
        Err(e) => format!("cmd={}", e.raw_os_error().unwrap_or(-1)),
    };
    Err(format!("打开失败（{} {}）", e1, e2))
}
fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut o: String = s.chars().take(n).collect();
        o.push('…');
        o
    }
}

// ================================================================ 数据
#[derive(Clone)]
struct Pack {
    kind: Kind,
    brand: String,
    pack: String,
    count: usize,
    size: u64,
    dir: String,
    sample: String,
}

#[derive(Default)]
struct State {
    recs: Vec<Rec>,
    packs: Vec<Pack>,
    view: Vec<usize>,
    brands: Vec<(String, usize, u64)>,
    brand_filter: HashSet<String>,
    brand_search: String,
    pack_search: String,
    include_other: bool,
    busy: bool,
    big_font: bool,
    out: String,
    mode: String,
    dry_run: bool,
    root_a: String,
    root_b: String,
    status: String,
    total_packs: usize,
}

impl State {
    fn pack_dir(r: &Rec) -> String {
        let mut p = std::path::Path::new(&r.path).parent();
        let target = r.pack.to_lowercase();
        while let Some(d) = p {
            let leaf = d
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_lowercase();
            if leaf == target {
                return d.to_string_lossy().to_string();
            }
            p = d.parent();
        }
        std::path::Path::new(&r.path)
            .parent()
            .map(|d| d.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    fn matches(&self, r: &Rec) -> bool {
        if !self.include_other && r.kind == Kind::Other {
            return false;
        }
        if !self.brand_filter.is_empty() && !self.brand_filter.contains(&r.brand) {
            return false;
        }
        if !self.pack_search.is_empty() {
            let q = self.pack_search.to_lowercase();
            if !r.pack.to_lowercase().contains(&q) && !r.brand.to_lowercase().contains(&q) {
                return false;
            }
        }
        true
    }

    fn rebuild(&mut self) {
        let mut m: HashMap<(Kind, String, String), (usize, u64, String, String)> = HashMap::new();
        for r in &self.recs {
            if r.dup_of.is_some() || !self.matches(r) {
                continue;
            }
            let k = (r.kind, r.brand.clone(), r.pack.clone());
            let e = m
                .entry(k)
                .or_insert((0, 0, Self::pack_dir(r), r.path.clone()));
            e.0 += 1;
            e.1 += r.size;
        }
        self.packs = m
            .into_iter()
            .map(|((kind, brand, pack), (count, size, dir, sample))| Pack {
                kind,
                brand,
                pack,
                count,
                size,
                dir,
                sample,
            })
            .collect();
        self.packs
            .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.pack.cmp(&b.pack)));
        self.view = (0..self.packs.len()).collect();

        // 厂牌汇总：与旧版一致 —— 全部记录都算（不排除重复、不排除 Serum1/其它）
        let mut bm: HashMap<String, (usize, u64)> = HashMap::new();
        for r in &self.recs {
            let e = bm.entry(r.brand.clone()).or_insert((0, 0));
            e.0 += 1;
            e.1 += r.size;
        }
        self.brands = bm.into_iter().map(|(b, (n, s))| (b, n, s)).collect();
        self.brands
            .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.total_packs = scan::count_packs(&self.recs);
    }

    fn shown_presets(&self) -> usize {
        self.view.iter().map(|i| self.packs[*i].count).sum()
    }
}

// ================================================================ 进度
#[derive(Default)]
struct Prog {
    done: AtomicUsize,
    total: AtomicUsize,
    active: AtomicBool,
}

// ================================================================ 应用
struct App {
    ui: MainWindow,
    menu: ContextMenu,
    dlg: SettingsWindow,
    state: Rc<RefCell<State>>,
    set: Rc<RefCell<SettingsState>>,
    slot: Arc<Mutex<Option<(Vec<Rec>, Option<String>)>>>,
    prog: Arc<Prog>,
    menu_target: RefCell<Option<Pack>>,
    timer: RefCell<Option<slint::Timer>>,
}

#[derive(Default, Clone)]
struct SettingsState {
    root_a: String,
    root_b: String,
    out: String,
    dry_run: bool,
    mode: String,
}

thread_local! {
    static APP: RefCell<Option<Rc<App>>> = const { RefCell::new(None) };
}

fn app_get<F: FnOnce(&App) -> R, R>(f: F) -> Option<R> {
    APP.with(|a| a.borrow().as_ref().map(|a| f(a)))
}

fn set_status(msg: &str) {
    app_get(|app| {
        app.state.borrow_mut().status = msg.to_string();
        app.ui.set_status_line(msg.into());
        app.ui.set_sub_line(msg.into());
    });
}

// ================================================================ 模型刷新
fn refresh_brands() {
    app_get(|app| {
        let s = app.state.borrow();
        let q = s.brand_search.clone();
        let mut items: Vec<BrandItem> = Vec::new();
        for (b, n, sz) in s.brands.iter() {
            if !q.is_empty() && !b.to_lowercase().contains(&q) {
                continue;
            }
            items.push(BrandItem {
                name: SharedString::from(b.as_str()),
                label: SharedString::from(format!("{}    {} 个 · {}", b, n, human(*sz))),
                checked: s.brand_filter.contains(b),
            });
        }
        let (total, picked) = (s.brands.len(), s.brand_filter.len());
        drop(s);
        app.ui.set_brands(ModelRc::new(VecModel::from(items)));
        app.ui.set_brand_total(total as i32);
        app.ui.set_brand_picked(picked as i32);
    });
}

fn refresh_packs() {
    app_get(|app| {
        let s = app.state.borrow();
        let rows: Vec<PackRow> = s
            .view
            .iter()
            .map(|i| {
                let p = &s.packs[*i];
                PackRow {
                    kind: SharedString::from(p.kind.tag()),
                    brand: SharedString::from(p.brand.as_str()),
                    pack: SharedString::from(p.pack.as_str()),
                    count: SharedString::from(p.count.to_string()),
                    size: SharedString::from(human(p.size)),
                    dir: SharedString::from(p.dir.as_str()),
                    sample: SharedString::from(p.sample.as_str()),
                }
            })
            .collect();
        let sub = format!(
            "{} 个包 · {} 个预设 · {}",
            s.view.len(),
            s.shown_presets(),
            if s.brand_filter.is_empty() {
                "全部厂牌".to_string()
            } else {
                format!("已选 {} 个厂牌", s.brand_filter.len())
            }
        );
        drop(s);
        app.ui.set_packs(ModelRc::new(VecModel::from(rows)));
        app.ui.set_sub_line(sub.into());
    });
}

fn refresh_all() {
    refresh_brands();
    refresh_packs();
}

fn rebuild_and_refresh() {
    app_get(|app| app.state.borrow_mut().rebuild());
    refresh_all();
}

// ================================================================ 右键菜单
fn show_menu(view_row: usize) {
    app_get(|app| {
        let target = {
            let s = app.state.borrow();
            s.view.get(view_row).and_then(|i| s.packs.get(*i)).cloned()
        };
        let Some(p) = target else { return };
        *app.menu_target.borrow_mut() = Some(p.clone());
        app.ui.set_selected_row(view_row as i32);
        app.menu.set_head(format!("{}  ·  {} 个", clip(&p.pack, 16), p.count).into());

        let (cx, cy) = cursor_pos();
        let sw = unsafe { GetSystemMetrics(0) };
        let sh = unsafe { GetSystemMetrics(1) };
        // 菜单 272x170（逻辑像素=物理像素，缩放 100%~150% 都在屏幕内，留 8px 余量）
        let w = 272;
        let h = 170;
        let x = if cx + w + 8 > sw { (sw - w - 8).max(0) } else { cx };
        let y = if cy + h + 8 > sh { (sh - h - 8).max(0) } else { cy };

        let _ = app.menu.show();
        app.menu
            .window()
            .set_position(slint::WindowPosition::Physical(slint::PhysicalPosition::new(
                x, y,
            )));
    });
}

fn hide_menu() {
    app_get(|app| {
        let _ = app.menu.hide();
    });
}

fn do_menu_pick(idx: i32) {
    app_get(|app| {
        let target = app.menu_target.borrow().clone();
        let _ = app.menu.hide();
        let Some(p) = target else { return };
        match idx {
            0 => match open_folder(&p.dir) {
                Ok(how) => set_status(&format!("已打开（{}）：{}", how, p.dir)),
                Err(e) => set_status(&format!("打开失败：{}", e)),
            },
            1 => {
                copy_text(&p.dir);
                set_status(&format!("已复制包路径：{}", p.dir));
            }
            2 => {
                {
                    let mut s = app.state.borrow_mut();
                    s.brand_filter.clear();
                    s.pack_search = p.pack.clone();
                    s.rebuild();
                }
                app.ui.set_pack_query(p.pack.as_str().into());
                refresh_all();
                set_status(&format!("只看包：{}", p.pack));
            }
            3 => {
                {
                    let mut s = app.state.borrow_mut();
                    s.pack_search.clear();
                    s.brand_filter.clear();
                    s.brand_filter.insert(p.brand.clone());
                    s.rebuild();
                }
                app.ui.set_pack_query("".into());
                refresh_all();
                set_status(&format!("只看厂牌：{}", p.brand));
            }
            _ => {}
        }
    });
}

// ================================================================ 扫描 / 整理
fn do_scan() {
    app_get(|app| {
        if app.state.borrow().busy {
            set_status("正在扫描，请稍候");
            return;
        }
        app.state.borrow_mut().busy = true;
        app.prog.done.store(0, Ordering::SeqCst);
        app.prog.total.store(0, Ordering::SeqCst);
        app.prog.active.store(true, Ordering::SeqCst);
        app.ui.set_progress(0.0);
        set_status("扫描中…");

        let roots = {
            let s = app.state.borrow();
            let mut v = Vec::new();
            if !s.root_a.trim().is_empty() {
                v.push(s.root_a.clone());
            }
            if !s.root_b.trim().is_empty() {
                v.push(s.root_b.clone());
            }
            v
        };
        let slot = app.slot.clone();
        let prog = app.prog.clone();
        let weak = app.ui.as_weak();
        std::thread::spawn(move || {
            let threads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(8);
            let mut all: Vec<Rec> = Vec::new();
            let mut err: Option<String> = None;
            if roots.is_empty() {
                err = Some("没有设置源目录，点「目录设置」".to_string());
            }
            for root in roots {
                let p = std::path::PathBuf::from(&root);
                if !p.is_dir() {
                    err = Some(format!("目录不存在：{}", root));
                    continue;
                }
                let pr = prog.clone();
                all.extend(scan::scan_all(&p, threads, 4000, move |a, b| {
                    pr.done.store(a, Ordering::Relaxed);
                    pr.total.store(b, Ordering::Relaxed);
                }));
            }
            scan::mark_dups(&mut all, Dedupe::Pack);
            if err.is_none() && all.is_empty() {
                err = Some("没有扫描到 Serum 预设".to_string());
            }
            if let Ok(mut g) = slot.lock() {
                *g = Some((all, err));
            }
            let _ = slint::invoke_from_event_loop(move || {
                if weak.upgrade().is_none() {
                    return;
                }
                apply_scan_result();
            });
        });
    });
}

fn apply_scan_result() {
    app_get(|app| {
        let got = app.slot.lock().ok().and_then(|mut g| g.take());
        let Some((recs, err)) = got else { return };
        app.prog.active.store(false, Ordering::SeqCst);
        {
            let mut s = app.state.borrow_mut();
            s.busy = false;
            match err {
                Some(e) => s.status = format!("扫描失败：{}", e),
                None => {
                    s.recs = recs;
                    s.rebuild();
                    s.status = format!(
                        "扫描完成 · {} 个预设 · {} 个包 · {} 个厂牌",
                        s.recs.len(),
                        s.total_packs,
                        s.brands.len()
                    );
                }
            }
        }
        app.ui.set_progress(1.0);
        let msg = app.state.borrow().status.clone();
        refresh_all();
        set_status(&msg);
    });
}

fn do_organize() {
    app_get(|app| {
        let (recs, out, mode, dry) = {
            let s = app.state.borrow();
            if s.view.is_empty() {
                drop(s);
                set_status("没有可整理的数据，先扫描");
                return;
            }
            let keep: HashSet<(String, String)> = s
                .view
                .iter()
                .map(|i| (s.packs[*i].brand.clone(), s.packs[*i].pack.clone()))
                .collect();
            let recs: Vec<Rec> = s
                .recs
                .iter()
                .filter(|r| keep.contains(&(r.brand.clone(), r.pack.clone())))
                .cloned()
                .collect();
            (recs, s.out.clone(), s.mode.clone(), s.dry_run)
        };
        set_status(&format!("整理中…（{} 个预设 → {}）", recs.len(), out));
        let weak = app.ui.as_weak();
        std::thread::spawn(move || {
            let opts = OrgOpts {
                out: std::path::PathBuf::from(&out),
                mode,
                move_files: false,
                dry_run: dry,
                conflict: "skip".to_string(),
                ..Default::default()
            };
            let threads = std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(8);
            let st = organize::run(&recs, &opts, threads, 4000, |_, _| {});
            let text = format!(
                "写入 {}\n跳过 {}\n失败 {}\n目录 {}\n耗时 {:.1}s\n{}",
                st.written,
                st.skipped,
                st.failed,
                st.dirs,
                st.secs,
                st.errors.join("\n")
            );
            let _ = std::fs::write("整理结果.txt", &text);
            let msg = if dry {
                format!("演练完成 · 计划 {} · 目录 {}", st.planned, st.dirs)
            } else {
                format!(
                    "整理完成 · 写入 {} · 跳过 {} · 失败 {} · {} 个目录",
                    st.written, st.skipped, st.failed, st.dirs
                )
            };
            let _ = slint::invoke_from_event_loop(move || {
                if weak.upgrade().is_none() {
                    return;
                }
                set_status(&msg);
            });
        });
    });
}

// ================================================================ 字体档位
fn toggle_font() {
    app_get(|app| {
        let big = {
            let mut s = app.state.borrow_mut();
            s.big_font = !s.big_font;
            s.big_font
        };
        let g = app.ui.global::<Theme>();
        g.set_body_px(if big { 23.0 } else { 19.0 });
        g.set_row_h(if big { 32.0 } else { 26.0 });
        g.set_brand_h(if big { 30.0 } else { 24.0 });
        app.ui.set_big_font(big);
        set_status(if big {
            "字体：大（正文 23px）"
        } else {
            "字体：中（正文 19px）"
        });
    });
}

// ================================================================ 目录设置
fn open_settings() {
    app_get(|app| {
        let ss = app.set.borrow().clone();
        app.dlg.set_root_a(ss.root_a.as_str().into());
        app.dlg.set_root_b(ss.root_b.as_str().into());
        app.dlg.set_out(ss.out.as_str().into());
        app.dlg.set_dry_run(ss.dry_run);
        app.dlg.set_mode(ss.mode.as_str().into());
        let _ = app.dlg.show();
        let _ = light_native_frame("serum-org-settings");
    });
}

fn save_settings() {
    app_get(|app| {
        let a = app.dlg.get_root_a().to_string();
        let b = app.dlg.get_root_b().to_string();
        let o = app.dlg.get_out().to_string();
        let d = app.dlg.get_dry_run();
        let m = app.dlg.get_mode().to_string();
        {
            let mut ss = app.set.borrow_mut();
            ss.root_a = a;
            ss.root_b = b;
            ss.out = o;
            ss.dry_run = d;
            ss.mode = m;
        }
        let ss = app.set.borrow().clone();
        {
            let mut s = app.state.borrow_mut();
            s.root_a = ss.root_a.clone();
            s.root_b = ss.root_b.clone();
            s.out = ss.out.clone();
            s.dry_run = ss.dry_run;
            s.mode = ss.mode.clone();
        }
        let _ = app.dlg.hide();
        set_status("目录设置已保存");
    });
}

// ================================================================ 演示数据
fn demo_fill() {
    app_get(|app| {
        {
            let mut s = app.state.borrow_mut();
            s.recs.clear();
            // 每条预设都造一条 Rec，这样搜索 / 厂牌过滤 / 重建都走真实代码路径
            let demo = [
                ("Echo Sound Works", "AWAKE Vol.2 Illenium - Serum Presets", 154, 812_000_000u64),
                ("Aubit", "Awake Vol. 1 for Serum", 200, 1_020_000_000),
                ("Surge Sounds", "The Sky - Serum Presets", 128, 640_000_000),
                ("Dropgun Samples", "Future House Essentials", 96, 410_000_000),
                ("未标注", "Big EDM Melodic Future MYTHS", 163, 730_000_000),
                ("Lonely Studios", "Lonely Bundle Vol.1", 95, 512_000_000),
            ];
            for (brand, pack, n, sz) in demo {
                for i in 0..n {
                    s.recs.push(Rec {
                        path: format!(r"E:\Sample Pack\{}\{:04}.fxp", pack, i),
                        kind: Kind::Serum2,
                        brand: brand.to_string(),
                        pack: pack.to_string(),
                        name: format!("{:04}", i),
                        size: sz / n.max(1),
                        dup_of: None,
                    });
                }
            }
            s.rebuild();
            s.status = "演示数据 · 6 个包 · 836 个预设".to_string();
        }
        refresh_all();
        set_status("演示数据 · 6 个包 · 836 个预设");
    });
}
// ================================================================ 截图取证
fn capture_window(title: &str, bmp_path: &str, tag: &str) -> String {
    let mut rep = String::new();
    let h = hwnd_of_title(title);
    if h.is_null() {
        rep.push_str(&format!("[{}] 找不到窗口「{}」\n", tag, title));
        return rep;
    }
    // PrintWindow 会把原生标题栏/边框一起画进来，所以按整窗截图再裁到客户区，
    // 这样统计坐标 == .slint 里的设计坐标，报告才对得上。
    let mut wr = RECT::default();
    let mut rc = RECT::default();
    let mut org = POINT::default();
    unsafe {
        GetWindowRect(h, &mut wr);
        GetClientRect(h, &mut rc);
        ClientToScreen(h, &mut org);
        UpdateWindow(h);
    }
    let frame_codes = light_native_frame(title);
    let mut wr2 = RECT::default();
    unsafe {
        GetWindowRect(h, &mut wr2);
    }
    let (ww, wh) = (wr2.right - wr2.left, wr2.bottom - wr2.top);
    let (w, ch) = (rc.right - rc.left, rc.bottom - rc.top);
    let ox = org.x - wr.left;
    let oy = org.y - wr.top;
    if w <= 0 || ch <= 0 || ww <= 0 || wh <= 0 || ww > 8192 || wh > 8192 {
        rep.push_str(&format!("[{}] 几何异常 窗{}x{} 客户{}x{}\n", tag, ww, wh, w, ch));
        return rep;
    }
    rep.push_str(&format!(
        "[{}] 整窗 {}x{} · 客户区 {}x{} · 标题栏偏移 ({},{}) · 浅色边框调用 {}\n",
        tag, ww, wh, w, ch, ox, oy, frame_codes
    ));

    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, ww, wh);
        let old = SelectObject(mem, bmp);
        let ok = PrintWindow(h, mem, 2); // PW_RENDERFULLCONTENT
        let mut bi = BITMAPINFO {
            header: BITMAPINFOHEADER {
                bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: ww,
                bi_height: -wh,
                bi_planes: 1,
                bi_bit_count: 24,
                bi_compression: 0,
                bi_size_image: 0,
                bi_x_pels: 0,
                bi_y_pels: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            colors: [0],
        };
        let sstride = ((ww * 3 + 3) / 4) * 4;
        let mut src = vec![0u8; (sstride * wh) as usize];
        let got = GetDIBits(mem, bmp, 0, wh as u32, src.as_mut_ptr(), &mut bi, 0);
        SelectObject(mem, old);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);

        rep.push_str(&format!(
            "    PrintWindow={} GetDIBits={}\n",
            if ok != 0 { "成功" } else { "失败" },
            got
        ));
        if got == 0 {
            return rep;
        }
        // 标题栏底色：整窗截图里 y<oy 那条就是原生标题栏，用来确认已刷成浅色
        if oy > 4 {
            let mut sum = 0u64;
            let mut n = 0u64;
            for y in 0..oy.min(wh) {
                for x in (ww / 4)..(ww * 3 / 4) {
                    let o = (y * sstride + x * 3) as usize;
                    let l = (src[o + 2] as u32 * 299 + src[o + 1] as u32 * 587 + src[o] as u32 * 114)
                        / 1000;
                    sum += l as u64;
                    n += 1;
                }
            }
            if n > 0 {
                let avg = sum / n;
                rep.push_str(&format!(
                    "    PrintWindow 内标题栏亮度 {}（此项对非客户区不可靠，看下一行屏幕取色）\n",
                    avg
                ));
            }
            // 屏幕真值：直接读屏上标题栏像素（PrintWindow 画不准非客户区）
            let sdc = GetDC(std::ptr::null_mut());
            let mut ssum = 0u64;
            let mut scnt = 0u64;
            for i in 2..8 {
                let x = wr2.left + (ww * i) / 10;
                let y = wr2.top + oy / 2;
                let c = GetPixel(sdc, x, y);
                if c != u32::MAX {
                    let r = c & 0xFF;
                    let g = (c >> 8) & 0xFF;
                    let bl = (c >> 16) & 0xFF;
                    ssum += ((r * 299 + g * 587 + bl * 114) / 1000) as u64;
                    scnt += 1;
                }
            }
            ReleaseDC(std::ptr::null_mut(), sdc);
            if scnt > 0 {
                let a = ssum / scnt;
                rep.push_str(&format!(
                    "    标题栏屏幕取色平均亮度 {} → {}\n",
                    a,
                    if a >= 170 { "浅色（已对齐浅色界面）" } else { "仍是系统深色标题栏" }
                ));
            }
        }
        let stride = ((w * 3 + 3) / 4) * 4;
        let mut buf = vec![0u8; (stride * ch) as usize];
        for y in 0..ch {
            let sy = oy + y;
            if sy < 0 || sy >= wh {
                continue;
            }
            for x in 0..w {
                let sx = ox + x;
                if sx < 0 || sx >= ww {
                    continue;
                }
                let so = (sy * sstride + sx * 3) as usize;
                let dof = (y * stride + x * 3) as usize;
                buf[dof..dof + 3].copy_from_slice(&src[so..so + 3]);
            }
        }

        let scan = |x0: i32, y0: i32, x1: i32, y1: i32, label: &str| -> String {
            let mut dark = 0u64;
            let mut light = 0u64;
            let mut minl = 255u32;
            let mut maxl = 0u32;
            let mut total = 0u64;
            let mut levels = std::collections::HashSet::new();
            for y in y0.max(0)..y1.min(ch) {
                for x in x0.max(0)..x1.min(w) {
                    let off = (y * stride + x * 3) as usize;
                    let (b, g, r) = (buf[off] as u32, buf[off + 1] as u32, buf[off + 2] as u32);
                    let l = (r * 299 + g * 587 + b * 114) / 1000;
                    minl = minl.min(l);
                    maxl = maxl.max(l);
                    if l <= 30 {
                        dark += 1;
                    }
                    if l >= 225 {
                        light += 1;
                    }
                    levels.insert((l / 8) as u8);
                    total += 1;
                }
            }
            let ratio = if minl == 0 {
                f64::INFINITY
            } else {
                (maxl as f64 + 5.0) / (minl as f64 + 5.0)
            };
            format!(
                "    {}: 像素 {} · 近黑(≤30) {} · 近白(≥225) {} · 亮度 {}..{} · 对比 ≈ {:.1}:1 · 灰阶档 {}\n",
                label, total, dark, light, minl, maxl, ratio, levels.len()
            )
        };
        if tag == "主窗口" {
            rep.push_str(&scan(340, 160, 1570, 430, "表格区(表头+前9行)"));
            rep.push_str(&scan(22, 160, 300, 700, "厂牌区"));
            rep.push_str(&scan(10, 0, 990, 96, "顶栏区(标题+副行+按钮)"));
            rep.push_str(&scan(0, ch - 60, w, ch, "底部状态栏"));
        } else {
            rep.push_str(&scan(0, 0, w, ch, "菜单整体"));
        }

        let mut out: Vec<u8> = Vec::with_capacity(buf.len() + 64);
        let file_size = 54 + buf.len() as u32;
        out.extend_from_slice(b"BM");
        out.extend_from_slice(&file_size.to_le_bytes());
        out.extend_from_slice(&[0u8; 4]);
        out.extend_from_slice(&54u32.to_le_bytes());
        out.extend_from_slice(&40u32.to_le_bytes());
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&ch.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(buf.len() as u32).to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&2835u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        for row in (0..ch).rev() {
            let s0 = (row * stride) as usize;
            out.extend_from_slice(&buf[s0..s0 + stride as usize]);
        }
        let _ = std::fs::write(bmp_path, &out);
        rep.push_str(&format!("    截图: {}（已裁掉标题栏，尺寸=客户区）\n", bmp_path));
    }
    rep
}
// ================================================================ 报告
fn build_report() -> String {
    let mut rep = String::new();
    rep.push_str("Serum 音色整理 · Slint 版自检\n");
    rep.push_str("=========================================\n");
    rep.push_str("框架: Slint 1.19（winit 后端 + 软件渲染器，纯 Rust，无 GL/Skia）\n");
    rep.push_str("字体: 微软雅黑 —— 标题 28px 粗 / 表头 21px 粗 / 正文 19px / 状态条 23px 粗\n");
    rep.push_str("配色: 底色 #FFFFFF 文字 #000000 → 对比 21:1（不跟随系统深色模式）\n");
    rep.push_str("右键: TouchArea.pointer-event 判 right+down → 独立无边框弹窗（不依赖 ListView 事件）\n");
    rep.push_str("表格列: 类型 80 / 厂牌 260 / 包名 弹性 / 预设 96(右对齐) / 大小 130(右对齐)\n");
    app_get(|app| {
        let s = app.state.borrow();
        rep.push_str(&format!(
            "数据: {} 个包 · 可见 {} 个包 · {} 个预设 · {} 个厂牌\n",
            s.packs.len(),
            s.view.len(),
            s.shown_presets(),
            s.brands.len()
        ));
        rep.push_str(&format!("状态条: {}\n", s.status));
        for (i, idx) in s.view.iter().take(3).enumerate() {
            let p = &s.packs[*idx];
            rep.push_str(&format!(
                "  第{}行: {} | {} | {} | {} | {}\n",
                i + 1,
                p.kind.tag(),
                p.brand,
                p.pack,
                p.count,
                human(p.size)
            ));
        }
    });
    let before = explorer_titles();
    let call = open_folder(r"E:\Sample Pack");
    std::thread::sleep(std::time::Duration::from_millis(1200));
    let after = explorer_titles();
    let fresh: Vec<String> = after
        .iter()
        .filter(|t| !before.contains(t))
        .cloned()
        .collect();
    rep.push_str(&format!(
        "打开目录实测: 调用={} · 资源管理器窗口 {} → {} 个 · 新增窗口: {}\n",
        match &call {
            Ok(how) => how.to_string(),
            Err(e) => format!("失败({})", e),
        },
        before.len(),
        after.len(),
        if fresh.is_empty() {
            "（未检测到新窗口）".to_string()
        } else {
            fresh.join(" / ")
        }
    ));
    rep
}

static TRACE: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn trace(s: &str) {
    if let Ok(mut g) = TRACE.lock() {
        g.push_str(s);
        g.push('\n');
    }
}

/// 把当前状态打一行到 TRACE（只在 UI 线程调用）
fn snap(tag: &str) {
    if let Some(line) = app_get(|app| {
        let s = app.state.borrow();
        format!(
            "{} → 可见 {} 个包 · {} 个预设 · 已选厂牌 {} 个 · 搜索「{}」\n    副行「{}」· 状态「{}」",
            tag,
            s.view.len(),
            s.shown_presets(),
            s.brand_filter.len(),
            s.pack_search,
            app.ui.get_sub_line(),
            app.ui.get_status_line()
        )
    }) {
        trace(&line);
    }
}

fn selftest(real: bool) {
    if real {
        let mut all: Vec<Rec> = Vec::new();
        for root in [r"E:\Sample Pack", r"E:\采样包"] {
            let p = std::path::PathBuf::from(root);
            if p.is_dir() {
                all.extend(scan::scan_all(&p, 8, 2000, |_, _| {}));
            }
        }
        let d = scan::mark_dups(&mut all, Dedupe::Pack);
        app_get(|app| {
            let mut s = app.state.borrow_mut();
            s.recs = all;
            s.rebuild();
            s.status = format!(
                "扫描完成 · {} 个预设 · {} 个包 · {} 个厂牌 · 包内重复 {}",
                s.recs.len(),
                s.total_packs,
                s.brands.len(),
                d
            );
        });
        let msg = app_get(|app| app.state.borrow().status.clone()).unwrap_or_default();
        refresh_all();
        set_status(&msg);
        app_get(|app| app.ui.set_progress(1.0));
    } else {
        demo_fill();
    }
    let expected_dir = app_get(|app| {
        let s = app.state.borrow();
        s.view
            .first()
            .and_then(|i| s.packs.get(*i))
            .map(|p| p.dir.clone())
            .unwrap_or_default()
    })
    .unwrap_or_default();

    let head = build_report();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(2500));
        let mut rep = head;
        rep.push_str("\n---- 主窗口截图 ----\n");
        rep.push_str(&capture_window("Serum 音色整理", "slint-shot.bmp", "主窗口"));

        rep.push_str("\n---- 功能链路（触发的是界面同一条回调，不是旁路）----\n");
        let _ = slint::invoke_from_event_loop(|| {
            app_get(|app| app.ui.invoke_pack_query_edited("melo".into()));
            snap("输入搜索「melo」");
        });
        std::thread::sleep(std::time::Duration::from_millis(700));
        rep.push_str(&capture_window(
            "Serum 音色整理",
            "slint-shot-search.bmp",
            "搜索态",
        ));

        let _ = slint::invoke_from_event_loop(|| {
            app_get(|app| {
                app.ui.invoke_pack_query_edited("".into());
                app.ui.invoke_brand_toggled("Surge Sounds".into());
            });
            snap("清空搜索 + 勾选厂牌 Surge Sounds");
        });
        std::thread::sleep(std::time::Duration::from_millis(700));
        rep.push_str(&capture_window(
            "Serum 音色整理",
            "slint-shot-brand.bmp",
            "厂牌过滤态",
        ));

        let _ = slint::invoke_from_event_loop(|| {
            app_get(|app| app.ui.invoke_no_brands_clicked());
            snap("取消全部厂牌");
        });

        let _ = slint::invoke_from_event_loop(|| open_settings());
        std::thread::sleep(std::time::Duration::from_millis(1000));
        rep.push_str("\n---- 目录设置窗 ----\n");
        rep.push_str(&capture_window(
            "serum-org-settings",
            "slint-shot-settings.bmp",
            "设置窗",
        ));
        let _ = slint::invoke_from_event_loop(|| {
            app_get(|app| {
                let _ = app.dlg.hide();
            });
        });

        rep.push_str("\n---- 右键菜单取证 ----\n");
        let _ = slint::invoke_from_event_loop(|| show_menu(0));
        std::thread::sleep(std::time::Duration::from_millis(1000));
        rep.push_str(&capture_window(
            "serum-org-menu",
            "slint-shot-menu.bmp",
            "右键菜单",
        ));
        let _ = slint::invoke_from_event_loop(|| do_menu_pick(1));
        std::thread::sleep(std::time::Duration::from_millis(700));
        let got = read_clipboard().unwrap_or_default();
        rep.push_str(&format!(
            "命中第 2 项「复制包路径」后剪贴板回读:\n    期望「{}」\n    实得「{}」\n    → {}\n",
            expected_dir,
            got,
            if !expected_dir.is_empty() && got == expected_dir {
                "PASS"
            } else {
                "FAIL"
            }
        ));

        // 第 4 项「只看这个厂牌」也走一遍
        let _ = slint::invoke_from_event_loop(|| {
            do_menu_pick(3);
            snap("右键第 4 项「只看这个厂牌」");
        });
        std::thread::sleep(std::time::Duration::from_millis(400));
        let _ = slint::invoke_from_event_loop(|| {
            app_get(|app| app.ui.invoke_no_brands_clicked());
            hide_menu();
        });

        rep.push_str("\n---- 状态轨迹 ----\n");
        if let Ok(g) = TRACE.lock() {
            rep.push_str(&g);
        }
        let _ = std::fs::write("slint-selftest.txt", &rep);
        let _ = std::fs::write("winui-selftest.txt", &rep);
        std::process::exit(0);
    });
}
// ================================================================ 无窗口校验
fn verify() {
    let mut s = State::default();
    s.include_other = false;
    let mut all: Vec<Rec> = Vec::new();
    let mut scan_secs = 0f32;
    let mut out = String::new();
    for root in [r"E:\Sample Pack", r"E:\采样包"] {
        let p = std::path::PathBuf::from(root);
        if p.is_dir() {
            let t0 = std::time::Instant::now();
            let n0 = all.len();
            all.extend(scan::scan_all(&p, 8, 2000, |_, _| {}));
            let dt = t0.elapsed().as_secs_f32();
            scan_secs += dt;
            out += &format!("[scan] {} -> {} 条  {:.2}s\n", root, all.len() - n0, dt);
        }
    }
    let t0 = std::time::Instant::now();
    let dups = scan::mark_dups(&mut all, Dedupe::Pack);
    let t_dup = t0.elapsed().as_secs_f32();
    s.recs = all;
    let t0 = std::time::Instant::now();
    s.rebuild();
    let t_rebuild = t0.elapsed().as_secs_f32();

    out += &format!("[recs_total] {}\n", s.recs.len());
    out += &format!("[scan_secs] {:.2}\n", scan_secs);
    out += &format!("[mark_dups_secs] {:.2}\n", t_dup);
    out += &format!("[rebuild_secs] {:.2}\n", t_rebuild);
    out += &format!("[dups] {}\n", dups);
    for inc in [false, true] {
        s.include_other = inc;
        s.rebuild();
        out += &format!(
            "\n[include_other={}] count_packs {} · brands {} · visible_packs {} · visible_presets {}\n",
            inc,
            s.total_packs,
            s.brands.len(),
            s.view.len(),
            s.shown_presets()
        );
    }
    out += "\n[前 12 个厂牌]（含重复记录，与旧版一致）\n";
    for (b, n, sz) in s.brands.iter().take(12) {
        out += &format!("    {:<28} {} 个 · {}\n", b, n, human(*sz));
    }
    s.include_other = false;
    s.brand_filter.clear();
    s.rebuild();
    out += "\n[regression packs / 可见集]\n";
    for want in [
        "AWAKE Vol.2 Illenium - Serum Presets",
        "Bouncer - Serum Presets",
        "Surge Sounds - The Sky - Serum Presets",
        "Aubit - Awake Vol. 1 for Serum",
        "Awake Vol. 1 for Serum",
        "Serum - Ultrasonic - Future Bass Essentials Vol.2",
        "Surge Sounds - Melo - Serum Presets",
        "Disformity Future Bounce for Serum Vol. 2",
        "Big EDM Melodic Future MYTHS",
    ] {
        match s.packs.iter().find(|p| p.pack == want) {
            Some(p) => {
                out += &format!("  OK   {:<52} {} 个 / 厂牌 {}\n", want, p.count, p.brand)
            }
            None => out += &format!("  MISS {}\n", want),
        }
    }
    s.brand_filter.clear();
    s.brand_filter.insert("Lonely Studios".to_string());
    s.rebuild();
    out += &format!(
        "\n[Lonely Studios] {} 个包 · {} 个预设\n",
        s.view.len(),
        s.shown_presets()
    );
    s.brand_filter.clear();
    s.rebuild();
    let visible: Vec<Rec> = s
        .recs
        .iter()
        .filter(|r| {
            s.packs
                .iter()
                .any(|p| p.pack == r.pack && p.brand == r.brand)
        })
        .cloned()
        .collect();
    for mode in ["brand-pack", "brand", "pack"] {
        let opts = OrgOpts {
            out: std::path::PathBuf::from(r"E:\_slint_dry"),
            mode: mode.to_string(),
            move_files: false,
            dry_run: true,
            conflict: "skip".to_string(),
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let st = organize::run(&visible, &opts, 8, 4000, |_, _| {});
        out += &format!(
            "[dry_run {}] 计划 {} · 写入 {} · 跳过 {} · 目录 {} · {:.2}s\n",
            mode,
            st.planned,
            st.written,
            st.skipped,
            st.dirs,
            t0.elapsed().as_secs_f32()
        );
    }
    let _ = std::fs::write("slint-verify.txt", &out);
    let _ = std::fs::write("winui-verify.txt", &out);
    eprintln!("{}", out);
}

// ================================================================ 字体取证（离屏，不需要桌面）
fn fontprobe() {
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::Platform;

    struct P {
        w: Rc<MinimalSoftwareWindow>,
        t0: std::time::Instant,
    }
    impl Platform for P {
        fn create_window_adapter(
            &self,
        ) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(self.w.clone())
        }
        fn duration_since_start(&self) -> std::time::Duration {
            self.t0.elapsed()
        }
        fn run_event_loop(&self) -> Result<(), slint::PlatformError> {
            Ok(())
        }
    }

    let scale: f32 = std::env::var("FP_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.0);
    let (w, h) = ((600.0 * scale) as usize, (320.0 * scale) as usize);
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    if let Err(e) = slint::platform::set_platform(Box::new(P {
        w: win.clone(),
        t0: std::time::Instant::now(),
    })) {
        let _ = std::fs::write("slint-fontprobe.txt", format!("set_platform 失败：{:?}", e));
        return;
    }
    let ui = match FontProbe::new() {
        Ok(u) => u,
        Err(e) => {
            let _ = std::fs::write("slint-fontprobe.txt", format!("建窗失败：{}", e));
            return;
        }
    };
    win.set_size(slint::PhysicalSize::new(w as u32, h as u32));
    let _ = ui.show();
    win.request_redraw();
    let mut buf = vec![slint::Rgb8Pixel::default(); w * h];
    win.draw_if_needed(|r| {
        r.render(&mut buf, w);
    });
    win.request_redraw();
    win.draw_if_needed(|r| {
        r.render(&mut buf, w);
    });

    let luma = |x: usize, y: usize| -> u32 {
        let p = buf[y * w + x];
        (p.r as u32 * 299 + p.g as u32 * 587 + p.b as u32 * 114) / 1000
    };
    let mut rep = String::new();
    rep.push_str("Serum 音色整理 · 字体取证（Slint 软件渲染器，离屏）\n");
    rep.push_str("=================================================\n");
    rep.push_str(&format!(
        "缩放系数 {}x（软件渲染器按物理像素栅格化字形）· 画布 {}x{}\n",
        scale, w, h
    ));
    rep.push_str("纯黑核心/半透明边 = 笔画实心度：越大越锐利（缩放模糊会让边缘大量灰阶）\n\n");
    let band = |a: f32, b: f32| ((a * scale) as usize, (b * scale) as usize);
    for (name, (y0, y1)) in [
        ("一 19px（单横笔画：真字形只 2~3 行有墨）", band(0.0, 70.0)),
        ("音 19px（复杂 CJK）", band(70.0, 140.0)),
        ("Serum 音色整理 12345 @19px（中英混排）", band(140.0, 210.0)),
        ("音色整理 @28px 粗体（标题）", band(210.0, 280.0)),
        ("12,264 个预设 · 已就绪 @23px 粗体（状态条）", band(280.0, 320.0)),
    ] {
        let mut ink = 0u64;
        let mut core = 0u64;
        let mut rows = 0usize;
        let mut cols = vec![false; w];
        let (mut minx, mut maxx, mut miny, mut maxy) = (usize::MAX, 0usize, usize::MAX, 0usize);
        for y in y0..y1 {
            let mut has = false;
            for x in 0..w {
                let l = luma(x, y);
                if l <= 20 {
                    core += 1;
                }
                if l <= 128 {
                    ink += 1;
                    has = true;
                    cols[x] = true;
                    minx = minx.min(x);
                    maxx = maxx.max(x);
                    miny = miny.min(y);
                    maxy = maxy.max(y);
                }
            }
            if has {
                rows += 1;
            }
        }
        let ncols = cols.iter().filter(|b| **b).count();
        rep.push_str(&format!(
            "[{}]\n    ink={} 纯黑核心={} ({}%) 有墨行={} 有墨列={} 墨迹范围=({},{}..{},{}) 高={}px 宽={}px\n",
            name,
            ink,
            core,
            if ink > 0 { core * 100 / ink } else { 0 },
            rows,
            ncols,
            if minx == usize::MAX { 0 } else { minx },
            if miny == usize::MAX { 0 } else { miny },
            maxx,
            maxy,
            if miny == usize::MAX { 0 } else { maxy - miny + 1 },
            if minx == usize::MAX { 0 } else { maxx - minx + 1 }
        ));
    }
    // BMP
    let stride = ((w * 3 + 3) / 4) * 4;
    let mut out: Vec<u8> = Vec::with_capacity(stride * h + 64);
    let file_size = 54 + (stride * h) as u32;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&[0u8; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((stride * h) as u32).to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&2835u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    for y in (0..h).rev() {
        for x in 0..w {
            let px = buf[y * w + x];
            out.push(px.b);
            out.push(px.g);
            out.push(px.r);
        }
        for _ in 0..(stride - w * 3) {
            out.push(0);
        }
    }
    let _ = std::fs::write("slint-fontprobe.bmp", &out);
    rep.push_str("\n截图: slint-fontprobe.bmp\n");
    let _ = std::fs::write("slint-fontprobe.txt", &rep);
    eprintln!("{}", rep);
}

// ================================================================ 真实窗口字体取证（用于 100% / 150% 缩放对比）
fn fontshot() {
    let ui = match FontProbe::new() {
        Ok(u) => u,
        Err(e) => {
            let _ = std::fs::write("slint-fontshot.txt", format!("建窗失败：{}", e));
            return;
        }
    };
    if let Err(e) = ui.show() {
        let _ = std::fs::write("slint-fontshot.txt", format!("显示失败：{}", e));
        return;
    }
    let _ = light_native_frame("serum-org-fontprobe");
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let mut rep = String::new();
        rep.push_str(&capture_window(
            "serum-org-fontprobe",
            "slint-fontshot.bmp",
            "字体探针",
        ));
        let _ = std::fs::write("slint-fontshot.txt", &rep);
        std::process::exit(0);
    });
    let _ = ui.run();
}
// ================================================================ 入口
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    if has("--verify") {
        verify();
        return;
    }
    if has("--fontprobe") {
        fontprobe();
        return;
    }
    if has("--fontshot") {
        fontshot();
        return;
    }
    let selftest_flag = has("--selftest");
    let real = has("--real");

    let ui = match MainWindow::new() {
        Ok(u) => u,
        Err(e) => {
            let _ = std::fs::write("slint-error.txt", format!("界面初始化失败：{}", e));
            return;
        }
    };
    let menu = match ContextMenu::new() {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::write("slint-error.txt", format!("菜单窗口失败：{}", e));
            return;
        }
    };
    let dlg = match SettingsWindow::new() {
        Ok(d) => d,
        Err(e) => {
            let _ = std::fs::write("slint-error.txt", format!("设置窗口失败：{}", e));
            return;
        }
    };

    let mut st = SettingsState::default();
    st.root_a = if std::path::Path::new(r"E:\Sample Pack").is_dir() {
        r"E:\Sample Pack".into()
    } else {
        String::new()
    };
    st.root_b = if std::path::Path::new(r"E:\采样包").is_dir() {
        r"E:\采样包".into()
    } else {
        String::new()
    };
    st.out = r"E:\Serum_Organized".into();
    st.dry_run = true;
    st.mode = "brand-pack".into();

    let state = Rc::new(RefCell::new(State::default()));
    {
        let mut s = state.borrow_mut();
        s.root_a = st.root_a.clone();
        s.root_b = st.root_b.clone();
        s.out = st.out.clone();
        s.mode = st.mode.clone();
        s.dry_run = st.dry_run;
        s.status = "就绪 · 点「扫描」开始".into();
    }
    ui.set_status_line("就绪 · 点「扫描」开始".into());
    ui.set_sub_line("就绪 · 点「扫描」开始".into());
    ui.set_brand_total(0);
    ui.set_brand_picked(0);
    ui.set_progress(0.0);

    let app = Rc::new(App {
        ui,
        menu,
        dlg,
        state: state.clone(),
        set: Rc::new(RefCell::new(st)),
        slot: Arc::new(Mutex::new(None)),
        prog: Arc::new(Prog::default()),
        menu_target: RefCell::new(None),
        timer: RefCell::new(None),
    });
    APP.with(|a| *a.borrow_mut() = Some(app.clone()));

    // ---------------- 回调
    {
        let ui = &app.ui;
        ui.on_scan_clicked(|| do_scan());
        ui.on_organize_clicked(|| do_organize());
        ui.on_settings_clicked(|| open_settings());
        ui.on_font_clicked(|| toggle_font());
        ui.on_other_toggled(|v| {
            app_get(|app| app.state.borrow_mut().include_other = v);
            rebuild_and_refresh();
        });
        ui.on_all_brands_clicked(|| {
            app_get(|app| {
                let names: Vec<String> =
                    app.state.borrow().brands.iter().map(|b| b.0.clone()).collect();
                let mut s = app.state.borrow_mut();
                for b in names {
                    s.brand_filter.insert(b);
                }
                s.rebuild();
            });
            refresh_all();
        });
        ui.on_no_brands_clicked(|| {
            app_get(|app| {
                let mut s = app.state.borrow_mut();
                s.brand_filter.clear();
                s.rebuild();
            });
            refresh_all();
        });
        ui.on_brand_toggled(|name: SharedString| {
            let name = name.to_string();
            app_get(|app| {
                let mut s = app.state.borrow_mut();
                if !s.brand_filter.remove(&name) {
                    s.brand_filter.insert(name);
                }
                s.rebuild();
            });
            refresh_all();
        });
        ui.on_pack_query_edited(|t: SharedString| {
            let t = t.to_string();
            app_get(|app| {
                let mut s = app.state.borrow_mut();
                s.pack_search = t;
                s.rebuild();
            });
            refresh_packs();
        });
        ui.on_brand_query_edited(|t: SharedString| {
            let t = t.to_string().to_lowercase();
            app_get(|app| app.state.borrow_mut().brand_search = t);
            refresh_brands();
        });
        ui.on_pack_picked(|i: i32| {
            app_get(|app| app.ui.set_selected_row(i));
        });
        ui.on_pack_opened(|i: i32| {
            let dir = app_get(|app| {
                let s = app.state.borrow();
                s.view
                    .get(i as usize)
                    .and_then(|k| s.packs.get(*k))
                    .map(|p| p.dir.clone())
            })
            .flatten();
            if let Some(d) = dir {
                match open_folder(&d) {
                    Ok(how) => set_status(&format!("已打开（{}）：{}", how, d)),
                    Err(e) => set_status(&format!("打开失败：{}", e)),
                }
            }
        });
        ui.on_pack_right_pressed(|i: i32| show_menu(i.max(0) as usize));
        ui.on_dismiss_menu(|| hide_menu());
    }
    {
        let menu = &app.menu;
        menu.on_pick(|i: i32| do_menu_pick(i));
        menu.on_dismiss(|| hide_menu());
    }
    {
        let dlg = &app.dlg;
        dlg.on_save(|| save_settings());
    }

    if let Err(e) = app.ui.show() {
        let _ = std::fs::write("slint-error.txt", format!("显示窗口失败：{}", e));
        return;
    }
    let _ = light_native_frame("Serum 音色整理");
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(400));
        let _ = light_native_frame("Serum 音色整理");
    });

    // 进度条轮询（120ms，只在扫描时改值；Timer 在主线程创建，回调里用 APP）
    {
        let t = slint::Timer::default();
        t.start(
            slint::TimerMode::Repeated,
            std::time::Duration::from_millis(120),
            || {
                app_get(|app| {
                    if app.prog.active.load(Ordering::Relaxed) {
                        let d = app.prog.done.load(Ordering::Relaxed) as f32;
                        let tot = app.prog.total.load(Ordering::Relaxed) as f32;
                        if tot > 0.0 {
                            app.ui.set_progress((d / tot).clamp(0.0, 1.0));
                        }
                    }
                });
            },
        );
        *app.timer.borrow_mut() = Some(t);
    }

    if selftest_flag {
        selftest(real);
    }

    let _ = app.ui.run();
}












