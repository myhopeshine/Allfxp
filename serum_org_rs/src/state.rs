//! UI 无关的应用状态层（从 egui 版 gui.rs 语义移植，供 GPUI bin 复用）
//!
//! 职责：配置、过滤、视图聚合、后台扫描/整理编排、消息泵。
//! 不依赖任何 UI 框架；GPUI bin 通过 `AppModel` + `Msg`/`Act` 接线。
//!
//! 相对 egui 版修正的 3 处缺陷：
//! 1. dry-run 不再预建输出目录（原 gui.rs 无条件 create_dir_all）；
//! 2. 整理严格使用 `visible_recs()` 精确过滤（排除 dup_of 与不匹配项）；
//! 3. 多根目录扫描进度累计（不再每个根目录把进度条拉回 0）。

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use crate::cache::ScanCache;
use crate::organize::{self, OrgOpts, Stats};
use crate::scan::{self, Dedupe};
use crate::theme::ThemePreference;
use crate::types::{Kind, Rec};

// ---------------------------------------------------------------- 消息
pub enum Msg {
    Progress { phase: String, done: usize, total: usize },
    Records(Vec<Rec>),
    ScanDone { secs: f64, cache_hits: usize },
    OrgDone(Stats),
    Error(String),
}

// ---------------------------------------------------------------- 行内动作
#[derive(Clone, Debug)]
pub enum Act {
    /// 在资源管理器打开目录（平台动作，由 UI 层执行）
    Open(String),
    /// 在资源管理器里选中某个文件（平台动作）
    Select(String),
    /// 复制路径到剪贴板（平台动作）
    Copy(String),
    /// 以下为状态层直接处理
    OnlyBrand(String),
    OnlyPack(String),
    ClearBrands,
}

// ---------------------------------------------------------------- 视图行与排序
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortCol {
    Kind,
    Brand,
    Pack,
    Count,
    Size,
}

/// 预聚合的全局与可见统计（避免每帧渲染重复遍历 15,000+ 条记录）
#[derive(Clone, Copy, Default, Debug)]
pub struct SummaryStats {
    pub total_presets: usize,
    pub total_packs: usize,
    pub total_brands: usize,
    pub total_dups: usize,
    pub total_size: u64,
    pub s1_count: usize,
    pub s2_count: usize,
    pub syl_count: usize,
    pub other_count: usize,
    pub vis_presets: usize,
    pub vis_packs: usize,
    pub vis_size: u64,
}

#[derive(Clone, Debug)]
pub struct PackRow {
    pub kind: Kind,
    pub brand: String,
    pub pack: String,
    pub count: usize,
    pub size: u64,
    pub dir: String,
    pub sample: String,
}

pub const MODES: &[(&str, &str, &str)] = &[
    ("kind-pack", "类型 / 包名", "Serum 1\\<包名>"),
    ("brand-pack", "厂牌 / 包名", "<厂牌>\\<包名>"),
    ("kind-brand", "类型 / 厂牌", "Serum 1\\<厂牌>"),
    ("brand", "只按厂牌", "<厂牌>"),
    ("pack", "只按包名", "<包名>"),
    ("kind", "只按类型", "Serum 1"),
];

/// 包所在的目录：从文件路径往上找到名字等于包名的那一层
pub fn pack_dir(r: &Rec) -> String {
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

// ---------------------------------------------------------------- 模型
/// 跨线程唤醒回调（UI 层注入，用于请求重绘）
pub type WakeFn = Arc<dyn Fn() + Send + Sync>;

pub struct AppModel {
    pub roots: Vec<String>,
    pub root_input: String,
    pub out: String,
    pub mode: String,
    pub conflict: String,
    pub include_other: bool,
    /// 显示重复记录（默认 false = 排除重复）——数据一览的「排除重复」开关
    pub show_dups: bool,
    pub dedupe_global: bool,
    pub dry_run: bool,

    pub recs: Vec<Rec>,
    pub brands: Vec<(String, usize, u64)>,
    pub brand_filter: HashSet<String>,
    pub brand_search: String,
    pub pack_search: String,
    /// 0=全部 | 1=Serum 1 | 2=Serum 2 | 3=Sylenth1 | 4=其他
    pub kind_filter: usize,
    pub sort_col: SortCol,
    pub sort_desc: bool,
    pub theme_pref: ThemePreference,

    pub summary: SummaryStats,
    pub view: Vec<PackRow>,
    pub view_dirty: bool,
    pub selected: Option<usize>,

    pub progress: (String, usize, usize),
    pub status: String,
    pub busy: bool,

    rx: Option<Receiver<Msg>>,
    wake: Option<WakeFn>,
}

impl AppModel {
    pub fn with_defaults() -> Self {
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
            show_dups: false,
            dedupe_global: false,
            dry_run: false,
            recs: Vec::new(),
            brands: Vec::new(),
            brand_filter: HashSet::new(),
            brand_search: String::new(),
            pack_search: String::new(),
            kind_filter: 0,
            sort_col: SortCol::Count,
            sort_desc: true,
            theme_pref: ThemePreference::System,
            summary: SummaryStats::default(),
            view: Vec::new(),
            view_dirty: true,
            selected: None,
            progress: (String::new(), 0, 0),
            status: "就绪 · 添加源目录后点「扫描」".to_string(),
            busy: false,
            rx: None,
            wake: None,
        }
    }

    /// 注入 UI 唤醒回调（后台线程发消息后请求重绘）
    pub fn set_wake(&mut self, wake: WakeFn) {
        self.wake = Some(wake);
    }

    pub fn dedupe(&self) -> Dedupe {
        if self.dedupe_global {
            Dedupe::Global
        } else {
            Dedupe::Pack
        }
    }

    // ------------------------------------------------ 过滤
    pub fn matches(&self, r: &Rec) -> bool {
        if !self.include_other && r.kind == Kind::Other {
            return false;
        }
        match self.kind_filter {
            1 if r.kind != Kind::Serum1 => return false,
            2 if r.kind != Kind::Serum2 => return false,
            3 if r.kind != Kind::Sylenth1 => return false,
            4 if r.kind != Kind::Other => return false,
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

    pub fn visible_count(&self) -> usize {
        self.recs
            .iter()
            .filter(|r| (self.show_dups || r.dup_of.is_none()) && self.matches(r))
            .count()
    }

    /// 精确的可整理集合：默认排除重复、套用全部筛选（整理必须用这个）；
    /// show_dups 打开时重复记录也参与。
    pub fn visible_recs(&self) -> Vec<Rec> {
        self.recs
            .iter()
            .filter(|r| (self.show_dups || r.dup_of.is_none()) && self.matches(r))
            .cloned()
            .collect()
    }

    // ------------------------------------------------ 视图聚合
    pub fn rebuild_brands(&mut self) {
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

    pub fn rebuild_view(&mut self) {
        let mut m: HashMap<(Kind, String, String), (usize, u64, String, String)> = HashMap::new();
        let mut vis_presets = 0usize;
        let mut vis_size = 0u64;
        for r in &self.recs {
            if (!self.show_dups && r.dup_of.is_some()) || !self.matches(r) {
                continue;
            }
            vis_presets += 1;
            vis_size += r.size;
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

        let sort_col = self.sort_col;
        let sort_desc = self.sort_desc;
        v.sort_by(|a, b| {
            let ord = match sort_col {
                SortCol::Kind => a.kind.tag().cmp(b.kind.tag()),
                SortCol::Brand => a.brand.to_lowercase().cmp(&b.brand.to_lowercase()),
                SortCol::Pack => a.pack.to_lowercase().cmp(&b.pack.to_lowercase()),
                SortCol::Count => a.count.cmp(&b.count),
                SortCol::Size => a.size.cmp(&b.size),
            };
            let ord = if sort_desc { ord.reverse() } else { ord };
            ord.then_with(|| a.pack.cmp(&b.pack))
        });

        let mut s1 = 0usize;
        let mut s2 = 0usize;
        let mut syl = 0usize;
        let mut other = 0usize;
        let mut total_dups = 0usize;
        let mut total_size = 0u64;
        for r in &self.recs {
            match r.kind {
                Kind::Serum1 => s1 += 1,
                Kind::Serum2 => s2 += 1,
                Kind::Sylenth1 => syl += 1,
                Kind::Other => other += 1,
            }
            if r.dup_of.is_some() {
                total_dups += 1;
            }
            total_size += r.size;
        }

        self.summary = SummaryStats {
            total_presets: self.recs.len(),
            total_packs: scan::count_packs(&self.recs),
            total_brands: self.brands.len(),
            total_dups,
            total_size,
            s1_count: s1,
            s2_count: s2,
            syl_count: syl,
            other_count: other,
            vis_presets,
            vis_packs: v.len(),
            vis_size,
        };
        self.view = v;
        self.view_dirty = false;
    }

    pub fn toggle_sort(&mut self, col: SortCol) {
        if self.sort_col == col {
            self.sort_desc = !self.sort_desc;
        } else {
            self.sort_col = col;
            self.sort_desc = matches!(col, SortCol::Count | SortCol::Size);
        }
        self.view_dirty = true;
    }

    /// 视图懒重建（UI 每帧取 view 前调用）
    pub fn ensure_view(&mut self) {
        if self.view_dirty {
            self.rebuild_view();
        }
    }

    // ------------------------------------------------ 行内动作
    /// 状态层处理 OnlyBrand/OnlyPack/ClearBrands；
    /// 平台动作（Open/Select/Copy）原样返回给 UI 层执行。
    pub fn apply(&mut self, acts: Vec<Act>) -> Vec<Act> {
        let mut platform_acts = Vec::new();
        for a in acts {
            match a {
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
                other => platform_acts.push(other),
            }
        }
        platform_acts
    }

    // ------------------------------------------------ 动作
    pub fn do_scan(&mut self) {
        self.do_scan_ex(false);
    }

    pub fn do_scan_ex(&mut self, force_rescan: bool) {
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
        self.summary = SummaryStats::default();
        self.view_dirty = true;
        self.status = if force_rescan {
            "全量重扫中…".into()
        } else {
            "扫描中…".into()
        };
        self.progress = ("扫描".into(), 0, 0);

        let roots = self.roots.clone();
        let wake = self.wake.clone();
        let threads = thread::available_parallelism().map(|n| n.get()).unwrap_or(8);
        let nroots = roots.len();

        thread::spawn(move || {
            let started = std::time::Instant::now();
            let mut cache = if force_rescan {
                ScanCache {
                    version: crate::cache::CACHE_VERSION,
                    entries: HashMap::new(),
                }
            } else {
                ScanCache::load()
            };
            let before_entries = cache.entries.len();

            // 多根进度累计
            let mut finished_done = 0usize;
            let mut finished_total = 0usize;
            for (idx, root) in roots.iter().enumerate() {
                let path = std::path::PathBuf::from(root);
                if !path.is_dir() {
                    let _ = tx.send(Msg::Error(format!("目录不存在：{}", root)));
                    continue;
                }
                let tx2 = tx.clone();
                let wake2 = wake.clone();
                let base_done = finished_done;
                let base_total = finished_total;
                let last_total = std::cell::Cell::new(0usize);
                let mut last = 0usize;
                let recs = scan::scan_all_with_cache(
                    &path,
                    threads,
                    2000,
                    Some(&mut cache),
                    |done, total| {
                        last_total.set(total);
                        if done == 0 || done == total || done.saturating_sub(last) >= 512 {
                            last = done;
                            let _ = tx2.send(Msg::Progress {
                                phase: if nroots > 1 {
                                    format!("扫描 {}/{}", idx + 1, nroots)
                                } else {
                                    "扫描".into()
                                },
                                done: base_done + done,
                                total: base_total + total,
                            });
                            if let Some(w) = &wake2 {
                                w();
                            }
                        }
                    },
                );
                let t = last_total.get();
                finished_done += t;
                finished_total += t;
                let _ = tx.send(Msg::Records(recs));
                if let Some(w) = &wake {
                    w();
                }
            }
            let after_entries = cache.entries.len();
            let newly_added = after_entries.saturating_sub(before_entries);
            let cache_hits = if force_rescan {
                0
            } else {
                finished_total.saturating_sub(newly_added)
            };
            cache.save();

            let _ = tx.send(Msg::ScanDone {
                secs: started.elapsed().as_secs_f64(),
                cache_hits,
            });
            if let Some(w) = &wake {
                w();
            }
        });
    }

    pub fn do_organize(&mut self) {
        if self.busy {
            return;
        }
        // 【缺陷修正 2】整理严格走 visible_recs()（排除重复 + 全部筛选）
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
        let wake = self.wake.clone();
        let threads = thread::available_parallelism().map(|n| n.get()).unwrap_or(8);

        thread::spawn(move || {
            let stats = run_organize(&recs, &opts, threads, 500, |done, total| {
                let _ = tx.send(Msg::Progress {
                    phase: "整理".into(),
                    done,
                    total,
                });
                if let Some(w) = &wake {
                    w();
                }
            });
            let _ = tx.send(Msg::OrgDone(stats));
            if let Some(w) = &wake {
                w();
            }
        });
    }

    // ------------------------------------------------ 消息泵
    /// 排空后台消息并落库；返回本轮是否有状态变化（UI 据此重绘）
    pub fn pump(&mut self) -> bool {
        let mut msgs: Vec<Msg> = Vec::new();
        if let Some(rx) = &self.rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        if msgs.is_empty() {
            return false;
        }
        let mut got = false;
        for m in msgs {
            match m {
                Msg::Progress { phase, done, total } => self.progress = (phase, done, total),
                Msg::Records(rs) => {
                    self.recs.extend(rs);
                    got = true;
                }
                Msg::ScanDone { secs, cache_hits } => {
                    let dups = {
                        let dm = self.dedupe();
                        scan::mark_dups(&mut self.recs, dm)
                    };
                    self.rebuild_brands();
                    self.rebuild_view();
                    self.busy = false;
                    self.rx = None;
                    let nb = self.brands.len();
                    let cache_note = if cache_hits > 0 {
                        format!(" · 缓存命中 {}", cache_hits)
                    } else {
                        String::new()
                    };
                    self.status = format!(
                        "扫描完成 {:.2}s · {} 预设 · {} 包 · {} 厂牌 · 包内重复 {}{}",
                        secs,
                        self.recs.len(),
                        self.summary.total_packs,
                        nb,
                        dups,
                        cache_note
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
                        format!(
                            "演练完成 {:.2}s · 计划 {} · {} 个目录{}",
                            st.secs, st.planned, st.dirs, extra
                        )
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
        true
    }

    // ------------------------------------------------ 开关联动
    pub fn set_include_other(&mut self, v: bool) {
        self.include_other = v;
        self.rebuild_brands();
        self.view_dirty = true;
    }

    /// 排除/显示重复记录（数据一览的「排除重复」开关）
    pub fn set_show_dups(&mut self, v: bool) {
        self.show_dups = v;
        self.view_dirty = true;
    }

    pub fn set_dedupe_global(&mut self, v: bool) {
        self.dedupe_global = v;
        for r in self.recs.iter_mut() {
            r.dup_of = None;
        }
        let dm = self.dedupe();
        scan::mark_dups(&mut self.recs, dm);
        self.rebuild_brands();
        self.view_dirty = true;
    }
}

// ---------------------------------------------------------------- 整理执行
/// 执行整理。【缺陷修正 1】dry-run 不预建输出目录
/// （原 gui.rs 在调用 organize::run 前无条件 create_dir_all，演练也建目录）。
pub fn run_organize(
    recs: &[Rec],
    opts: &OrgOpts,
    threads: usize,
    batch: usize,
    mut cb: impl FnMut(usize, usize),
) -> Stats {
    if !opts.dry_run {
        let _ = std::fs::create_dir_all(&opts.out);
    }
    organize::run(recs, opts, threads, batch, &mut cb)
}

// ---------------------------------------------------------------- 逻辑自检
/// 纯逻辑断言（不依赖 GUI/真实数据），返回 (检查名, 是否通过, 说明)。
pub fn logic_selftest() -> Vec<(String, bool, String)> {
    use crate::brand;

    let mut out: Vec<(String, bool, String)> = Vec::new();
    let mut check = |name: &str, ok: bool, detail: String| {
        out.push((name.to_string(), ok, detail));
    };

    // --- 造一批合成记录
    let mk = |path: &str, kind: Kind, brand: &str, pack: &str, name: &str, size: u64| Rec {
        path: path.into(),
        kind,
        brand: brand.into(),
        pack: pack.into(),
        name: name.into(),
        size,
        dup_of: None,
    };
    let mut recs = vec![
        mk(r"E:\Sample Pack\PackA\A1.fxp", Kind::Serum2, "Echo", "PackA", "a1", 100),
        mk(r"E:\Sample Pack\PackA\A2.fxp", Kind::Serum2, "Echo", "PackA", "a2", 200),
        mk(r"E:\Sample Pack\PackA\A1 dup.fxp", Kind::Serum2, "Echo", "PackA", "a1", 100), // 包内重复
        mk(r"E:\Sample Pack\PackB\B1.fxp", Kind::Serum1, "Bouncer", "PackB", "b1", 300),
        mk(r"E:\Sample Pack\Other\C1.fxp", Kind::Other, "SomeBrand", "PackC", "c1", 400),
    ];

    // --- group_key 六模式（规则语义不能变）
    let gk_ok = recs[0].group_key("kind-pack") == "Serum 2\\PackA"
        && recs[0].group_key("brand-pack") == "Echo\\PackA"
        && recs[3].group_key("kind-brand") == "Serum 1\\Bouncer"
        && recs[1].group_key("brand") == "Echo"
        && recs[1].group_key("pack") == "PackA"
        && recs[3].group_key("kind") == "Serum 1";
    check("group_key 六模式", gk_ok, format!("Serum2 包名={:?}", recs[0].group_key("kind-pack")));

    // --- mark_dups 包内去重
    let dups = scan::mark_dups(&mut recs, Dedupe::Pack);
    let dup_marked = recs[2].dup_of.is_some() && recs[0].dup_of.is_none() && dups == 1;
    check("mark_dups 包内去重", dup_marked, format!("dups={}", dups));

    // --- 默认过滤：排除 Other 与 dup
    let mut app = AppModel::with_defaults();
    app.recs = recs.clone();
    let vc = app.visible_count();
    check(
        "默认可见数（排 Other/排重复）",
        vc == 3,
        format!("visible_count={}", vc),
    );

    // --- include_other 打开后 4 条
    app.set_include_other(true);
    let vc2 = app.visible_count();
    check("include_other 可见数", vc2 == 4, format!("visible_count={}", vc2));

    // --- show_dups 打开后含重复共 5 条
    app.set_show_dups(true);
    let vc2b = app.visible_count();
    check("show_dups 显示重复", vc2b == 5, format!("visible_count={}", vc2b));
    app.set_show_dups(false);

    // --- kind_filter=1 只看 S1
    app.kind_filter = 1;
    let vc3 = app.visible_count();
    check("kind_filter=S1", vc3 == 1, format!("visible_count={}", vc3));
    app.kind_filter = 0;

    // --- 厂牌筛选空集合 = 全部；非空 = 白名单
    app.brand_filter.clear();
    let all = app.visible_count();
    app.brand_filter.insert("Echo".into());
    let one = app.visible_count();
    check(
        "厂牌筛选（空=全部/非空=白名单）",
        all == 4 && one == 2,
        format!("all={} one={}", all, one),
    );
    app.brand_filter.clear();

    // --- 包搜索命中 pack 或 brand
    app.pack_search = "packb".into();
    let s1 = app.visible_count();
    app.pack_search = "echo".into();
    let s2 = app.visible_count();
    check(
        "包搜索（pack/brand 均可命中）",
        s1 == 1 && s2 == 2,
        format!("packb={} echo={}", s1, s2),
    );
    app.pack_search.clear();

    // --- visible_recs 精确性：不含 dup_of
    let vis = app.visible_recs();
    let vis_ok = vis.iter().all(|r| r.dup_of.is_none()) && vis.len() == 4;
    check("visible_recs 精确性", vis_ok, format!("len={}", vis.len()));

    // --- 视图聚合：按 (Kind,brand,pack) 分组、计数、按 count 降序
    // 4 条可见记录 → 3 组：PackA(2) + PackB(1) + PackC(1)
    app.set_include_other(true);
    app.rebuild_view();
    let v = &app.view;
    let group_ok = v.len() == 3
        && v.iter().find(|r| r.pack == "PackA").map(|r| r.count) == Some(2) // a1+a2（a1 dup 不计）
        && v[0].count >= v[1].count;
    check(
        "rebuild_view 聚合/排序",
        group_ok,
        format!("rows={} first={}", v.len(), v.first().map(|r| r.pack.clone()).unwrap_or_default()),
    );

    // --- pack_dir：回溯到名字==包名的目录
    let pd = pack_dir(&recs[0]);
    check(
        "pack_dir 回溯",
        pd.ends_with("PackA"),
        format!("dir={}", pd),
    );

    // --- 跨包去重：同名同大小跨包只留一份
    let mut g = vec![
        mk(r"E:\p1\PackX\x.fxp", Kind::Serum2, "A", "PackX", "x", 10),
        mk(r"E:\p2\PackY\x.fxp", Kind::Serum2, "B", "PackY", "x", 10),
    ];
    let gd = scan::mark_dups(&mut g, Dedupe::Global);
    let pk = {
        let mut g2 = vec![
            mk(r"E:\p1\PackX\x.fxp", Kind::Serum2, "A", "PackX", "x", 10),
            mk(r"E:\p2\PackY\x.fxp", Kind::Serum2, "B", "PackY", "x", 10),
        ];
        scan::mark_dups(&mut g2, Dedupe::Pack)
    };
    check(
        "跨包 vs 包内去重",
        gd == 1 && pk == 0,
        format!("global={} pack={}", gd, pk),
    );

    // --- dry-run 不建目录（缺陷修正 1）
    let tmp = std::env::temp_dir().join("serum_org_selftest_dryrun_out");
    let _ = std::fs::remove_dir_all(&tmp);
    let opts = OrgOpts {
        out: tmp.clone(),
        mode: "kind-pack".into(),
        move_files: false,
        dry_run: true,
        conflict: "skip".into(),
    };
    let st = run_organize(&vis, &opts, 2, 50, |_, _| {});
    let no_dir = !tmp.exists() && st.planned > 0;
    check(
        "dry-run 不建目录",
        no_dir,
        format!("dir_exists={} planned={}", tmp.exists(), st.planned),
    );
    let _ = std::fs::remove_dir_all(&tmp);

    // --- brand 词典可用
    check(
        "厂牌词典加载",
        brand::dict_size() > 600,
        format!("dict_size={}", brand::dict_size()),
    );

    // --- Sylenth1 识别与容器回溯
    let syl_sample = std::path::Path::new(
        r"B:\Documents\deepseek-harness\default-workspace\kontakt8-hang\serum-org-project\sylenth 1 - Dreamer.fxp",
    );
    if syl_sample.exists() {
        let k = scan::detect_kind(syl_sample);
        check(
            "Sylenth1 FXP 文件头识别",
            k == Kind::Sylenth1,
            format!("kind={:?}", k),
        );
    }
    let syl_pack = crate::classify::infer_pack(
        &[
            "Dropgun Samples".into(),
            "Dropgun Samples - Vocal Future Bass 2".into(),
            "Presets".into(),
            "Sylenth1".into(),
        ],
        "Sylenth1",
        "dropgun samples",
    );
    check(
        "Sylenth1 容器目录回溯",
        syl_pack == "Dropgun Samples - Vocal Future Bass 2",
        format!("pack={}", syl_pack),
    );
    check(
        "Sylenth1 厂牌归一化匹配",
        brand::brand_of("Surge Sounds - Melo - Serum Presets") == "Surge Sounds"
            && brand::brand_of("Big EDM Melodic Future MYTHS") == "Big EDM Sounds",
        "Aho-Corasick 匹配校验".into(),
    );

    out
}
