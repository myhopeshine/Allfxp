//! 把预设复制 / 移动到目标目录

use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::scan::lp;
use crate::types::Rec;

#[derive(Clone, Debug)]
pub struct OrgOpts {
    pub out: PathBuf,
    /// kind-pack（默认） | pack | kind | brand | brand-pack | kind-brand
    pub mode: String,
    pub move_files: bool,
    pub dry_run: bool,
    /// skip | rename | overwrite
    pub conflict: String,
}

impl Default for OrgOpts {
    fn default() -> Self {
        Self {
            out: PathBuf::from("."),
            mode: "kind-pack".into(),
            move_files: false,
            dry_run: true,
            conflict: "skip".into(),
        }
    }
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub written: usize,
    pub skipped: usize,
    pub planned: usize,
    pub failed: usize,
    pub dirs: usize,
    pub errors: Vec<String>,
    pub secs: f64,
}

#[derive(Debug)]
enum Outcome {
    Written,
    Skipped,
    Planned,
    Failed(String),
}

pub fn target_dir(out_root: &Path, mode: &str, r: &Rec) -> PathBuf {
    let mut d = out_root.to_path_buf();
    for seg in r.group_key(mode).split('\\') {
        if !seg.is_empty() {
            d.push(seg);
        }
    }
    d
}

fn do_one(r: &Rec, opts: &OrgOpts) -> (Outcome, String) {
    let dst_dir = target_dir(&opts.out, &opts.mode, r);
    let fname = Path::new(&r.path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| r.name.clone());
    let mut dst = dst_dir.join(&fname);

    if opts.dry_run {
        return (Outcome::Planned, dst.to_string_lossy().to_string());
    }

    if !dst_dir.exists() {
        if let Err(e) = fs::create_dir_all(lp(&dst_dir)) {
            return (
                Outcome::Failed(format!("dir: {}", e)),
                dst.to_string_lossy().to_string(),
            );
        }
    }

    let src = lp(Path::new(&r.path));

    if let Ok(dm) = fs::metadata(lp(&dst)) {
        let sm = fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
        if dm.len() == sm {
            return (Outcome::Skipped, dst.to_string_lossy().to_string());
        }
        match opts.conflict.as_str() {
            "skip" => return (Outcome::Skipped, dst.to_string_lossy().to_string()),
            "rename" => {
                let stem = dst
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let ext = dst
                    .extension()
                    .map(|s| format!(".{}", s.to_string_lossy()))
                    .unwrap_or_default();
                for n in 1..10000 {
                    let cand = dst_dir.join(format!("{} ({}){}", stem, n, ext));
                    if !cand.exists() {
                        dst = cand;
                        break;
                    }
                }
            }
            _ => {}
        }
    }

    let res = if opts.move_files {
        fs::rename(&src, lp(&dst))
            .or_else(|_| fs::copy(&src, lp(&dst)).map(|_| ()).and_then(|_| fs::remove_file(&src)))
    } else {
        fs::copy(&src, lp(&dst)).map(|_| ())
    };

    match res {
        Ok(_) => (Outcome::Written, dst.to_string_lossy().to_string()),
        Err(e) => (
            Outcome::Failed(format!("{}", e)),
            dst.to_string_lossy().to_string(),
        ),
    }
}

/// 执行整理。recs 应当已经过滤过（去重 / 类型 / 品牌 / 包名）
pub fn run(
    recs: &[Rec],
    opts: &OrgOpts,
    threads: usize,
    chunk: usize,
    mut progress: impl FnMut(usize, usize),
) -> Stats {
    let started = std::time::Instant::now();
    let mut stats = Stats::default();
    let total = recs.len();
    progress(0, total);

    // 目录必须先串行建好：Windows 下多线程同时 CreateDirectory 同一路径
    // 会偶发返回 ERROR_ACCESS_DENIED
    if !opts.dry_run {
        let mut dirs: HashSet<PathBuf> = HashSet::new();
        for r in recs {
            dirs.insert(target_dir(&opts.out, &opts.mode, r));
        }
        stats.dirs = dirs.len();
        for d in dirs {
            if let Err(e) = fs::create_dir_all(lp(&d)) {
                stats.failed += 1;
                if stats.errors.len() < 30 {
                    stats.errors.push(format!("{} :: dir: {}", d.display(), e));
                }
            }
        }
    } else {
        let mut dirs: HashSet<PathBuf> = HashSet::new();
        for r in recs {
            dirs.insert(target_dir(&opts.out, &opts.mode, r));
        }
        stats.dirs = dirs.len();
    }

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads)
        .build()
        .ok();
    let cs = chunk.max(256);
    let mut done = 0usize;

    for part in recs.chunks(cs) {
        let outs: Vec<(Outcome, String)> = match &pool {
            Some(p) => p.install(|| part.par_iter().map(|r| do_one(r, opts)).collect()),
            None => part.iter().map(|r| do_one(r, opts)).collect(),
        };
        for (o, path) in outs {
            match o {
                Outcome::Written => stats.written += 1,
                Outcome::Skipped => stats.skipped += 1,
                Outcome::Planned => stats.planned += 1,
                Outcome::Failed(e) => {
                    stats.failed += 1;
                    if stats.errors.len() < 30 {
                        stats.errors.push(format!("{} :: {}", path, e));
                    }
                }
            }
        }
        done += part.len();
        progress(done, total);
    }

    stats.secs = started.elapsed().as_secs_f64();
    stats
}

/// 按分组键聚合统计（供 UI / 报告）
pub fn group_counts(recs: &[Rec], mode: &str) -> Vec<(String, usize, u64)> {
    let mut m: HashMap<String, (usize, u64)> = HashMap::new();
    for r in recs {
        let k = r.group_key(mode);
        let e = m.entry(k).or_insert((0, 0));
        e.0 += 1;
        e.1 += r.size;
    }
    let mut v: Vec<(String, usize, u64)> = m
        .into_iter()
        .map(|(k, (n, s))| (k, n, s))
        .collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}