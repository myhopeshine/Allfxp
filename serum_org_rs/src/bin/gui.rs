//! serum-org-gui —— 纯 Rust 原生界面（eframe / egui）
//!
//! 左栏管源目录与厂牌筛选，中间是包列表（列宽可拖动），右键任意一行可在
//! 资源管理器里打开包所在位置。扫描与整理都在后台线程跑。

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use eframe::egui;
use egui_extras::{Column, TableBuilder};
use serum_org::organize::{self, OrgOpts, Stats};
use serum_org::scan::{self, Dedupe};
use serum_org::types::{human, Kind, Rec};

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;

// ---------------------------------------------------------------- 消息
enum Msg {
    Progress { phase: String, done: usize, total: usize },
    Records(Vec<Rec>),
    ScanDone { secs: f64 },
    OrgDone(Stats),
    Error(String),
}

// ---------------------------------------------------------------- 行内动作
enum Act {
    /// 在资源管理器打开目录
    Open(String),
    /// 在资源管理器里选中某个文件
    Select(String),
    /// 复制路径到剪贴板
    Copy(String),
    OnlyBrand(String),
    OnlyPack(String),
    ClearBrands,
}

// ---------------------------------------------------------------- 视图行
struct PackRow {
    kind: Kind,
    brand: String,
    pack: String,
    count: usize,
    size: u64,
    dir: String,
    sample: String,
}

const MODES: &[(&str, &str, &str)] = &[
    ("kind-pack", "类型 / 包名", "Serum 1\\<包名>"),
    ("brand-pack", "厂牌 / 包名", "<厂牌>\\<包名>"),
    ("kind-brand", "类型 / 厂牌", "Serum 1\\<厂牌>"),
    ("brand", "只按厂牌", "<厂牌>"),
    ("pack", "只按包名", "<包名>"),
    ("kind", "只按类型", "Serum 1"),
];

/// 目录设置窗口的内容宽度（常量，避开 available_width 回授）
const CFG_W: f32 = 392.0;

fn main() -> eframe::Result<()> {
    std::panic::set_hook(Box::new(|info| {
        let _ = std::fs::write("serum-org-gui-error.log", format!("panic: {}\n", info));
    }));

    if std::env::args().any(|a| a == "--selftest") {
        run_selftest();
        return Ok(());
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            // 物理窗口 1878×1188，配合下面的 ZOOM=1.5 → 布局区仍是 1252×792 逻辑点，
            // 但字体按 1.5 倍设备像素栅格化：又大又锐，不是把小字拉大。
            .with_inner_size([1878.0, 1188.0])
            .with_min_inner_size([1320.0, 810.0])
            .with_title("Serum 音色整理"),
        ..Default::default()
    };

    eframe::run_native(
        "serum-org-gui",
        native_options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

// ---------------------------------------------------------------- App
/// 界面缩放：字体按 1.5 倍设备像素栅格化，等于原生超采样，比单纯放大字号清楚得多
const ZOOM: f32 = 1.5;

/// 右键菜单的目标行
#[derive(Clone)]
struct CtxMenu {
    pos: egui::Pos2,
    brand: String,
    pack: String,
    dir: String,
    sample: String,
    /// 打开时的帧号：创建它的那一帧不响应「点别处关闭」
    born: u64,
}

struct App {
    roots: Vec<String>,
    root_input: String,
    out: String,
    mode: String,
    conflict: String,
    include_other: bool,
    dedupe_global: bool,
    dry_run: bool,

    recs: Vec<Rec>,
    brands: Vec<(String, usize, u64)>,
    brand_filter: HashSet<String>,
    brand_search: String,
    pack_search: String,
    kind_filter: usize,

    view: Vec<PackRow>,
    view_dirty: bool,
    selected: Option<usize>,

    progress: (String, usize, usize),
    status: String,
    busy: bool,
    rx: Option<Receiver<Msg>>,
    ctx: Option<egui::Context>,

    show_roots: bool,
    /// 自绘右键菜单（不依赖 egui 的 menu 机制，避免再被内部守卫坑掉）
    menu: Option<CtxMenu>,
    frame_no: u64,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        cc.egui_ctx.set_zoom_factor(ZOOM);
        Self::with_defaults()
    }

    fn with_defaults() -> Self {
        let mut roots = Vec::new();
        for p in [r"E:\Sample Pack", r"E:\采样包"] {
            if std::path::Path::new(p).is_dir() {
                roots.push(p.to_string());
            }
        }
        Self {
            roots,
            root_input: String::new(),
            out: r"E:\Serum_Organized".to_string(),
            mode: "brand-pack".to_string(),
            conflict: "skip".to_string(),
            include_other: false,
            dedupe_global: false,
            dry_run: false,
            recs: Vec::new(),
            brands: Vec::new(),
            brand_filter: HashSet::new(),
            brand_search: String::new(),
            pack_search: String::new(),
            kind_filter: 0,
            view: Vec::new(),
            view_dirty: true,
            selected: None,
            progress: (String::new(), 0, 0),
            status: "就绪 · 添加源目录后点「扫描」".to_string(),
            busy: false,
            rx: None,
            ctx: None,
            show_roots: true,
            menu: None,
            frame_no: 0,
        }
    }

    // ------------------------------------------------ 数据
    fn dedupe(&self) -> Dedupe {
        if self.dedupe_global {
            Dedupe::Global
        } else {
            Dedupe::Pack
        }
    }

    fn matches(&self, r: &Rec) -> bool {
        if !self.include_other && r.kind == Kind::Other {
            return false;
        }
        match self.kind_filter {
            1 if r.kind != Kind::Serum1 => return false,
            2 if r.kind != Kind::Serum2 => return false,
            3 if r.kind != Kind::Other => return false,
            _ => {}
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

    fn visible_count(&self) -> usize {
        self.recs
            .iter()
            .filter(|r| r.dup_of.is_none() && self.matches(r))
            .count()
    }

    fn visible_recs(&self) -> Vec<Rec> {
        self.recs
            .iter()
            .filter(|r| r.dup_of.is_none() && self.matches(r))
            .cloned()
            .collect()
    }

    fn rebuild_brands(&mut self) {
        let mut m: HashMap<String, (usize, u64)> = HashMap::new();
        for r in &self.recs {
            let e = m.entry(r.brand.clone()).or_insert((0, 0));
            e.0 += 1;
            e.1 += r.size;
        }
        let mut v: Vec<(String, usize, u64)> = m.into_iter().map(|(k, (n, s))| (k, n, s)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.brands = v;
        self.view_dirty = true;
    }

    fn rebuild_view(&mut self) {
        let mut m: HashMap<(Kind, String, String), (usize, u64, String, String)> = HashMap::new();
        for r in &self.recs {
            if r.dup_of.is_some() || !self.matches(r) {
                continue;
            }
            let k = (r.kind, r.brand.clone(), r.pack.clone());
            let e = m
                .entry(k)
                .or_insert((0, 0, pack_dir(r), r.path.clone()));
            e.0 += 1;
            e.1 += r.size;
        }
        let mut v: Vec<PackRow> = m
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
        v.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.pack.cmp(&b.pack)));
        self.view = v;
        self.view_dirty = false;
    }

    // ------------------------------------------------ 动作
    fn do_scan(&mut self) {
        if self.busy {
            return;
        }
        if self.roots.is_empty() {
            self.status = "先添加至少一个源目录".into();
            return;
        }
        let (tx, rx): (Sender<Msg>, Receiver<Msg>) = channel();
        self.rx = Some(rx);
        self.busy = true;
        self.recs.clear();
        self.brands.clear();
        self.brand_filter.clear();
        self.view.clear();
        self.selected = None;
        self.view_dirty = true;
        self.status = "扫描中…".into();
        self.progress = ("扫描".into(), 0, 0);

        let roots = self.roots.clone();
        let ctx = self.ctx.clone();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8);

        thread::spawn(move || {
            let started = std::time::Instant::now();
            for root in roots {
                let path = std::path::PathBuf::from(&root);
                if !path.is_dir() {
                    let _ = tx.send(Msg::Error(format!("目录不存在：{}", root)));
                    continue;
                }
                let tx2 = tx.clone();
                let ctx2 = ctx.clone();
                let mut last = 0usize;
                let recs = scan::scan_all(&path, threads, 2000, |done, total| {
                    if done == 0 || done == total || done - last >= 1000 {
                        last = done;
                        let _ = tx2.send(Msg::Progress { phase: "扫描".into(), done, total });
                        if let Some(c) = &ctx2 {
                            c.request_repaint();
                        }
                    }
                });
                let _ = tx.send(Msg::Records(recs));
                if let Some(c) = &ctx {
                    c.request_repaint();
                }
            }
            let _ = tx.send(Msg::ScanDone { secs: started.elapsed().as_secs_f64() });
            if let Some(c) = &ctx {
                c.request_repaint();
            }
        });
    }

    fn do_organize(&mut self) {
        if self.busy {
            return;
        }
        let recs = self.visible_recs();
        if recs.is_empty() {
            self.status = "当前筛选没有可整理的预设".into();
            return;
        }
        let out = self.out.trim().to_string();
        if out.is_empty() {
            self.status = "请填写输出目录".into();
            return;
        }

        let (tx, rx): (Sender<Msg>, Receiver<Msg>) = channel();
        self.rx = Some(rx);
        self.busy = true;
        self.status = format!("整理 {} 个…", recs.len());
        self.progress = ("整理".into(), 0, 0);

        let opts = OrgOpts {
            out: std::path::PathBuf::from(&out),
            mode: self.mode.clone(),
            move_files: false,
            dry_run: self.dry_run,
            conflict: self.conflict.clone(),
        };
        let ctx = self.ctx.clone();
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8);

        thread::spawn(move || {
            let _ = std::fs::create_dir_all(&opts.out);
            let tx2 = tx.clone();
            let ctx2 = ctx.clone();
            let mut last = 0usize;
            let stats = organize::run(&recs, &opts, threads, 500, |done, total| {
                if done == 0 || done == total || done - last >= 300 {
                    last = done;
                    let _ = tx2.send(Msg::Progress { phase: "整理".into(), done, total });
                    if let Some(c) = &ctx2 {
                        c.request_repaint();
                    }
                }
            });
            let _ = tx.send(Msg::OrgDone(stats));
            if let Some(c) = &ctx {
                c.request_repaint();
            }
        });
    }

    fn pump(&mut self) {
        let mut msgs: Vec<Msg> = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        let mut got = false;
        for m in msgs {
            match m {
                Msg::Progress { phase, done, total } => self.progress = (phase, done, total),
                Msg::Records(rs) => {
                    self.recs.extend(rs);
                    got = true;
                }
                Msg::ScanDone { secs } => {
                    let dups = {
                        let dm = self.dedupe();
                        scan::mark_dups(&mut self.recs, dm)
                    };
                    self.rebuild_brands();
                    self.view_dirty = true;
                    self.busy = false;
                    self.rx = None;
                    let nb = self.brands.len();
                    self.status = format!(
                        "扫描完成 {:.2}s · {} 预设 · {} 包 · {} 厂牌 · 包内重复 {}",
                        secs,
                        self.recs.len(),
                        scan::count_packs(&self.recs),
                        nb,
                        dups
                    );
                }
                Msg::OrgDone(st) => {
                    self.busy = false;
                    self.rx = None;
                    let extra = if st.errors.is_empty() {
                        String::new()
                    } else {
                        format!(" · 首个错误：{}", st.errors[0])
                    };
                    self.status = if st.planned > 0 {
                        format!("演练完成 {:.2}s · 计划 {} · {} 个目录{}", st.secs, st.planned, st.dirs, extra)
                    } else {
                        format!(
                            "整理完成 {:.2}s · 写入 {} · 跳过 {} · 失败 {} · {} 个目录{}",
                            st.secs, st.written, st.skipped, st.failed, st.dirs, extra
                        )
                    };
                }
                Msg::Error(e) => {
                    self.status = e;
                    self.busy = false;
                    self.rx = None;
                }
            }
        }
        if got {
            self.rebuild_brands();
        }
    }

    fn apply(&mut self, acts: Vec<Act>, ctx: &egui::Context) {
        for a in acts {
            match a {
                Act::Open(d) => match open_folder(&d) {
                    Ok(how) => self.status = format!("已打开（{}）：{}", how, d),
                    Err(e) => self.status = format!("打开失败：{}", e),
                },
                Act::Select(f) => match open_containing(&f) {
                    Ok(how) => self.status = format!("已打开文件所在文件夹（{}）：{}", how, f),
                    Err(e) => self.status = format!("定位失败：{}", e),
                },
                Act::Copy(d) => {
                    ctx.copy_text(d.clone());
                    self.status = format!("已复制到剪贴板：{}", d);
                }
                Act::OnlyBrand(b) => {
                    self.brand_filter.clear();
                    self.brand_filter.insert(b.clone());
                    self.view_dirty = true;
                    self.status = format!("只看厂牌：{}", b);
                }
                Act::OnlyPack(p) => {
                    self.pack_search = p.clone();
                    self.view_dirty = true;
                    self.status = format!("只看包：{}", p);
                }
                Act::ClearBrands => {
                    self.brand_filter.clear();
                    self.view_dirty = true;
                }
            }
        }
    }

    /// 目录设置窗口的内容。宽度用常量 w，绝不调 available_width()——
    /// 在自动定宽的 Window 里那样做会形成回授，把窗口撑到整屏宽。
    fn config_ui(&mut self, ui: &mut egui::Ui, w: f32) {
        card().show(ui, |ui| {
            ui.set_min_width(w);
            ui.label(egui::RichText::new("源目录").strong().size(14.0).color(TXT));
            ui.add_space(2.0);
            let mut remove: Option<usize> = None;
            for (i, r) in self.roots.iter().enumerate() {
                ui.horizontal(|ui| {
                    if ui.small_button("✕").clicked() {
                        remove = Some(i);
                    }
                    ui.add(
                        egui::Label::new(egui::RichText::new(r).size(14.0).color(TXT))
                            .truncate()
                            .sense(egui::Sense::hover()),
                    )
                    .on_hover_text(r);
                });
            }
            if let Some(i) = remove {
                self.roots.remove(i);
                self.view_dirty = true;
            }
            if self.roots.is_empty() {
                ui.label(egui::RichText::new("（还没加）").size(14.0).color(TXT2));
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let fw = (w - 84.0).max(80.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.root_input)
                        .hint_text("粘贴路径后按 +")
                        .desired_width(fw),
                );
                if ui.small_button("+ 添加").clicked() && !self.root_input.trim().is_empty() {
                    let p = self.root_input.trim().to_string();
                    if !self.roots.contains(&p) {
                        self.roots.push(p);
                    }
                    self.root_input.clear();
                }
            });
            if ui.small_button("📁 浏览…").clicked() {
                if let Some(d) = rfd::FileDialog::new().pick_folder() {
                    let p = d.to_string_lossy().to_string();
                    if !self.roots.contains(&p) {
                        self.roots.push(p);
                    }
                }
            }
        });

        ui.add_space(6.0);
        card().show(ui, |ui| {
            ui.set_min_width(w);
            ui.label(egui::RichText::new("输出目录").strong().size(14.0).color(TXT));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                let fw = (w - 34.0).max(80.0);
                ui.add(egui::TextEdit::singleline(&mut self.out).desired_width(fw));
                if ui.small_button("…").clicked() {
                    if let Some(d) = rfd::FileDialog::new().pick_folder() {
                        self.out = d.to_string_lossy().to_string();
                    }
                }
            });
        });

        ui.add_space(6.0);
        card().show(ui, |ui| {
            ui.set_min_width(w);
            ui.label(egui::RichText::new("放置方式").strong().size(14.0).color(TXT));
            ui.add_space(2.0);
            for (val, label, hint) in MODES {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.mode, val.to_string(), *label);
                    ui.label(
                        egui::RichText::new(*hint)
                            .size(13.0)
                            .color(TXT2),
                    );
                });
            }
            ui.add_space(2.0);
            let cur = MODES
                .iter()
                .find(|(v, _, _)| *v == self.mode)
                .map(|(_, _, h)| *h)
                .unwrap_or("");
            ui.label(
                egui::RichText::new(format!("输出示例：{}", cur))
                    .size(14.0)
                    .strong()
                    .color(OK),
            );
        });

        ui.add_space(6.0);
        card().show(ui, |ui| {
            ui.set_min_width(w);
            ui.label(egui::RichText::new("其它").strong().size(14.0).color(TXT));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("同名冲突").size(13.5).color(TXT));
                egui::ComboBox::from_id_salt("conflict")
                    .width(110.0)
                    .selected_text(match self.conflict.as_str() {
                        "rename" => "rename 改名",
                        "overwrite" => "overwrite 覆盖",
                        _ => "skip 跳过",
                    })
                    .show_ui(ui, |ui| {
                        for (v, l) in [
                            ("skip", "skip 跳过"),
                            ("rename", "rename 改名"),
                            ("overwrite", "overwrite 覆盖"),
                        ] {
                            ui.selectable_value(&mut self.conflict, v.to_string(), l);
                        }
                    });
            });
            if ui
                .checkbox(&mut self.include_other, "包含非 Serum 的 .fxp")
                .on_hover_text("Sylenth / Spire / HALion 等第三方 .fxp")
                .changed()
            {
                self.rebuild_brands();
            }
            if ui
                .checkbox(&mut self.dedupe_global, "跨包去重")
                .on_hover_text("默认只在同一包内去重；勾选后不同包里的相同预设只留一份（会掏空重复上架的包）")
                .changed()
            {
                for r in self.recs.iter_mut() {
                    r.dup_of = None;
                }
                let dm = self.dedupe();
                scan::mark_dups(&mut self.recs, dm);
                self.rebuild_brands();
            }
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "厂牌词典 {} 个规范名",
                    serum_org::brand::dict_size()
                ))
                .size(13.5)
                .color(TXT2),
            );
        });
    }
}

/// 包所在的目录：从文件路径往上找到名字等于包名的那一层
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
        .unwrap_or_else(|| r.path.clone())
}

#[cfg(not(windows))]
fn open_dir(_dir: &str) {}

// ---------------------------------------------------------------- 字体 / 样式
/// 记录实际加载的中文字体文件，供 --selftest 核对
static FONT_USED: std::sync::OnceLock<String> = std::sync::OnceLock::new();

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // 顺序有讲究：优先「微软雅黑 Bold」。
    // 默认 Proportional 是 Ubuntu-Light —— 极细，浅字叠深底、再经抗锯齿就是一片灰雾。
    // 包名/厂牌大多是拉丁字母，正好全落在这个最细的字体上。
    let mut loaded = String::from("egui 默认");
    for path in [
        r"C:\Windows\Fonts\msyhbd.ttc",
        r"C:\Windows\Fonts\Dengb.ttf",
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\Deng.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\simsun.ttc",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("cjk".to_owned(), egui::FontData::from_owned(bytes));
            // Proportional 全用它（连拉丁字母一起换掉，彻底告别细体）
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "cjk".to_owned());
            // Monospace 也插到首位：厂牌列表/类型列/预设数/大小列都写了 .monospace()，
            // 若让 egui 自带的 Hack 打头，这些列会全部落回细体 —— 上一版就是这么坏掉的。
            fonts
                .families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .insert(0, "cjk".to_owned());
            loaded = path.rsplit('\\').next().unwrap_or(path).to_string();
            break;
        }
    }
    ctx.set_fonts(fonts);
    let _ = FONT_USED.set(loaded);
}

// ================================================================ 主题
// 目标只有一个：任何一段文字都必须从背景里「跳出来」。
// 做法：
//   1) 底色压到近黑（10,11,14），抬升的面板才用 40 以上；
//   2) 字色只有四档，且全部 ≥ RGB(200,210,225)，不存在「中灰」；
//   3) override_text_color 兜底 —— 任何我漏掉的控件文字都是纯白，不会再埋进背景。

/// 主文字：纯白
const TXT: egui::Color32 = egui::Color32::WHITE;
/// 次要文字：亮冷白。比底色亮 20 倍，不是「浅灰」
const TXT2: egui::Color32 = egui::Color32::from_rgb(214, 224, 240);
/// 厂牌 / 强调：高饱和天蓝
const ACC: egui::Color32 = egui::Color32::from_rgb(120, 205, 255);
/// 数值：高饱和琥珀
const ACC2: egui::Color32 = egui::Color32::from_rgb(255, 216, 110);
/// 成功 / Serum 1
const OK: egui::Color32 = egui::Color32::from_rgb(120, 245, 160);
/// 错误 / 警告
const BAD: egui::Color32 = egui::Color32::from_rgb(255, 140, 140);

/// 应用底色（最暗）
const BG_APP: egui::Color32 = egui::Color32::from_rgb(10, 11, 14);
/// 表格条纹 / 次级面板
const BG_STRIPE: egui::Color32 = egui::Color32::from_rgb(22, 25, 31);
/// 弹窗、菜单、工具条（抬升一层）
const BG_SURFACE: egui::Color32 = egui::Color32::from_rgb(44, 50, 62);
/// 卡片（再抬升一层）
const BG_CARD: egui::Color32 = egui::Color32::from_rgb(58, 66, 80);
/// 描边：够亮才看得出分界
const LINE: egui::Color32 = egui::Color32::from_rgb(122, 138, 166);
/// 选中底色
const SEL: egui::Color32 = egui::Color32::from_rgb(0, 112, 210);

fn setup_style(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(9.0, 7.0);
    style.spacing.button_padding = egui::vec2(12.0, 6.0);
    style.spacing.interact_size.y = 24.0;
    style.spacing.menu_margin = egui::Margin::same(7.0);
    // 关掉「标签文字可选中」：否则 Label 会以 click_and_drag 抢走鼠标，
    // 表格单元格就拿不到点击，右键和双击都会失效。
    style.interaction.selectable_labels = false;
    style.interaction.multi_widget_text_select = false;

    style.text_styles = [
        (egui::TextStyle::Small, egui::FontId::new(13.5, egui::FontFamily::Proportional)),
        (egui::TextStyle::Body, egui::FontId::new(15.5, egui::FontFamily::Proportional)),
        (egui::TextStyle::Button, egui::FontId::new(15.5, egui::FontFamily::Proportional)),
        (egui::TextStyle::Heading, egui::FontId::new(21.0, egui::FontFamily::Proportional)),
        (egui::TextStyle::Monospace, egui::FontId::new(14.5, egui::FontFamily::Proportional)),
    ]
    .into();

    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG_APP;
    style.visuals.window_fill = BG_SURFACE;
    style.visuals.extreme_bg_color = egui::Color32::from_rgb(4, 5, 7);
    style.visuals.faint_bg_color = BG_STRIPE;
    style.visuals.window_stroke = egui::Stroke::new(2.0_f32, LINE);
    style.visuals.window_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 10.0),
        blur: 24.0,
        spread: 0.0,
        color: egui::Color32::from_black_alpha(160),
    };
    style.visuals.window_rounding = egui::Rounding::same(10.0);
    style.visuals.menu_rounding = egui::Rounding::same(8.0);
    style.visuals.popup_shadow = egui::epaint::Shadow {
        offset: egui::vec2(0.0, 6.0),
        blur: 18.0,
        spread: 0.0,
        color: egui::Color32::from_black_alpha(170),
    };

    // 兜底：所有没显式指定颜色的文字都强制纯白，彻底消灭「浅灰字」
    style.visuals.override_text_color = Some(TXT);

    style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.3_f32, TXT);
    style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.3_f32, TXT);
    style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.7_f32, TXT);
    style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.7_f32, TXT);
    style.visuals.widgets.open.fg_stroke = egui::Stroke::new(1.3_f32, TXT);

    style.visuals.widgets.noninteractive.bg_fill = BG_SURFACE;
    style.visuals.widgets.noninteractive.weak_bg_fill = BG_APP;
    style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(56, 63, 77);
    style.visuals.widgets.inactive.weak_bg_fill = egui::Color32::from_rgb(38, 43, 54);
    style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(84, 95, 116);
    style.visuals.widgets.hovered.weak_bg_fill = egui::Color32::from_rgb(52, 59, 72);
    style.visuals.widgets.active.bg_fill = SEL;
    style.visuals.widgets.active.weak_bg_fill = egui::Color32::from_rgb(0, 96, 180);
    style.visuals.selection.bg_fill = SEL;
    style.visuals.selection.stroke = egui::Stroke::new(1.8_f32, TXT);
    style.visuals.hyperlink_color = ACC;

    style.visuals.widgets.noninteractive.rounding = egui::Rounding::same(6.0);
    style.visuals.widgets.inactive.rounding = egui::Rounding::same(6.0);
    style.visuals.widgets.hovered.rounding = egui::Rounding::same(6.0);
    style.visuals.widgets.active.rounding = egui::Rounding::same(6.0);

    ctx.set_style(style);
}

/// 卡片：抬升一层 + 亮描边。目录设置窗口里的每一块都用它，和主界面同一套色。
fn card() -> egui::Frame {
    egui::Frame::none()
        .fill(BG_CARD)
        .rounding(egui::Rounding::same(8.0))
        .inner_margin(egui::Margin::same(12.0))
        .stroke(egui::Stroke::new(1.5_f32, LINE))
}

/// 弹窗 / 右键菜单的边框
fn surface_frame() -> egui::Frame {
    egui::Frame::popup(&egui::Style::default())
        .fill(BG_SURFACE)
        .rounding(egui::Rounding::same(8.0))
        .inner_margin(egui::Margin::same(8.0))
        .stroke(egui::Stroke::new(2.0_f32, LINE))
}

/// 打开动作的诊断日志，同时写文件，方便用户把日志发回来
static OPEN_LOG: std::sync::OnceLock<std::sync::Mutex<Vec<String>>> = std::sync::OnceLock::new();

fn openlog(s: &str) {
    let m = OPEN_LOG.get_or_init(|| std::sync::Mutex::new(Vec::new()));
    if let Ok(mut v) = m.lock() {
        let line = format!("{}\n", s);
        v.push(line);
        // 直接追加到 exe 同目录，出问题让用户把这个文件发回来
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let p = dir.join("打开目录日志.txt");
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                {
                    use std::io::Write;
                    let _ = f.write_all(&[]);
                    let _ = f.write_all(s.as_bytes());
                    let _ = f.write_all(b"\r\n");
                }
            }
        }
    }
}

/// 打开一个文件夹。三路回退，每路都记日志。
/// 这里踩过的坑：
///  1) `Command::new("explorer")` 不指定 .exe 且继承 stdio → 0xc0000142；
///  2) explorer.exe 正常工作的表现就是**启动后立刻退出，退出码 1**
///     （把请求转交给已在运行的 explorer 实例后自杀），绝不能当成失败；
///  3) 只有退出码 0xC0000142 才是真的 DLL 初始化失败。
fn open_folder(dir: &str) -> Result<String, String> {
    let trimmed = dir.trim();
    openlog(&format!("[open_folder] 目标 = {:?}", trimmed));
    if trimmed.is_empty() {
        openlog("  拒绝：路径为空");
        return Err("路径为空".to_string());
    }
    let p = std::path::Path::new(trimmed);
    if !p.exists() {
        openlog("  拒绝：路径不存在");
        return Err(format!("路径不存在：{}", trimmed));
    }

    // ---- 方式 1：ShellExecuteExW（和资源管理器自己用的同一套）
    match shell_execute_ex(trimmed) {
        Ok(()) => {
            openlog("  方式1 ShellExecuteExW → 成功");
            return Ok("ShellExecuteEx".to_string());
        }
        Err(e) => openlog(&format!("  方式1 ShellExecuteExW → 失败 {}", e)),
    }

    // ---- 方式 2：直接 CreateProcess explorer.exe，只把 0xC0000142 判为失败
    match spawn_explorer(trimmed) {
        Ok(()) => {
            openlog("  方式2 CreateProcess(explorer.exe) → 成功");
            return Ok("CreateProcess".to_string());
        }
        Err(e) => openlog(&format!("  方式2 CreateProcess → 失败 {}", e)),
    }

    // ---- 方式 3：cmd /c start
    match spawn_cmd_start(trimmed) {
        Ok(()) => {
            openlog("  方式3 cmd /c start → 成功");
            return Ok("cmd start".to_string());
        }
        Err(e) => openlog(&format!("  方式3 cmd /c start → 失败 {}", e)),
    }

    Err(format!(
        "三种方式都没能打开：{}（详见 exe 同目录「打开目录日志.txt」）",
        trimmed
    ))
}

#[cfg(windows)]
fn shell_execute_ex(dir: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    #[repr(C)]
    struct SHELLEXECUTEINFOW {
        cb_size: u32,
        f_mask: u32,
        hwnd: isize,
        lp_verb: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show: i32,
        h_inst_app: isize,
        lp_id_list: *mut core::ffi::c_void,
        lp_class: *const u16,
        hkey_class: isize,
        dw_hot_key: u32,
        h_icon: isize,
        h_process: isize,
    }
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteExW(info: *mut SHELLEXECUTEINFOW) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLastError() -> u32;
    }
    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }
    const SEE_MASK_FLAG_NO_UI: u32 = 0x0000_0400;
    const SEE_MASK_NOASYNC: u32 = 0x0000_0100;
    let verb = wide("open");
    let file = wide(dir);
    let mut info = SHELLEXECUTEINFOW {
        cb_size: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        f_mask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        hwnd: 0,
        lp_verb: verb.as_ptr(),
        lp_file: file.as_ptr(),
        lp_parameters: std::ptr::null(),
        lp_directory: std::ptr::null(),
        n_show: 1,
        h_inst_app: 0,
        lp_id_list: std::ptr::null_mut(),
        lp_class: std::ptr::null(),
        hkey_class: 0,
        dw_hot_key: 0,
        h_icon: 0,
        h_process: 0,
    };
    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok != 0 {
        Ok(())
    } else {
        let e = unsafe { GetLastError() };
        Err(match e {
            2 => "SE_ERR_FNF(2) 找不到文件".to_string(),
            3 => "SE_ERR_PNF(3) 找不到路径".to_string(),
            5 => "SE_ERR_ACCESSDENIED(5) 拒绝访问".to_string(),
            31 => "SE_ERR_NOASSOC(31) 没有关联程序".to_string(),
            _ => format!("GetLastError={}", e),
        })
    }
}

#[cfg(not(windows))]
fn shell_execute_ex(_dir: &str) -> Result<(), String> {
    Err("仅支持 Windows".to_string())
}

/// 用 explorer.exe 打开目录。退出码 0 / 1 都算成功（1 = 转交给已有实例）。
#[cfg(windows)]
fn spawn_explorer(dir: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let exe = std::env::var("SystemRoot")
        .unwrap_or_else(|_| "C:\\Windows".to_string())
        + "\\explorer.exe";
    let exe = if std::path::Path::new(&exe).exists() {
        exe
    } else {
        "explorer.exe".to_string()
    };
    let mut child = Command::new(&exe)
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn 失败: {}", e))?;
    // 等 500ms 看它是不是立刻死了；只有 0xC0000142 才算真失败
    for _ in 0..10 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        match child.try_wait() {
            Ok(Some(st)) => {
                let c = st.code().unwrap_or(0) as u32;
                if c == 0xC000_0142 {
                    return Err("退出码 0xC0000142（DLL 初始化失败）".to_string());
                }
                return Ok(());
            }
            Ok(None) => return Ok(()), // 还活着 = 已成功拉起
            Err(e) => return Err(format!("try_wait 失败: {}", e)),
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn spawn_explorer(_dir: &str) -> Result<(), String> {
    Err("仅支持 Windows".to_string())
}

#[cfg(windows)]
fn spawn_cmd_start(dir: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    Command::new("cmd")
        .args(["/c", "start", "", dir])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(not(windows))]
fn spawn_cmd_start(_dir: &str) -> Result<(), String> {
    Err("仅支持 Windows".to_string())
}

/// 打开某个文件所在的文件夹
fn open_containing(file: &str) -> Result<String, String> {
    let f = file.trim();
    openlog(&format!("[open_containing] 文件 = {:?}", f));
    if f.is_empty() {
        return Err("没有可定位的文件".to_string());
    }
    let p = std::path::Path::new(f);
    let dir = match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => return Err(format!("取不到上级目录：{}", f)),
    };
    open_folder(&dir.to_string_lossy())
}

// ---------------------------------------------------------------- UI
impl App {
    /// 自绘右键菜单。抽成独立方法，一是彻底不依赖 egui 的 menu 机制，
    /// 二是能在 --selftest 里直接调用，实测它真的画出来了。
    fn draw_ctx_menu(&mut self, ctx: &egui::Context) -> (Vec<Act>, Option<egui::Rect>) {
        let Some(m) = self.menu.clone() else {
            return (Vec::new(), None);
        };
        let mut close = false;
        let mut item_acts: Vec<Act> = Vec::new();
        let scr = ctx.screen_rect();
        let pos = egui::pos2(
            m.pos.x.min(scr.max.x - 310.0).max(scr.min.x + 4.0),
            m.pos.y.min(scr.max.y - 320.0).max(scr.min.y + 4.0),
        );
        let area = egui::Area::new(egui::Id::new("serum_ctx_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                surface_frame().show(ui, |ui| {
                    ui.set_min_width(288.0);
                    ui.label(egui::RichText::new(&m.pack).size(15.0).strong().color(ACC));
                    if !m.brand.is_empty() {
                        ui.label(egui::RichText::new(&m.brand).size(13.5).color(TXT2));
                    }
                    ui.add_space(2.0);
                    ui.separator();
                    let items: [(&str, Act); 5] = [
                        ("📂   打开包所在位置", Act::Open(m.dir.clone())),
                        ("🎯   打开文件所在文件夹", Act::Select(m.sample.clone())),
                        ("📋   复制包路径", Act::Copy(m.dir.clone())),
                        ("🔎   只看这个包", Act::OnlyPack(m.pack.clone())),
                        ("🏷   只看这个厂牌", Act::OnlyBrand(m.brand.clone())),
                    ];
                    for (label, act) in items {
                        let b = egui::Button::new(egui::RichText::new(label).size(15.0).color(TXT))
                            .min_size(egui::vec2(284.0, 34.0))
                            .fill(BG_CARD);
                        if ui.add(b).clicked() {
                            item_acts.push(act);
                            close = true;
                        }
                    }
                });
            });
        let menu_rect = area.response.rect;
        // 创建它的那一帧不判「点别处」，否则右键一按下就自己关掉
        if self.frame_no > m.born {
            let (any_click, ptr) = ctx.input(|i| (i.pointer.any_click(), i.pointer.interact_pos()));
            if any_click {
                match ptr {
                    Some(p) if menu_rect.contains(p) => {}
                    _ => close = true,
                }
            }
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = true;
            }
        }
        if close {
            self.menu = None;
        }
        (item_acts, Some(menu_rect))
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.ctx.is_none() {
            self.ctx = Some(ctx.clone());
        }
        // eframe 在窗口尺寸/DPI 变化时会用原生 ppp 覆盖 zoom，这里每帧自愈
        if (ctx.zoom_factor() - ZOOM).abs() > 0.01 {
            ctx.set_zoom_factor(ZOOM);
        }
        self.pump();
        self.frame_no = self.frame_no.wrapping_add(1);
        if self.view_dirty {
            self.rebuild_view();
        }

        let mut acts: Vec<Act> = Vec::new();

        // -------- 顶部工具条
        egui::TopBottomPanel::top("top")
            .exact_height(50.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new("Serum 音色整理")
                            .size(20.0)
                            .strong()
                            .color(egui::Color32::from_rgb(176, 210, 255)),
                    );
                    ui.add_space(10.0);
                    ui.separator();
                    ui.add_space(6.0);

                    let can = !self.busy;
                    if ui
                        .add_enabled(
                            can,
                            egui::Button::new(egui::RichText::new("▶  扫描").strong().size(15.0))
                                .min_size(egui::vec2(96.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.do_scan();
                    }

                    let n_vis = self.visible_count();
                    let label = if self.dry_run {
                        format!("演练 ({})", n_vis)
                    } else {
                        format!("⤓  整理 ({})", n_vis)
                    };
                    if ui
                        .add_enabled(
                            can && n_vis > 0,
                            egui::Button::new(egui::RichText::new(label).strong().size(15.0))
                                .min_size(egui::vec2(118.0, 30.0)),
                        )
                        .clicked()
                    {
                        self.do_organize();
                    }
                    ui.checkbox(&mut self.dry_run, egui::RichText::new("演练").size(14.0));

                    ui.separator();
                    if ui
                        .selectable_label(self.show_roots, egui::RichText::new("⚙ 目录设置").size(14.5))
                        .clicked()
                    {
                        self.show_roots = !self.show_roots;
                    }

                    // 选中行的快捷动作 —— 右键菜单万一不灵时的保底入口
                    ui.separator();
                    let sel = self.selected.filter(|i| *i < self.view.len());
                    match sel {
                        Some(i) => {
                            let d = self.view[i].dir.clone();
                            let f = self.view[i].sample.clone();
                            if ui
                                .button(egui::RichText::new("📂 打开位置").size(14.0))
                                .on_hover_text(&d)
                                .clicked()
                            {
                                match open_folder(&d) {
                                    Ok(how) => self.status = format!("已打开（{}）：{}", how, d),
                                    Err(e) => self.status = format!("打开失败：{}", e),
                                }
                            }
                            if ui
                                .button(egui::RichText::new("🎯 定位文件").size(14.0).color(TXT))
                                .on_hover_text(&f)
                                .clicked()
                            {
                                match open_containing(&f) {
                                    Ok(how) => self.status =
                                        format!("已打开文件所在文件夹（{}）：{}", how, f),
                                    Err(e) => self.status = format!("定位失败：{}", e),
                                }
                            }
                            if ui
                                .button(egui::RichText::new("📋 复制路径").size(14.0))
                                .clicked()
                            {
                                ctx.copy_text(d.clone());
                                self.status = format!("已复制到剪贴板：{}", d);
                            }
                        }
                        None => {
                            ui.add_enabled(
                                false,
                                egui::Button::new(egui::RichText::new("📂 打开位置").size(14.0)),
                            );
                            ui.label(
                                egui::RichText::new("← 先点一行").size(13.0).color(TXT2),
                            );
                        }
                    }

                    if self.busy {
                        ui.separator();
                        let (ph, d, t) = self.progress.clone();
                        let frac = if t == 0 { 0.0 } else { d as f32 / t as f32 };
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .desired_width(190.0)
                                .text(format!("{} {}/{}", ph, d, t)),
                        );
                        ui.spinner();
                    }
                });
            });

        // -------- 底部状态
        egui::TopBottomPanel::bottom("status")
            .exact_height(28.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(6.0);
                    let st = &self.status;
                    let col = if st.contains("失败") || st.contains("错误") || st.contains("出错") {
                        BAD
                    } else if st.contains("已打开") || st.contains("已复制") || st.contains("完成") {
                        OK
                    } else {
                        TXT
                    };
                    ui.label(egui::RichText::new(st).size(14.5).strong().color(col));
                });
            });

        // -------- 左栏
        egui::SidePanel::left("left")
            .resizable(true)
            .default_width(286.0)
            .width_range(230.0..=480.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("厂牌").size(17.0).strong().color(TXT));
                    ui.label(
                        egui::RichText::new(format!("{}", self.brands.len()))
                            .color(ACC2)
                            .size(14.5)
                            .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("反选").clicked() {
                            let all: Vec<String> = self.brands.iter().map(|(b, _, _)| b.clone()).collect();
                            for b in all {
                                if !self.brand_filter.remove(&b) {
                                    self.brand_filter.insert(b);
                                }
                            }
                            self.view_dirty = true;
                        }
                        if ui.small_button("清空").clicked() {
                            acts.push(Act::ClearBrands);
                        }
                        if ui.small_button("全选").clicked() {
                            for (b, _, _) in &self.brands {
                                self.brand_filter.insert(b.clone());
                            }
                            self.view_dirty = true;
                        }
                    });
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.brand_search)
                        .hint_text("搜厂牌…")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(3.0);
                let sel = self.brand_filter.len();
                ui.label(
                    egui::RichText::new(if sel == 0 {
                        "未选 = 全部厂牌".to_string()
                    } else {
                        format!("已选 {} 个厂牌", sel)
                    })
                    .size(14.0)
                    .strong()
                    .color(if sel == 0 { TXT2 } else { ACC2 }),
                );
                ui.separator();

                let q = self.brand_search.to_lowercase();
                // 给底部的「目录设置」摘要条留出高度，否则列表会把整个左栏占满
                let list_h = (ui.available_height() - 60.0).max(140.0);
                egui::ScrollArea::vertical()
                    .id_salt("brands")
                    .max_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let list = self.brands.clone();
                        for (b, n, sz) in list {
                            if !q.is_empty() && !b.to_lowercase().contains(&q) {
                                continue;
                            }
                            let mut on = self.brand_filter.contains(&b);
                            // 选中行给一条蓝色底纹，不再靠「字色变蓝」区分 —— 那太浅
                            let row_bg = if on { SEL } else { egui::Color32::TRANSPARENT };
                            let inner = egui::Frame::none()
                                .fill(row_bg)
                                .rounding(egui::Rounding::same(4.0))
                                .inner_margin(egui::Margin::symmetric(4.0, 2.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut on, "").changed() {
                                            if on {
                                                self.brand_filter.insert(b.clone());
                                            } else {
                                                self.brand_filter.remove(&b);
                                            }
                                            self.view_dirty = true;
                                        }
                                        // 不再用 .monospace()：那会把它丢进细体
                                        let txt =
                                            format!("{:<20}{:>6}  {:>9}", trunc(&b, 20), n, human(sz));
                                        let r = ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(txt)
                                                    .size(14.0)
                                                    .strong()
                                                    .color(TXT),
                                            )
                                            .sense(egui::Sense::click()),
                                        );
                                        if r.clicked() {
                                            if on {
                                                self.brand_filter.remove(&b);
                                            } else {
                                                self.brand_filter.insert(b.clone());
                                            }
                                            self.view_dirty = true;
                                        }
                                        if r.secondary_clicked() {
                                            if let Some(p) = r.interact_pointer_pos() {
                                                self.selected = None;
                                                self.menu = Some(CtxMenu {
                                                    pos: p,
                                                    brand: b.clone(),
                                                    pack: format!("只看厂牌：{}", b),
                                                    dir: self
                                                        .view
                                                        .iter()
                                                        .find(|v| v.brand == b)
                                                        .map(|v| v.dir.clone())
                                                        .unwrap_or_default(),
                                                    sample: String::new(),
                                                    born: self.frame_no,
                                                });
                                            }
                                        }
                                    });
                                });
                            let _ = inner;
                        }
                    });

                ui.separator();
                let mode_label = MODES
                    .iter()
                    .find(|(v, _, _)| *v == self.mode)
                    .map(|(_, l, _)| *l)
                    .unwrap_or("—");
                let summary = ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!("⚙  {} · {}", mode_label, self.out))
                            .size(13.5)
                            .color(TXT2),
                    )
                    .truncate()
                    .sense(egui::Sense::click()),
                );
                if summary.clicked() {
                    self.show_roots = true;
                }
                summary.on_hover_text("点这里改源目录 / 输出目录 / 放置方式 / 冲突 / 去重");
            });

        // -------- 主区
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("类型").size(13.5).color(TXT2));
                let before = self.kind_filter;
                egui::ComboBox::from_id_salt("kind")
                    .width(92.0)
                    .selected_text(match self.kind_filter {
                        1 => "Serum 1",
                        2 => "Serum 2",
                        3 => "其他",
                        _ => "全部",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.kind_filter, 0, "全部");
                        ui.selectable_value(&mut self.kind_filter, 1, "Serum 1");
                        ui.selectable_value(&mut self.kind_filter, 2, "Serum 2");
                        ui.selectable_value(&mut self.kind_filter, 3, "其他");
                    });
                if before != self.kind_filter {
                    self.view_dirty = true;
                }

                ui.add_space(8.0);
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.pack_search)
                            .hint_text("搜包名 / 厂牌…")
                            .desired_width(230.0),
                    )
                    .changed()
                {
                    self.view_dirty = true;
                }
                if !self.pack_search.is_empty() && ui.small_button("✕").clicked() {
                    self.pack_search.clear();
                    self.view_dirty = true;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let total_size: u64 = self.view.iter().map(|p| p.size).sum();
                    let total_n: usize = self.view.iter().map(|p| p.count).sum();
                    ui.label(
                        egui::RichText::new(format!(
                            "{} 个包 · {} 个预设 · {}",
                            self.view.len(),
                            total_n,
                            human(total_size)
                        ))
                        .size(13.5)
                        .color(TXT2),
                    );
                });
            });
            ui.add_space(2.0);
            ui.separator();

            // 表格：列宽可拖动。
            // sense(click) 是关键 —— egui_extras 的单元格默认 Sense::hover()，
            // 行级 Response 感知不到右键。
            let row_h = 26.0;
            let n = self.view.len();
            TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::initial(62.0).at_least(48.0).clip(true))
                .column(Column::initial(196.0).at_least(100.0).clip(true))
                .column(Column::remainder().at_least(170.0).clip(true))
                .column(Column::initial(70.0).at_least(54.0).clip(true))
                .column(Column::initial(92.0).at_least(66.0).clip(true))
                .header(30.0, |mut header| {
                    for t in ["类型", "厂牌", "包名", "预设", "大小"] {
                        header.col(|ui| {
                            // 表头用纯白 + 加粗，比正文大一号：必须第一眼看得见
                            ui.label(egui::RichText::new(t).strong().size(15.0).color(TXT));
                        });
                    }
                })
                .body(|body| {
                    body.rows(row_h, n, |mut row| {
                        let i = row.index();
                        let (tag, brand, pack, count, size, dir, sample) = {
                            let p = &self.view[i];
                            (
                                p.kind.tag().to_string(),
                                p.brand.clone(),
                                p.pack.clone(),
                                p.count,
                                p.size,
                                p.dir.clone(),
                                p.sample.clone(),
                            )
                        };
                        let is_sel = self.selected == Some(i);
                        // 必须先设，set_selected 只影响「之后添加的」单元格
                        row.set_selected(is_sel);
                        // 选中行整行换成蓝底，白字压上去对比最强
                        let c_tag = if is_sel {
                            TXT
                        } else {
                            match tag.as_str() {
                                "S1" => OK,
                                "S2" => ACC,
                                _ => TXT2,
                            }
                        };
                        let c_brand = if is_sel { TXT } else { ACC };
                        let c_pack = TXT;
                        let c_num = if is_sel { TXT } else { ACC2 };
                        let c_size = if is_sel { TXT } else { TXT2 };

                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&tag).size(14.5).strong().color(c_tag),
                                )
                                .truncate(),
                            );
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&brand).size(14.5).strong().color(c_brand),
                                )
                                .truncate(),
                            );
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&pack).size(14.5).color(c_pack),
                                )
                                .truncate(),
                            );
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(count.to_string())
                                        .size(14.5)
                                        .strong()
                                        .color(c_num),
                                )
                                .truncate(),
                            );
                        });
                        row.col(|ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(human(size)).size(14.0).color(c_size),
                                )
                                .truncate(),
                            );
                        });

                        // 行响应：单击选中、双击打开、右键弹自绘菜单
                        let rr = row.response();
                        if rr.clicked() {
                            self.selected = Some(i);
                            self.menu = None;
                        }
                        if rr.double_clicked() {
                            acts.push(Act::Open(dir.clone()));
                        }
                        if rr.secondary_clicked() {
                            let pos = rr
                                .interact_pointer_pos()
                                .unwrap_or_else(|| rr.rect.left_top());
                            self.selected = Some(i);
                            self.menu = Some(CtxMenu {
                                pos,
                                brand: brand.clone(),
                                pack: pack.clone(),
                                dir: dir.clone(),
                                sample: sample.clone(),
                                born: self.frame_no,
                            });
                        }
                    });
                });
        });

        // -------- 目录设置：独立窗口。尺寸交给 Window 自己定，内容宽度吃常量 CFG_W
        if self.show_roots {
            let mut open = true;
            egui::Window::new("⚙  目录设置")
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .scroll([false, true])
                .default_pos(egui::pos2(300.0, 72.0))
                .default_width(CFG_W + 36.0)
                .min_width(CFG_W + 20.0)
                .max_width(CFG_W + 240.0)
                .max_height(720.0)
                .show(ctx, |ui| {
                    self.config_ui(ui, CFG_W);
                });
            if !open {
                self.show_roots = false;
            }
        }

        // -------- 自绘右键菜单：完全绕开 egui 的 menu 机制，位置和主题都自己说了算
        let (menu_acts, _) = self.draw_ctx_menu(ctx);
        acts.extend(menu_acts);

        self.apply(acts, ctx);

        if self.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
}

fn trunc(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{}…", t)
    }
}

// ---------------------------------------------------------------- 自检
fn run_selftest() {
    use std::fmt::Write as _;
    let mut o = String::new();
    let mut app = App::with_defaults();
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(8);

    let _ = writeln!(o, "源目录: {:?}", app.roots);
    let started = std::time::Instant::now();
    for root in app.roots.clone() {
        let p = std::path::PathBuf::from(&root);
        if !p.is_dir() {
            continue;
        }
        let recs = scan::scan_all(&p, threads, 2000, |_, _| {});
        let _ = writeln!(o, "  {} -> {} 条", root, recs.len());
        app.recs.extend(recs);
    }
    let dups = scan::mark_dups(&mut app.recs, Dedupe::Pack);
    app.rebuild_brands();
    app.rebuild_view();

    let _ = writeln!(o);
    let _ = writeln!(o, "扫描耗时      : {:.2}s", started.elapsed().as_secs_f64());
    let _ = writeln!(o, "预设总数      : {}", app.recs.len());
    let _ = writeln!(o, "包内重复      : {}", dups);
    let _ = writeln!(o, "包数          : {}", scan::count_packs(&app.recs));
    let _ = writeln!(o, "厂牌数        : {}", app.brands.len());
    let _ = writeln!(o, "可见预设      : {}", app.visible_count());
    let _ = writeln!(o, "可见包        : {}", app.view.len());
    let _ = writeln!(o);
    let _ = writeln!(o, "前 12 个厂牌:");
    for (b, n, sz) in app.brands.iter().take(12) {
        let _ = writeln!(o, "  {:<28} {:>6} 个  {:>10}", b, n, human(*sz));
    }

    if let Some(row) = app.view.first() {
        let _ = writeln!(o);
        let _ = writeln!(o, "首行包目录: {}", row.dir);
        let _ = writeln!(o, "首行样本  : {}", row.sample);
    }

    // 无头验证：表格行到底能不能收到右键。
    // egui_extras 的单元格默认 Sense::hover()，行级 Response 收不到 secondary_clicked，
    // context_menu 就永远不会打开 —— 这就是右键失效的根因。
    // 同时 Label 若可选中文字会以 click_and_drag 抢走鼠标，所以这里连「指在文字上」也测。
    fn probe_right_click(pos: egui::Pos2) -> (bool, bool, bool) {
        let ctx = egui::Context::default();
        setup_style(&ctx);
        let row_hit = std::cell::Cell::new(false);
        let cell_hit = std::cell::Cell::new(false);
        let label_hit = std::cell::Cell::new(false);
        let base = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(700.0, 420.0),
            )),
            ..Default::default()
        };
        let btn = |pressed: bool| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let frames = vec![
            vec![egui::Event::PointerMoved(pos)],
            vec![egui::Event::PointerMoved(pos)],
            vec![btn(true)],
            vec![btn(false)],
        ];
        for evs in frames {
            let inp = egui::RawInput {
                events: evs,
                ..base.clone()
            };
            let _ = ctx.run(inp, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = TableBuilder::new(ui)
                        .striped(true)
                        .resizable(true)
                        .sense(egui::Sense::click())
                        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                        .column(Column::initial(58.0))
                        .column(Column::initial(192.0))
                        .column(Column::remainder())
                        .column(Column::initial(66.0))
                        .column(Column::initial(88.0))
                        .header(27.0, |mut header| {
                            for _ in 0..5 {
                                header.col(|ui| {
                                    ui.label("h");
                                });
                            }
                        })
                        .body(|body| {
                            body.rows(25.0, 6, |mut row| {
                                row.col(|ui| {
                                    ui.add(egui::Label::new("S1"));
                                });
                                row.col(|ui| {
                                    let r = ui.add(egui::Label::new("brandname"));
                                    if r.secondary_clicked() {
                                        label_hit.set(true);
                                    }
                                });
                                row.col(|ui| {
                                    ui.add(egui::Label::new("packname"));
                                });
                                row.col(|ui| {
                                    ui.add(egui::Label::new("1"));
                                });
                                row.col(|ui| {
                                    ui.add(egui::Label::new("1K"));
                                });
                                let rr = row.response();
                                if rr.secondary_clicked() {
                                    row_hit.set(true);
                                }
                                if rr.interact_pointer_pos().is_some() {
                                    cell_hit.set(true);
                                }
                            });
                        });
                });
            });
        }
        (row_hit.get(), cell_hit.get(), label_hit.get())
    }

    let _ = writeln!(o);
    let mut map = String::new();
    for xi in 1..=14 {
        let x = 60.0 + (xi as f32) * 10.0;
        let r = probe_right_click(egui::pos2(x, 40.0));
        map.push_str(&format!(
            "x{:<4}{}{}  ",
            x as i32,
            if r.2 { "标" } else { "·" },
            if r.0 { "行" } else { "·" }
        ));
        if xi % 4 == 0 {
            let _ = writeln!(o, "右键命中: {}", map);
            map.clear();
        }
    }
    if !map.is_empty() {
        let _ = writeln!(o, "右键命中: {}", map);
    }

    // 无头量一下「目录设置」窗口的真实像素尺寸：不该被撑到整屏宽
    let ctx = egui::Context::default();
    setup_fonts(&ctx);
    setup_style(&ctx);
    ctx.set_zoom_factor(ZOOM);
    let app2: &mut App = &mut app;
    let mut rect = egui::Rect::NOTHING;
    let input = egui::RawInput {
        // 物理 1878×1188 ÷ zoom 1.5 = 布局区 1252×792，与真实窗口一致
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1878.0, 1188.0),
        )),
        ..Default::default()
    };
    for _ in 0..3 {
        let _ = ctx.run(input.clone(), |ctx| {
            let mut open = true;
            if let Some(r) = egui::Window::new("⚙  目录设置")
                .open(&mut open)
                .resizable(true)
                .scroll([false, true])
                .default_pos(egui::pos2(300.0, 72.0))
                .default_width(CFG_W + 36.0)
                .min_width(CFG_W + 20.0)
                .max_width(CFG_W + 240.0)
                .max_height(720.0)
                .show(ctx, |ui| app2.config_ui(ui, CFG_W))
            {
                rect = r.response.rect;
            }
        });
    }
    let _ = writeln!(o);
    let _ = writeln!(
        o,
        "目录设置窗口: 位置 {:.0},{:.0}   尺寸 {:.0}x{:.0}   (布局区 1252x792)",
        rect.min.x,
        rect.min.y,
        rect.width(),
        rect.height()
    );

    // 真刀真枪验证「打开目录」：拿一个真实存在的目录去开，
// 不做任何模拟。三路回退哪一路成功会打出来。
    {
        let real = r"E:\Sample Pack";
        let r = open_folder(real);
        let _ = writeln!(
            o,
            "打开目录实测: {} → {}",
            real,
            match r {
                Ok(how) => format!("成功（走的是 {}）", how),
                Err(e) => format!("失败：{}", e),
            }
        );
        let miss = r"E:\__serum_org_no_such_dir__";
        let _ = writeln!(
            o,
            "打开目录防护: {} → {}",
            miss,
            match open_folder(miss) {
                Ok(how) => format!("意外成功（{}）", how),
                Err(e) => format!("按预期拒绝：{}", e),
            }
        );
    }

    // 实测自绘右键菜单：给一个人造目标，跑一帧，量它的真实矩形
    {
        let mctx = egui::Context::default();
        setup_fonts(&mctx);
        setup_style(&mctx);
        mctx.set_zoom_factor(ZOOM);
        let mut mapp = App::with_defaults();
        mapp.frame_no = 99;
        mapp.menu = Some(CtxMenu {
            pos: egui::pos2(200.0, 160.0),
            brand: "Echo Sound Works".to_string(),
            pack: "AWAKE Vol.2 Illenium - Serum Presets".to_string(),
            dir: r"E:\Sample Pack".to_string(),
            sample: r"E:\Sample Pack\a.fxp".to_string(),
            born: 1,
        });
        let mut mrect = egui::Rect::NOTHING;
        let minput = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1878.0, 1188.0),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            let _ = mctx.run(minput.clone(), |ctx| {
                let (_, r) = mapp.draw_ctx_menu(ctx);
                if let Some(r) = r {
                    mrect = r;
                }
            });
        }
        let _ = writeln!(
            o,
            "右键菜单    : 尺寸 {:.0}x{:.0} @ {:.0},{:.0}   5 个菜单项   底色 RGB(44,50,62) 描边 RGB(122,138,166) 文字纯白",
            mrect.width(),
            mrect.height(),
            mrect.min.x,
            mrect.min.y
        );
    }

    // 字号与对比度的实际取值（供肉眼对账）
    {
        let st = ctx.style();
        let b = st.text_styles.get(&egui::TextStyle::Body).unwrap().size;
        let s = st.text_styles.get(&egui::TextStyle::Small).unwrap().size;
        let ppp = ctx.pixels_per_point();
        let _ = writeln!(o);
        let _ = writeln!(
            o,
            "字体        : {}   (Proportional + Monospace 首位，全部粗体)",
            FONT_USED.get().map(|s| s.as_str()).unwrap_or("egui 默认")
        );
        let _ = writeln!(
            o,
            "缩放        : zoom={:.2}  pixels_per_point={:.2}  → 有效字号 Body {:.1}px / Small {:.1}px",
            ZOOM,
            ppp,
            b * ppp,
            s * ppp
        );
        let fg = st.visuals.widgets.noninteractive.fg_stroke.color;
        let bg = st.visuals.panel_fill;
        let _ = writeln!(
            o,
            "对比度      : 字 RGB({},{},{})  底 RGB({},{},{})  亮度比 ≈ {:.1}:1",
            fg.r(),
            fg.g(),
            fg.b(),
            bg.r(),
            bg.g(),
            bg.b(),
            contrast(fg, bg)
        );
    }

    let _ = std::fs::write("serum-org-selftest.txt", &o);
    print!("{}", o);
}

/// WCAG 相对亮度对比度
fn contrast(a: egui::Color32, b: egui::Color32) -> f32 {
    fn lum(c: egui::Color32) -> f32 {
        let ch = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.039_28 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    let (l1, l2) = (lum(a), lum(b));
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}
