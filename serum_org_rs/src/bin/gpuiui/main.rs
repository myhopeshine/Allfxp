//! serum-org-gui-gpui — 基于 gpui-kit 的现代化音色整理工具。
//!
//! - GUI 子系统启动（无控制台黑框）；诊断参数下自动连接父控制台输出。
//! - 支持 Serum 1 / Serum 2 / Sylenth1 识别、增量扫描缓存、明暗双主题切换、无子进程打开文件夹。

#![cfg_attr(windows, windows_subsystem = "windows")]

use gpui_kit::component::TitleBar;
use gpui_kit::*;

mod app;
mod config;
mod pack_table;
mod settings_sheet;
mod sidebar;
mod win;

use app::SerumApp;

const ERROR_LOG: &str = "serum-org-gui-gpui-error.log";

#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            sa: *mut core::ffi::c_void,
            creation: u32,
            flags: u32,
            template: isize,
        ) -> isize;
        fn SetStdHandle(n: u32, h: isize) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_WRITE: u32 = 0x2;
    const OPEN_EXISTING: u32 = 3;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            let name: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
            let con = CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                FILE_SHARE_WRITE,
                core::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                0,
            );
            if con != 0 && con != -1 {
                SetStdHandle(STD_OUTPUT_HANDLE, con);
                SetStdHandle(STD_ERROR_HANDLE, con);
            }
        }
    }
}

#[cfg(not(windows))]
fn attach_parent_console() {}

fn setup_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        use std::io::Write as _;
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(ERROR_LOG)
        {
            let _ = writeln!(f, "[epoch {}] {}", ts, info);
        }
        eprintln!("panic (logged to {}): {}", ERROR_LOG, info);
    }));
}

fn run_logic_selftest() {
    use serum_org::theme;
    println!("serum-org-gui-gpui --selftest（逻辑层 + Sylenth1 + 对比度）");
    println!("-----------------------------------------------------------");
    let results = serum_org::state::logic_selftest();
    let mut failed = 0usize;
    for (name, ok, detail) in &results {
        println!("[{}] {:<28} {}", if *ok { " OK " } else { "FAIL" }, name, detail);
        if !ok {
            failed += 1;
        }
    }
    println!("-----------------------------------------------------------");
    println!(
        "对比度自检: 浅色 正文 {:.1}:1 次级 {:.1}:1 | 暗色 正文 {:.1}:1 次级 {:.1}:1（均需 ≥ 4.5）",
        theme::contrast_fg_bg(),
        theme::contrast_muted_bg(),
        theme::contrast_fg_bg_dark(),
        theme::contrast_muted_bg_dark(),
    );
    if theme::contrast_fg_bg() < 4.5
        || theme::contrast_muted_bg() < 4.5
        || theme::contrast_fg_bg_dark() < 4.5
        || theme::contrast_muted_bg_dark() < 4.5
    {
        failed += 1;
        println!("[FAIL] 对比度不足");
    }
    println!("共 {} 项，失败 {} 项", results.len() + 1, failed);
    if failed > 0 {
        std::process::exit(1);
    }
}

fn run_scan_probe() {
    use serum_org::types::Kind;
    use std::time::Duration;

    let mut m = serum_org::state::AppModel::with_defaults();
    println!("源目录：{:?}", m.roots);
    if m.roots.is_empty() {
        println!("没有可用源目录");
        std::process::exit(1);
    }
    let t0 = std::time::Instant::now();
    m.do_scan();
    while m.busy {
        std::thread::sleep(Duration::from_millis(100));
        m.pump();
    }
    let elapsed1 = t0.elapsed().as_secs_f64();
    let s1 = m.recs.iter().filter(|r| r.kind == Kind::Serum1).count();
    let s2 = m.recs.iter().filter(|r| r.kind == Kind::Serum2).count();
    let sy1 = m.recs.iter().filter(|r| r.kind == Kind::Sylenth1).count();
    let ot = m.recs.iter().filter(|r| r.kind == Kind::Other).count();
    let dups = m.recs.iter().filter(|r| r.dup_of.is_some()).count();

    m.rebuild_view();
    let vis_presets = m.visible_count();
    let vis_packs = m.view.len();

    // 验证 Serum 基线（排除 Sylenth1 与 Other）
    m.kind_filter = 1; // Serum 1
    m.rebuild_view();
    let s1_vis_presets = m.visible_count();
    let s1_vis_packs = m.view.len();

    m.kind_filter = 3; // Sylenth1
    m.rebuild_view();
    let syl_vis_presets = m.visible_count();
    let syl_vis_packs = m.view.len();

    m.kind_filter = 0;
    m.set_include_other(true);
    m.rebuild_view();
    let vis_presets_incl = m.visible_count();
    let vis_packs_incl = m.view.len();

    println!("-----------------------------------------------------------");
    println!("总预设        {}", m.recs.len());
    println!("分型明细      S1={}  S2={}  Sylenth1={}  Other={}", s1, s2, sy1, ot);
    println!("总包数        {}", m.summary.total_packs);
    println!("厂牌          {}", m.brands.len());
    println!("包内重复      {}", dups);
    println!("默认可见      {} 预设 / {} 包（S1+S2+SY1）", vis_presets, vis_packs);
    println!("纯 Serum1     {} 预设 / {} 包（期望 12264 / 267）", s1_vis_presets, s1_vis_packs);
    println!("纯 Sylenth1   {} 预设 / {} 包", syl_vis_presets, syl_vis_packs);
    println!("含全部Other   {} 预设 / {} 包（期望 14103 / 377）", vis_presets_incl, vis_packs_incl);
    println!("总量          {}", serum_org::types::human(m.summary.total_size));
    println!("本次扫描耗时  {:.2}s", elapsed1);

    // 回归校验：melo / Surge Sounds / 8 条回归包
    m.set_include_other(false);
    m.kind_filter = 1;
    m.pack_search = "melo".to_string();
    m.rebuild_view();
    println!("[搜索 melo (S1)]  {} 包 / {} 预设（期望 12 包 / 851 预设）", m.view.len(), m.visible_count());

    m.pack_search.clear();
    m.brand_filter.insert("Surge Sounds".to_string());
    m.rebuild_view();
    println!("[Surge Sounds (S1)] {} 包 / {} 预设（期望 10 包 / 1460 预设）", m.view.len(), m.visible_count());

    m.brand_filter.clear();
    m.rebuild_view();
    let mut reg_miss = 0usize;
    for want in [
        "AWAKE Vol.2 Illenium - Serum Presets",
        "Bouncer - Serum Presets",
        "Surge Sounds - The Sky - Serum Presets",
        "Aubit - Awake Vol. 1 for Serum",
        "Serum - Ultrasonic - Future Bass Essentials Vol.2",
        "Surge Sounds - Melo - Serum Presets",
        "Disformity Future Bounce for Serum Vol. 2",
        "Big EDM Melodic Future MYTHS",
    ] {
        if m.view.iter().any(|p| p.pack == want) {
            println!("  OK   {}", want);
        } else {
            println!("  MISS {}", want);
            reg_miss += 1;
        }
    }
    println!("回归包缺失: {}", reg_miss);

    // 二次增量缓存扫描计时对照
    let t1 = std::time::Instant::now();
    m.do_scan();
    while m.busy {
        std::thread::sleep(Duration::from_millis(50));
        m.pump();
    }
    println!("二次缓存扫描耗时: {:.2}s（{}）", t1.elapsed().as_secs_f64(), m.status);
}

fn build_window_options(cx: &App) -> WindowOptions {
    let bounds = WindowBounds::centered(size(px(1280.), px(820.)), cx);
    WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(960.), px(620.))),
        ..TitleBar::window_options()
    }
}

fn run_verify() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            let opts = build_window_options(cx);
            gpui_kit::open_window(opts, cx, |window, cx| cx.new(|cx| SerumApp::new(window, cx)))
                .expect("open gpui window");
            cx.activate(true);
            cx.spawn(async |cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2500))
                    .await;
                cx.update(|cx| {
                    cx.quit();
                });
            })
            .detach();
        });
}

fn run_gui() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let opts = build_window_options(cx);
            gpui_kit::open_window(opts, cx, |window, cx| cx.new(|cx| SerumApp::new(window, cx)))
                .expect("open gpui window");
            cx.activate(true);
        });
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    setup_panic_hook();
    win::init_win32();

    if args.iter().any(|a| {
        a == "--selftest" || a == "--scan-probe" || a == "--open-test" || a == "--open-stress"
    }) {
        attach_parent_console();
    }

    if args.iter().any(|a| a == "--selftest") {
        run_logic_selftest();
        return;
    }
    if args.iter().any(|a| a == "--scan-probe") {
        run_scan_probe();
        return;
    }
    if args.iter().any(|a| a == "--verify") {
        run_verify();
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--open-test") {
        let target = args
            .get(i + 1)
            .cloned()
            .unwrap_or_else(|| r"E:\Sample Pack".to_string());
        println!("open-test 目标 = {}", target);
        match win::open_folder(&target) {
            Ok(how) => println!("OK（{}）", how),
            Err(e) => {
                println!("FAIL：{}", e);
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(i) = args.iter().position(|a| a == "--open-stress") {
        let target = args
            .get(i + 1)
            .cloned()
            .unwrap_or_else(|| r"E:\Sample Pack".to_string());
        let times: usize = args.get(i + 2).and_then(|s| s.parse().ok()).unwrap_or(10);
        println!("open-stress 目标 = {} × {} 次", target, times);
        for k in 1..=times {
            match win::open_folder(&target) {
                Ok(how) => println!("  [{}/{}] OK ({})", k, times, how),
                Err(e) => {
                    println!("  [{}/{}] FAIL: {}", k, times, e);
                    std::process::exit(1);
                }
            }
        }
        return;
    }

    run_gui();
}
