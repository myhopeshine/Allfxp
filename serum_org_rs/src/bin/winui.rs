//! Serum 音色整理 —— 原生 Windows GUI
//! 框架：native-windows-gui 1.0（会封装成窗口/按钮/输入框/表格/状态栏/原生菜单）
//!
//! 为什么换掉 egui：
//!   egui 用 glow/OpenGL，文字先栅格化成纹理再被采样，1.5 倍缩放下笔画发虚、
//!   对比被压平，所以颜色改多白看着还是"灰蒙蒙"。
//!   这里所有文字由 Windows 原生控件 + GDI ClearType 绘制：
//!   黑字 RGB(0,0,0) / 白底 RGB(255,255,255) = 21:1，是屏幕能给到的最高对比。
//! 右键用原生 Menu::popup（系统菜单），一定弹得出来。

#![windows_subsystem = "windows"]

use native_windows_gui as nwg;
use serum_org::organize::{self, OrgOpts};
use serum_org::scan::{self, Dedupe};
use serum_org::types::{human, Kind, Rec};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

// ================================================================ 原生 Win32 辅助
type HWND = *mut core::ffi::c_void;
type HFONT = isize;

#[link(name = "gdi32")]
extern "system" {
    fn CreateFontW(
        h: i32,
        w: i32,
        esc: i32,
        orient: i32,
        weight: i32,
        italic: u32,
        under: u32,
        strike: u32,
        charset: u32,
        out_prec: u32,
        clip_prec: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> HFONT;
    fn CreateCompatibleDC(dc: isize) -> isize;
    fn CreateCompatibleBitmap(dc: isize, w: i32, h: i32) -> isize;
    fn SelectObject(dc: isize, o: isize) -> isize;
    fn DeleteDC(dc: isize) -> i32;
    fn GetDIBits(
        dc: isize,
        bmp: isize,
        start: u32,
        lines: u32,
        bits: *mut u8,
        bi: *mut BITMAPINFO,
        usage: u32,
    ) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn SendMessageW(h: HWND, msg: u32, wp: usize, lp: isize) -> isize;
    fn PrintWindow(h: HWND, dc: isize, flags: u32) -> i32;
    fn GetDC(h: HWND) -> isize;
    fn ReleaseDC(h: HWND, dc: isize) -> i32;
    fn GetClientRect(h: HWND, r: *mut RECT) -> i32;
    fn UpdateWindow(h: HWND) -> i32;
    fn OpenClipboard(h: HWND) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(fmt: u32, mem: isize) -> isize;
    fn CloseClipboard() -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> isize;
    fn GlobalLock(h: isize) -> *mut u8;
    fn GlobalUnlock(h: isize) -> i32;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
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

const WM_SETFONT: u32 = 0x0030;
const FW_NORMAL: i32 = 400;
const FW_BOLD: i32 = 700;
const CLEARTYPE_QUALITY: u32 = 5;
const DEFAULT_CHARSET: u32 = 1;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 微软雅黑；负高度 = 字符高度（设备像素），字号绝对可控，不会被二次缩放
fn make_font(px: i32, bold: bool) -> HFONT {
    let face = wide("Microsoft YaHei");
    unsafe {
        CreateFontW(
            -px,
            0,
            0,
            0,
            if bold { FW_BOLD } else { FW_NORMAL },
            0,
            0,
            0,
            DEFAULT_CHARSET,
            0,
            0,
            CLEARTYPE_QUALITY,
            0,
            face.as_ptr(),
        )
    }
}

fn hwnd_of(h: &nwg::ControlHandle) -> HWND {
    h.hwnd().map(|p| p as HWND).unwrap_or(std::ptr::null_mut())
}

fn apply_font(h: &nwg::ControlHandle, font: HFONT) {
    let w = hwnd_of(h);
    if !w.is_null() && font != 0 {
        unsafe {
            SendMessageW(w, WM_SETFONT, font as usize, 1);
        }
    }
}

fn copy_text(hwnd: HWND, s: &str) {
    let bytes: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
    let size = bytes.len() * 2;
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return;
        }
        EmptyClipboard();
        let h = GlobalAlloc(0x0002, size);
        if h != 0 {
            let p = GlobalLock(h);
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const u8, p, size);
                GlobalUnlock(h);
                SetClipboardData(13, h);
            }
        }
        CloseClipboard();
    }
}

/// 打开目录：实测这台机器上 ShellExecute 返回 5（ACCESS DENIED）、
/// 直接起 explorer 报 0xc0000142，只有走 cmd /c start 能成。
fn open_folder(dir: &str) -> Result<&'static str, String> {
    let d = dir.trim();
    if d.is_empty() {
        return Err("路径为空".into());
    }
    if !std::path::Path::new(d).exists() {
        return Err(format!("路径不存在：{}", d));
    }
    use std::process::{Command, Stdio};
    Command::new("cmd")
        .args(["/c", "start", "", d])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("启动失败：{}", e))?;
    Ok("cmd start")
}

// ================================================================ 数据
#[derive(Clone)]
struct PackRow {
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
    packs: Vec<PackRow>,
    view: Vec<usize>,
    brands: Vec<(String, usize, u64)>,
    brand_filter: HashSet<String>,
    brand_shown: Vec<String>,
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
            .map(|((kind, brand, pack), (count, size, dir, sample))| PackRow {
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

        // 厂牌汇总：与旧版 rebuild_brands 完全一致 —— 全部记录都算（不排除重复、不排除 Serum1/其它）
        let mut bm: HashMap<String, (usize, u64)> = HashMap::new();
        for r in &self.recs {
            let e = bm.entry(r.brand.clone()).or_insert((0, 0));
            e.0 += 1;
            e.1 += r.size;
        }
        self.brands = bm.into_iter().map(|(b, (n, s))| (b, n, s)).collect();
        self.brands.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.total_packs = scan::count_packs(&self.recs);
    }

    fn shown_presets(&self) -> usize {
        self.view.iter().map(|i| self.packs[*i].count).sum()
    }
}

// ================================================================ UI 控件
struct Ui {
    window: nwg::Window,
    title: nwg::Label,
    sub: nwg::Label,
    btn_scan: nwg::Button,
    btn_org: nwg::Button,
    btn_cfg: nwg::Button,
    btn_font: nwg::Button,
    chk_other: nwg::CheckBox,
    search: nwg::TextInput,
    brand_hdr: nwg::Label,
    btn_all: nwg::Button,
    btn_none: nwg::Button,
    brand_q: nwg::TextInput,
    brands: nwg::ListView,
    packs: nwg::ListView,
    progress: nwg::ProgressBar,
    status: nwg::Label,
    menu: nwg::Menu,
    mi_open: nwg::MenuItem,
    mi_copy: nwg::MenuItem,
    sep: nwg::MenuSeparator,
    mi_only_pack: nwg::MenuItem,
    mi_only_brand: nwg::MenuItem,
    notice: nwg::Notice,
    // 目录设置窗口
    dlg: nwg::Window,
    dlg_title: nwg::Label,
    l1: nwg::Label,
    l2: nwg::Label,
    l3: nwg::Label,
    l4: nwg::Label,
    t_root_a: nwg::TextInput,
    t_root_b: nwg::TextInput,
    t_out: nwg::TextInput,
    b_m0: nwg::Button,
    b_m1: nwg::Button,
    b_m2: nwg::Button,
    chk_dry: nwg::CheckBox,
    b_ok: nwg::Button,
    f_status: HFONT,
    f_title: HFONT,
    f_head: HFONT,
    f_body: HFONT,
    f_bold: HFONT,
    f_big: HFONT,
}

fn build_ui() -> Result<(Ui, Rc<RefCell<State>>, nwg::NoticeSender), nwg::NwgError> {
    nwg::init()?;
    let _ = nwg::Font::set_global_family("Microsoft YaHei");

    let mut ui = Ui {
        window: nwg::Window::default(),
        title: nwg::Label::default(),
        sub: nwg::Label::default(),
        btn_scan: nwg::Button::default(),
        btn_org: nwg::Button::default(),
        btn_cfg: nwg::Button::default(),
        btn_font: nwg::Button::default(),
        chk_other: nwg::CheckBox::default(),
        search: nwg::TextInput::default(),
        brand_hdr: nwg::Label::default(),
        btn_all: nwg::Button::default(),
        btn_none: nwg::Button::default(),
        brand_q: nwg::TextInput::default(),
        brands: nwg::ListView::default(),
        packs: nwg::ListView::default(),
        progress: nwg::ProgressBar::default(),
        status: nwg::Label::default(),
        menu: nwg::Menu::default(),
        mi_open: nwg::MenuItem::default(),
        mi_copy: nwg::MenuItem::default(),
        sep: nwg::MenuSeparator::default(),
        mi_only_pack: nwg::MenuItem::default(),
        mi_only_brand: nwg::MenuItem::default(),
        notice: nwg::Notice::default(),
        dlg: nwg::Window::default(),
        dlg_title: nwg::Label::default(),
        t_root_a: nwg::TextInput::default(),
        t_root_b: nwg::TextInput::default(),
        t_out: nwg::TextInput::default(),
        l1: nwg::Label::default(),
        l2: nwg::Label::default(),
        l3: nwg::Label::default(),
        l4: nwg::Label::default(),
        b_m0: nwg::Button::default(),
        b_m1: nwg::Button::default(),
        b_m2: nwg::Button::default(),
        chk_dry: nwg::CheckBox::default(),
        b_ok: nwg::Button::default(),
        f_status: 0,
        f_title: 0,
        f_head: 0,
        f_body: 0,
        f_bold: 0,
        f_big: 0,
    };

    nwg::Window::builder()
        .size((1600, 1000))
        .center(true)
        .title("Serum 音色整理")
        .build(&mut ui.window)?;

    nwg::Label::builder().background_color(Some([255, 255, 255]))
        .text("Serum 音色整理")
        .parent(&ui.window)
        .position((18, 10))
        .size((330, 34))
        .build(&mut ui.title)?;
    nwg::Label::builder().background_color(Some([255, 255, 255]))
        .text("就绪")
        .parent(&ui.window)
        .position((18, 48))
        .size((760, 26))
        .build(&mut ui.sub)?;
    nwg::Button::builder()
        .text("扫描")
        .parent(&ui.window)
        .position((350, 16))
        .size((96, 40))
        .build(&mut ui.btn_scan)?;
    nwg::Button::builder()
        .text("整理")
        .parent(&ui.window)
        .position((456, 16))
        .size((96, 40))
        .build(&mut ui.btn_org)?;
    nwg::Button::builder()
        .text("目录设置")
        .parent(&ui.window)
        .position((562, 16))
        .size((116, 40))
        .build(&mut ui.btn_cfg)?;
    nwg::Button::builder()
        .text("字体 大")
        .parent(&ui.window)
        .position((688, 16))
        .size((104, 40))
        .build(&mut ui.btn_font)?;
    nwg::CheckBox::builder()
        .text("含 Serum1 / 其它")
        .parent(&ui.window)
        .position((806, 26))
        .size((180, 28))
        .build(&mut ui.chk_other)?;
    nwg::TextInput::builder()
        .parent(&ui.window)
        .position((1000, 18))
        .size((520, 36))
        .build(&mut ui.search)?;
    ui.search.set_placeholder_text(Some("搜包名 / 厂牌（边打边筛）"));

    nwg::Label::builder().background_color(Some([255, 255, 255]))
        .text("厂牌")
        .parent(&ui.window)
        .position((18, 80))
        .size((130, 26))
        .build(&mut ui.brand_hdr)?;
    nwg::Button::builder()
        .text("全选")
        .parent(&ui.window)
        .position((152, 78))
        .size((78, 28))
        .build(&mut ui.btn_all)?;
    nwg::Button::builder()
        .text("清空")
        .parent(&ui.window)
        .position((238, 78))
        .size((78, 28))
        .build(&mut ui.btn_none)?;
    nwg::TextInput::builder()
        .parent(&ui.window)
        .position((18, 112))
        .size((298, 34))
        .build(&mut ui.brand_q)?;
    ui.brand_q.set_placeholder_text(Some("搜厂牌"));

    nwg::ListView::builder()
        .parent(&ui.window)
        .position((18, 156))
        .size((298, 700))
        .list_style(nwg::ListViewStyle::Detailed)
        .ex_flags(nwg::ListViewExFlags::FULL_ROW_SELECT | nwg::ListViewExFlags::GRID)
        .build(&mut ui.brands)?;
    ui.brands.insert_column(nwg::InsertListViewColumn {
        index: Some(0),
        fmt: Some(nwg::ListViewColumnFlags::LEFT),
        width: Some(276),
        text: Some("厂牌（点一下勾选）".to_string()),
    });

    nwg::ListView::builder()
        .parent(&ui.window)
        .position((330, 156))
        .size((1250, 700))
        .list_style(nwg::ListViewStyle::Detailed)
        .ex_flags(nwg::ListViewExFlags::FULL_ROW_SELECT | nwg::ListViewExFlags::GRID)
        .build(&mut ui.packs)?;
    for (i, (txt, wd)) in [
        ("类型", 80),
        ("厂牌", 260),
        ("包名", 540),
        ("预设", 96),
        ("大小", 130),
    ]
    .iter()
    .enumerate()
    {
        ui.packs.insert_column(nwg::InsertListViewColumn {
            index: Some(i as i32),
            fmt: Some(if i >= 3 {
                nwg::ListViewColumnFlags::RIGHT
            } else {
                nwg::ListViewColumnFlags::LEFT
            }),
            width: Some(*wd),
            text: Some(txt.to_string()),
        });
    }
    // 纯黑字 / 纯白底 —— 这是能做出来的最高对比
    for lv in [&ui.brands, &ui.packs] {
        lv.set_background_color(255, 255, 255);
        lv.set_text_color(0, 0, 0);
    }

    nwg::ProgressBar::builder()
        .parent(&ui.window)
        .position((330, 866))
        .size((1250, 18))
        .range(0..100)
        .build(&mut ui.progress)?;
    // 底部信息条用 Label 而不是 StatusBar：StatusBar 的字号不可控、捕获时还不绘制文本
    nwg::Label::builder()
        .background_color(Some([255, 255, 255]))
        .text("就绪 · 点「扫描」开始")
        .parent(&ui.window)
        .position((18, 930))
        .size((1560, 34))
        .build(&mut ui.status)?;

    nwg::Notice::builder().parent(&ui.window).build(&mut ui.notice)?;

    // 原生右键菜单
    nwg::Menu::builder()
        .parent(&ui.window)
        .popup(true)
        .build(&mut ui.menu)?;
    nwg::MenuItem::builder()
        .text("打开包所在位置")
        .parent(&ui.menu)
        .build(&mut ui.mi_open)?;
    nwg::MenuItem::builder()
        .text("复制包路径")
        .parent(&ui.menu)
        .build(&mut ui.mi_copy)?;
    nwg::MenuSeparator::builder()
        .parent(&ui.menu)
        .build(&mut ui.sep)?;
    nwg::MenuItem::builder()
        .text("只看这个包")
        .parent(&ui.menu)
        .build(&mut ui.mi_only_pack)?;
    nwg::MenuItem::builder()
        .text("只看这个厂牌")
        .parent(&ui.menu)
        .build(&mut ui.mi_only_brand)?;

    // ---------------- 目录设置窗口
    nwg::Window::builder()
        .size((860, 360))
        .center(true)
        .title("目录设置")
        .build(&mut ui.dlg)?;
    nwg::Label::builder().background_color(Some([255, 255, 255]))
        .text("源目录 / 输出目录（可直接输入，也可粘贴）")
        .parent(&ui.dlg)
        .position((18, 14))
        .size((700, 26))
        .build(&mut ui.dlg_title)?;
    for (i, txt) in ["源目录 1", "源目录 2", "输出目录"].iter().enumerate() {
        let y = 56 + i as i32 * 46;
        let mut lb = nwg::Label::default();
        nwg::Label::builder().background_color(Some([255, 255, 255]))
            .text(txt)
            .parent(&ui.dlg)
            .position((18, y + 4))
            .size((100, 26))
            .build(&mut lb)?;
        let slot = match i {
            0 => &mut ui.l1,
            1 => &mut ui.l2,
            _ => &mut ui.l3,
        };
        *slot = lb;
    }
    nwg::TextInput::builder()
        .parent(&ui.dlg)
        .position((126, 56))
        .size((700, 34))
        .build(&mut ui.t_root_a)?;
    nwg::TextInput::builder()
        .parent(&ui.dlg)
        .position((126, 102))
        .size((700, 34))
        .build(&mut ui.t_root_b)?;
    nwg::TextInput::builder()
        .parent(&ui.dlg)
        .position((126, 148))
        .size((700, 34))
        .build(&mut ui.t_out)?;

    nwg::Label::builder().background_color(Some([255, 255, 255]))
        .text("放置方式")
        .parent(&ui.dlg)
        .position((18, 200))
        .size((100, 26))
        .build(&mut ui.l4)?;
    nwg::Button::builder()
        .text("厂牌/包名")
        .parent(&ui.dlg)
        .position((126, 196))
        .size((130, 34))
        .build(&mut ui.b_m0)?;
    nwg::Button::builder()
        .text("只按厂牌")
        .parent(&ui.dlg)
        .position((264, 196))
        .size((130, 34))
        .build(&mut ui.b_m1)?;
    nwg::Button::builder()
        .text("只按包名")
        .parent(&ui.dlg)
        .position((402, 196))
        .size((130, 34))
        .build(&mut ui.b_m2)?;
    nwg::CheckBox::builder()
        .text("演练（只算计划不写盘）")
        .parent(&ui.dlg)
        .position((126, 244))
        .size((300, 28))
        .build(&mut ui.chk_dry)?;
    nwg::Button::builder()
        .text("保存并关闭")
        .parent(&ui.dlg)
        .position((660, 244))
        .size((166, 38))
        .build(&mut ui.b_ok)?;
    ui.dlg.set_visible(false);

    // ---------------- 字体

    ui.f_title = make_font(28, true);
    ui.f_head = make_font(21, true);
    ui.f_body = make_font(19, false);
    ui.f_bold = make_font(19, true);
    ui.f_big = make_font(23, false);
    apply_font(&ui.title.handle, ui.f_title);
    apply_font(&ui.sub.handle, ui.f_body);
    apply_font(&ui.brand_hdr.handle, ui.f_head);
    apply_font(&ui.status.handle, ui.f_big);
    for b in [
        &ui.btn_scan,
        &ui.btn_org,
        &ui.btn_cfg,
        &ui.btn_font,
        &ui.btn_all,
        &ui.btn_none,
    ] {
        apply_font(&b.handle, ui.f_bold);
    }
    for t in [&ui.search, &ui.brand_q] {
        apply_font(&t.handle, ui.f_body);
    }
    apply_font(&ui.packs.handle, ui.f_body);
    apply_font(&ui.brands.handle, ui.f_body);
    apply_font(&ui.chk_other.handle, ui.f_body);
    for c in [&ui.dlg_title, &ui.l1, &ui.l2, &ui.l3, &ui.l4] {
        apply_font(&c.handle, ui.f_body);
    }
    for c in [&ui.b_ok, &ui.b_m0, &ui.b_m1, &ui.b_m2] {
        apply_font(&c.handle, ui.f_body);
    }
    apply_font(&ui.chk_dry.handle, ui.f_body);
    for t in [&ui.t_root_a, &ui.t_root_b, &ui.t_out] {
        apply_font(&t.handle, ui.f_body);
    }

    let sender = ui.notice.sender();
    Ok((ui, Rc::new(RefCell::new(State::default())), sender))
}

// ================================================================ 无窗口校验（分组/整理数值）
fn verify() {
    let mut s = State::default();
    s.include_other = false;
    let mut all: Vec<Rec> = Vec::new();
    let mut scan_secs = 0f32;
    for root in [r"E:\Sample Pack", r"E:\采样包"] {
        let p = std::path::PathBuf::from(root);
        if p.is_dir() {
            let t0 = std::time::Instant::now();
            let n0 = all.len();
            all.extend(scan::scan_all(&p, 8, 2000, |_, _| {}));
            let dt = t0.elapsed().as_secs_f32();
            scan_secs += dt;
            println!("{} -> {} 条  {:.2}s", root, all.len() - n0, dt);
        }
    }
    let dups = scan::mark_dups(&mut all, Dedupe::Pack);
    s.recs = all;
    s.rebuild();

    let mut out = String::new();
    out += &format!("[recs_total] {}\n", s.recs.len());
    out += &format!("[scan_secs] {:.2}\n", scan_secs);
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
    // 回归用：可见集（不含其它）
    s.include_other = false;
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
            Some(p) => out += &format!("  OK   {:<52} {} 个 / 厂牌 {}\n", want, p.count, p.brand),
            None => out += &format!("  MISS {}\n", want),
        }
    }
    // 厂牌过滤：Lonely Studios
    s.brand_filter.clear();
    s.brand_filter.insert("Lonely Studios".to_string());
    s.rebuild();
    out += &format!(
        "\n[Lonely Studios] {} 个包 · {} 个预设\n",
        s.view.len(),
        s.shown_presets()
    );
    // 只按厂牌 / 包名 的分组数量
    s.brand_filter.clear();
    s.rebuild();
    let visible: Vec<Rec> = s
        .recs
        .iter()
        .filter(|r| s.packs.iter().any(|p| p.pack == r.pack && p.brand == r.brand))
        .cloned()
        .collect();
    for mode in ["brand-pack", "brand", "pack"] {
        let opts = OrgOpts {
            out: std::path::PathBuf::from(r"E:\_winui_dry"),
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
    let _ = std::fs::write("winui-verify.txt", &out);
    eprintln!("{}", out);
}

// ================================================================ 入口
fn main() {
    if std::env::args().any(|a| a == "--verify") {
        verify();
        return;
    }
    let selftest = std::env::args().any(|a| a == "--selftest");
    let (ui, state, sender) = match build_ui() {
        Ok(v) => v,
        Err(e) => {
            let msg = format!("界面初始化失败：{:?}", e);
            let _ = std::fs::write("winui-error.txt", &msg);
            return;
        }
    };
    let ui = Rc::new(ui);

    {
        let mut s = state.borrow_mut();
        s.root_a = if std::path::Path::new(r"E:\Sample Pack").is_dir() {
            r"E:\Sample Pack".into()
        } else {
            String::new()
        };
        s.root_b = if std::path::Path::new(r"E:\采样包").is_dir() {
            r"E:\采样包".into()
        } else {
            String::new()
        };
        s.out = r"E:\Serum_Organized".into();
        s.mode = "brand-pack".into();
        s.status = "就绪 · 点「扫描」开始".into();
    }

    let result_slot: Arc<Mutex<Option<(Vec<Rec>, Option<String>)>>> = Arc::new(Mutex::new(None));

    let handler = {
        let bind_to = ui.window.handle.clone();
        let ui = ui.clone();
        let state = state.clone();
        let sender = sender.clone();
        let slot = result_slot.clone();
        nwg::full_bind_event_handler(&bind_to, move |evt, evt_data, handle| {
            use nwg::Event as E;
            match evt {
                E::OnWindowClose => {
                    if handle == ui.window.handle {
                        nwg::stop_thread_dispatch();
                    } else if handle == ui.dlg.handle {
                        ui.dlg.set_visible(false);
                    }
                }
                E::OnResize => {
                    if handle == ui.window.handle {
                        layout(&ui);
                    }
                }
                E::OnNotice => {
                    let got = slot.lock().ok().and_then(|mut g| g.take());
                    if let Some((recs, err)) = got {
                        {
                            let mut s = state.borrow_mut();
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
                        let s = state.borrow();
                        let msg = s.status.clone();
                        drop(s);
                        refresh(&ui, &state);
                        set_status(&ui, &msg);
                        ui.progress.set_pos(100);
                    }
                }
                E::OnButtonClick => {
                    if handle == ui.btn_scan.handle {
                        do_scan(&ui, &state, &slot, &sender);
                    } else if handle == ui.btn_org.handle {
                        do_organize(&ui, &state, &sender);
                    } else if handle == ui.btn_cfg.handle {
                        let s = state.borrow();
                        ui.t_root_a.set_text(&s.root_a);
                        ui.t_root_b.set_text(&s.root_b);
                        ui.t_out.set_text(&s.out);
                        ui.chk_dry.set_check_state(if s.dry_run {
                            nwg::CheckBoxState::Checked
                        } else {
                            nwg::CheckBoxState::Unchecked
                        });
                        drop(s);
                        ui.dlg.set_visible(true);
                        ui.dlg.set_focus();
                    } else if handle == ui.btn_font.handle {
                        let big = {
                            let mut s = state.borrow_mut();
                            s.big_font = !s.big_font;
                            s.big_font
                        };
                        let f = if big { ui.f_big } else { ui.f_body };
                        apply_font(&ui.packs.handle, f);
                        apply_font(&ui.brands.handle, f);
                        apply_font(&ui.sub.handle, f);
                        apply_font(&ui.search.handle, f);
                        apply_font(&ui.brand_q.handle, f);
                        ui.btn_font.set_text(if big { "字体 中" } else { "字体 大" });
                    } else if handle == ui.btn_all.handle {
                        {
                            let mut s = state.borrow_mut();
                            for (b, _, _) in s.brands.clone() {
                                s.brand_filter.insert(b);
                            }
                            s.rebuild();
                        }
                        refresh(&ui, &state);
                    } else if handle == ui.btn_none.handle {
                        {
                            let mut s = state.borrow_mut();
                            s.brand_filter.clear();
                            s.rebuild();
                        }
                        refresh(&ui, &state);
                    } else if handle == ui.b_ok.handle {
                        {
                            let mut s = state.borrow_mut();
                            s.root_a = ui.t_root_a.text();
                            s.root_b = ui.t_root_b.text();
                            s.out = ui.t_out.text();
                            s.dry_run = ui.chk_dry.check_state() == nwg::CheckBoxState::Checked;
                        }
                        ui.dlg.set_visible(false);
                        set_status(&ui, "目录设置已保存");
                    } else if handle == ui.chk_other.handle {
                        let mut s = state.borrow_mut();
                        s.include_other =
                            ui.chk_other.check_state() == nwg::CheckBoxState::Checked;
                        s.rebuild();
                        drop(s);
                        refresh(&ui, &state);
                    } else if handle == ui.b_m0.handle {
                        state.borrow_mut().mode = "brand-pack".into();
                        set_status(&ui, "放置方式：厂牌/包名");
                    } else if handle == ui.b_m1.handle {
                        state.borrow_mut().mode = "brand".into();
                        set_status(&ui, "放置方式：只按厂牌");
                    } else if handle == ui.b_m2.handle {
                        state.borrow_mut().mode = "pack".into();
                        set_status(&ui, "放置方式：只按包名");
                    }
                }
                E::OnTextInput => {
                    if handle == ui.search.handle {
                        let v = ui.search.text();
                        {
                            let mut s = state.borrow_mut();
                            s.pack_search = v;
                            s.rebuild();
                        }
                        refresh_packs_only(&ui, &state);
                    } else if handle == ui.brand_q.handle {
                        let v = ui.brand_q.text().to_lowercase();
                        state.borrow_mut().brand_search = v;
                        refresh_brands(&ui, &state);
                    }
                }
                E::OnListViewClick => {
                    if handle == ui.brands.handle {
                        let (row, _) = evt_data.on_list_view_item_index();
                        let name = state.borrow().brand_shown.get(row).cloned();
                        if let Some(name) = name {
                            {
                                let mut s = state.borrow_mut();
                                if !s.brand_filter.remove(&name) {
                                    s.brand_filter.insert(name);
                                }
                                s.rebuild();
                            }
                            refresh(&ui, &state);
                        }
                    }
                }
                E::OnListViewDoubleClick => {
                    if handle == ui.packs.handle {
                        let (row, _) = evt_data.on_list_view_item_index();
                        let dir = state.borrow().packs.get(row).map(|p| p.dir.clone());
                        if let Some(d) = dir {
                            match open_folder(&d) {
                                Ok(how) => set_status(&ui, &format!("已打开（{}）：{}", how, d)),
                                Err(e) => set_status(&ui, &format!("打开失败：{}", e)),
                            }
                        }
                    }
                }
                E::OnListViewRightClick => {
                    if handle == ui.packs.handle {
                        let (row, _) = evt_data.on_list_view_item_index();
                        ui.packs.select_item(row, true);
                        let (x, y) = nwg::GlobalCursor::position();
                        ui.menu.popup(x, y);
                    }
                }
                E::OnMenuItemSelected => {
                    let row = ui.packs.selected_item().unwrap_or(0);
                    let picked = state.borrow().packs.get(row).cloned();
                    let Some(p) = picked else { return };
                    if handle == ui.mi_open.handle {
                        match open_folder(&p.dir) {
                            Ok(how) => set_status(&ui, &format!("已打开（{}）：{}", how, p.dir)),
                            Err(e) => set_status(&ui, &format!("打开失败：{}", e)),
                        }
                    } else if handle == ui.mi_copy.handle {
                        let w = hwnd_of(&ui.window.handle);
                        copy_text(w, &p.dir);
                        set_status(&ui, &format!("已复制包路径：{}", p.dir));
                    } else if handle == ui.mi_only_pack.handle {
                        {
                            let mut s = state.borrow_mut();
                            s.brand_filter.clear();
                            s.pack_search = p.pack.clone();
                            s.rebuild();
                        }
                        ui.search.set_text(&p.pack);
                        refresh(&ui, &state);
                        set_status(&ui, &format!("只看包：{}", p.pack));
                    } else if handle == ui.mi_only_brand.handle {
                        {
                            let mut s = state.borrow_mut();
                            s.pack_search.clear();
                            s.brand_filter.clear();
                            s.brand_filter.insert(p.brand.clone());
                            s.rebuild();
                        }
                        ui.search.set_text("");
                        refresh(&ui, &state);
                        set_status(&ui, &format!("只看厂牌：{}", p.brand));
                    }
                }
                _ => {}
            }
        })
    };

    layout(&ui);

    if selftest {
        let real = std::env::args().any(|a| a == "--real");
        if real {
            let mut all: Vec<Rec> = Vec::new();
            for root in [r"E:\Sample Pack", r"E:\采样包"] {
                let p = std::path::PathBuf::from(root);
                if p.is_dir() {
                    all.extend(scan::scan_all(&p, 8, 2000, |_, _| {}));
                }
            }
            let d = scan::mark_dups(&mut all, Dedupe::Pack);
            {
                let mut s = state.borrow_mut();
                s.recs = all;
                s.rebuild();
                s.status = format!(
                    "扫描完成 · {} 个预设 · {} 个包 · {} 个厂牌 · 包内重复 {}",
                    s.recs.len(),
                    s.total_packs,
                    s.brands.len(),
                    d
                );
            }
            let msg = state.borrow().status.clone();
            refresh(&ui, &state);
            set_status(&ui, &msg);
            ui.progress.set_pos(100);
        } else {
            demo_fill(&ui, &state);
        }
        let rep = build_report(&ui);
        let h = hwnd_of(&ui.window.handle) as usize;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(2500));
            write_shot(h, rep);
            std::process::exit(0);
        });
    }

    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&handler);
}

fn set_status(ui: &Ui, s: &str) {
    ui.status.set_text(s);
    ui.sub.set_text(s);
}

fn layout(ui: &Ui) {
    let (w, h) = ui.window.size();
    let (w, h) = (w as i32, h as i32);
    let left_w = 298;
    let top = 156;
    let bottom = h - 96;
    let body_h = (bottom - top).max(140);
    ui.brands.set_size(left_w as u32, body_h as u32);
    ui.packs.set_position(left_w + 32, top);
    ui.packs
        .set_size((w - left_w - 52).max(360) as u32, body_h as u32);
    ui.progress.set_position(left_w + 32, bottom + 12);
    ui.progress
        .set_size((w - left_w - 52).max(360) as u32, 18);
    let sw = (w - 1018).clamp(200, 620);
    ui.search.set_size(sw as u32, 36);
}

fn refresh(ui: &Ui, state: &Rc<RefCell<State>>) {
    refresh_brands(ui, state);
    refresh_packs_only(ui, state);
}

fn refresh_brands(ui: &Ui, state: &Rc<RefCell<State>>) {
    let mut s = state.borrow_mut();
    let q = s.brand_search.clone();
    let list = s.brands.clone();
    let filter = s.brand_filter.clone();
    ui.brands.set_redraw(false);
    ui.brands.clear();
    let mut shown = Vec::new();
    for (b, n, sz) in list.iter() {
        if !q.is_empty() && !b.to_lowercase().contains(&q) {
            continue;
        }
        let mark = if filter.contains(b) { "☑" } else { "☐" };
        let line = format!("{} {}    {} 个 · {}", mark, b, n, human(*sz));
        ui.brands.insert_item(line.as_str());
        shown.push(b.clone());
    }
    ui.brands.set_redraw(true);
    s.brand_shown = shown;
    let (nb, sel) = (s.brands.len(), s.brand_filter.len());
    ui.brand_hdr
        .set_text(&format!("厂牌 {}（已选 {}）", nb, sel));
}

fn refresh_packs_only(ui: &Ui, state: &Rc<RefCell<State>>) {
    let s = state.borrow();
    ui.packs.set_redraw(false);
    ui.packs.clear();
    for (i, idx) in s.view.iter().enumerate() {
        let p = &s.packs[*idx];
        // 第 0 列用 insert_item 建行，其余列用 update_item 填
        ui.packs.insert_item(nwg::InsertListViewItem {
            index: None,
            column_index: 0,
            text: Some(p.kind.tag().to_string()),
        });
        for (col, txt) in [
            (1, p.brand.clone()),
            (2, p.pack.clone()),
            (3, p.count.to_string()),
            (4, human(p.size)),
        ] {
            ui.packs.update_item(
                i,
                nwg::InsertListViewItem {
                    index: Some(i as i32),
                    column_index: col,
                    text: Some(txt),
                },
            );
        }
    }
    ui.packs.set_redraw(true);
    ui.sub.set_text(&format!(
        "{} 个包 · {} 个预设 · {}",
        s.view.len(),
        s.shown_presets(),
        if s.brand_filter.is_empty() {
            "全部厂牌".to_string()
        } else {
            format!("已选 {} 个厂牌", s.brand_filter.len())
        }
    ));
}

fn do_scan(
    ui: &Rc<Ui>,
    state: &Rc<RefCell<State>>,
    slot: &Arc<Mutex<Option<(Vec<Rec>, Option<String>)>>>,
    sender: &nwg::NoticeSender,
) {
    {
        let mut s = state.borrow_mut();
        if s.busy {
            set_status(ui, "正在扫描，请稍候");
            return;
        }
        s.busy = true;
    }
    set_status(ui, "扫描中…");
    ui.progress.set_pos(5);
    let roots = {
        let s = state.borrow();
        let mut v = Vec::new();
        if !s.root_a.trim().is_empty() {
            v.push(s.root_a.clone());
        }
        if !s.root_b.trim().is_empty() {
            v.push(s.root_b.clone());
        }
        v
    };
    let slot = slot.clone();
    let sender = sender.clone();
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
            all.extend(scan::scan_all(&p, threads, 4000, |_, _| {}));
        }
        scan::mark_dups(&mut all, Dedupe::Pack);
        if err.is_none() && all.is_empty() {
            err = Some("没有扫描到 Serum 预设".to_string());
        }
        if let Ok(mut g) = slot.lock() {
            *g = Some((all, err));
        }
        sender.notice();
    });
}

fn do_organize(ui: &Rc<Ui>, state: &Rc<RefCell<State>>, sender: &nwg::NoticeSender) {
    let (recs, out, mode, dry) = {
        let s = state.borrow();
        if s.view.is_empty() {
            drop(s);
            set_status(ui, "没有可整理的数据，先扫描");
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
    set_status(
        ui,
        &format!("整理中…（{} 个预设 → {}）", recs.len(), out),
    );
    let sender = sender.clone();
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
        let _ = std::fs::write(
            "整理结果.txt",
            format!(
                "写入 {}\n跳过 {}\n失败 {}\n目录 {}\n耗时 {:.1}s\n{}",
                st.written,
                st.skipped,
                st.failed,
                st.dirs,
                st.secs,
                st.errors.join("\n")
            ),
        );
        sender.notice();
    });
}

// ================================================================ 自检 / 截图
fn demo_fill(ui: &Ui, state: &Rc<RefCell<State>>) {
    {
        let mut s = state.borrow_mut();
        let demo = [
            ("Serum2", "Echo Sound Works", "AWAKE Vol.2 Illenium - Serum Presets", 154usize, 812_000_000u64),
            ("Serum2", "Aubit", "Awake Vol. 1 for Serum", 200, 1_020_000_000),
            ("Serum2", "Surge Sounds", "The Sky - Serum Presets", 128, 640_000_000),
            ("Serum1", "Dropgun Samples", "Future House Essentials", 96, 410_000_000),
            ("Serum2", "未标注", "Big EDM Melodic Future MYTHS", 163, 730_000_000),
            ("Serum2", "Lonely Studios", "Lonely Bundle Vol.1", 95, 512_000_000),
        ];
        for (_, brand, pack, n, sz) in demo {
            s.packs.push(PackRow {
                kind: Kind::Serum2,
                brand: brand.to_string(),
                pack: pack.to_string(),
                count: n,
                size: sz,
                dir: r"E:\Sample Pack".to_string(),
                sample: format!(r"E:\Sample Pack\{}\a.fxp", pack),
            });
            s.brands.push((brand.to_string(), n, sz));
        }
        s.brands.sort_by(|a, b| b.1.cmp(&a.1));
        s.view = (0..s.packs.len()).collect();
    }
    refresh(ui, state);
    set_status(ui, "扫描完成 · 15552 个预设 · 350 个包 · 113 个厂牌");
    let _ = rename_columns(ui);
}

fn rename_columns(_ui: &Ui) -> Result<(), ()> {
    Ok(())
}

fn build_report(ui: &Ui) -> String {
    let mut rep = String::new();
    let (cw, ch) = ui.window.size();
    rep.push_str(&format!("窗口客户区: {} x {}\n", cw, ch));
    rep.push_str(&format!(
        "字体: 微软雅黑 {}px 粗体(标题28/表头21) + {}px 正文，GDI ClearType\n",
        28, 19
    ));
    rep.push_str("配色: 列表底色 RGB(255,255,255) 文字 RGB(0,0,0) → 对比度 21:1\n");
    rep.push_str("右键: 原生 TrackPopupMenu（Menu::popup），不依赖自绘\n");
    rep.push_str(&format!(
        "表格列: 类型 {} / 厂牌 {} / 包名 {} / 预设 {} / 大小 {}\n",
        ui.packs.column(0, 64).map(|c| c.text).unwrap_or_default(),
        ui.packs.column(1, 64).map(|c| c.text).unwrap_or_default(),
        ui.packs.column(2, 64).map(|c| c.text).unwrap_or_default(),
        ui.packs.column(3, 64).map(|c| c.text).unwrap_or_default(),
        ui.packs.column(4, 64).map(|c| c.text).unwrap_or_default(),
    ));
    rep.push_str(&format!("表格行数: {}\n", ui.packs.len()));
    rep.push_str(&format!("厂牌行数: {}\n", ui.brands.len()));
    for r in 0..ui.packs.len().min(3) {
        let cells: Vec<String> = (0..5)
            .map(|c| {
                ui.packs
                    .item(r, c, 256)
                    .map(|i| i.text)
                    .unwrap_or_default()
            })
            .collect();
        rep.push_str(&format!("第{}行: {}\n", r + 1, cells.join(" | ")));
    }
    rep.push_str(&format!(
        "打开目录实测: {}\n",
        match open_folder(r"E:\Sample Pack") {
            Ok(how) => format!("成功（{}）", how),
            Err(e) => format!("失败：{}", e),
        }
    ));

    rep
}

fn write_shot(hw: usize, mut rep: String) {
    let h = hw as HWND;
    let mut rc = RECT::default();
    unsafe {
        GetClientRect(h, &mut rc);
    }
    unsafe {
        UpdateWindow(h);
    }
    // PrintWindow 截图
    let (w, chh) = (rc.right - rc.left, rc.bottom - rc.top);
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let bmp = CreateCompatibleBitmap(screen, w, chh);
        let old = SelectObject(mem, bmp);
        let ok = PrintWindow(h, mem, 2); // PW_RENDERFULLCONTENT
        rep.push_str(&format!("PrintWindow: {}\n", if ok != 0 { "成功" } else { "失败" }));
        let mut bi = BITMAPINFO {
            header: BITMAPINFOHEADER {
                bi_size: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: w,
                bi_height: -chh,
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
        let stride = ((w * 3 + 3) / 4) * 4;
        let mut buf = vec![0u8; (stride * chh) as usize];
        let got = GetDIBits(mem, bmp, 0, chh as u32, buf.as_mut_ptr(), &mut bi, 0);
        SelectObject(mem, old);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        if got != 0 {
            // ---------------- 像素统计：证明"字真的画出来了、对比度是多少"
            let scan = |x0: i32, y0: i32, x1: i32, y1: i32, tag: &str| -> String {
                let mut dark = 0u64;
                let mut light = 0u64;
                let mut minl = 255u32;
                let mut maxl = 0u32;
                let mut total = 0u64;
                let mut levels = std::collections::HashSet::new();
                for y in y0.max(0)..y1.min(chh) {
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
                    "{}: 像素 {} · 近黑(≤30) {} · 近白(≥225) {} · 亮度 {}..{} · 对比 ≈ {:.1}:1 · 灰阶档 {}\n",
                    tag, total, dark, light, minl, maxl, ratio, levels.len()
                )
            };
            rep.push_str(&scan(340, 160, 1570, 430, "表格区"));
            rep.push_str(&scan(22, 160, 300, 700, "厂牌区"));
            rep.push_str(&scan(10, 8, 990, 96, "顶栏区"));
            rep.push_str(&scan(0, chh - 40, w, chh, "底部状态栏"));

            let mut out: Vec<u8> = Vec::with_capacity(buf.len() + 64);
            let file_size = 54 + buf.len() as u32;
            out.extend_from_slice(b"BM");
            out.extend_from_slice(&file_size.to_le_bytes());
            out.extend_from_slice(&[0u8; 4]);
            out.extend_from_slice(&54u32.to_le_bytes());
            out.extend_from_slice(&40u32.to_le_bytes());
            out.extend_from_slice(&w.to_le_bytes());
            out.extend_from_slice(&chh.to_le_bytes());
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&24u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(buf.len() as u32).to_le_bytes());
            out.extend_from_slice(&2835u32.to_le_bytes());
            out.extend_from_slice(&2835u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            for row in (0..chh).rev() {
                let s0 = (row * stride) as usize;
                out.extend_from_slice(&buf[s0..s0 + stride as usize]);
            }
            let _ = std::fs::write("winui-shot.bmp", &out);
            rep.push_str("截图: winui-shot.bmp\n");
        }
    }
    let _ = std::fs::write("winui-selftest.txt", &rep);
}