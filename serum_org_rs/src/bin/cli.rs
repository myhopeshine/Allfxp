//! serum-org 命令行

use clap::{Args, Parser, Subcommand};
use serum_org::organize::{self, OrgOpts};
use serum_org::scan::{self, Dedupe};
use serum_org::types::{human, truncate, Kind};
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Parser)]
#[command(name = "serum-org", version, about = "Serum 预设扫描与整理（按厂牌 / 包名）")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 扫描并列出所有预设
    Scan(ScanArgs),
    /// 按厂牌 / 类型 / 包名 整理到目标目录
    Organize(OrgArgs),
    /// 列出所有厂牌及数量
    Brands(BrandsArgs),
    /// 写入环境自检
    Probe(ProbeArgs),
}

#[derive(Args)]
struct ScanArgs {
    root: PathBuf,
    #[arg(long)]
    json: bool,
    #[arg(long, default_value_t = 0)]
    threads: usize,
    #[arg(long)]
    kind: Option<String>,
    /// 只看某个厂牌（忽略大小写，可重复）
    #[arg(long = "brand")]
    brands: Vec<String>,
    #[arg(long, default_value_t = 0)]
    limit: usize,
    #[arg(long)]
    packs: bool,
    #[arg(long)]
    brand_stats: bool,
    /// 去重范围: pack（默认，同包内） | global（跨包） | off
    #[arg(long, default_value = "pack")]
    dedupe: String,
    #[arg(long, default_value_t = 2000)]
    chunk: usize,
}

#[derive(Args)]
struct BrandsArgs {
    root: PathBuf,
    #[arg(long, default_value_t = 0)]
    threads: usize,
    #[arg(long, default_value_t = 0)]
    limit: usize,
}

#[derive(Args)]
struct OrgArgs {
    root: PathBuf,
    #[arg(long)]
    out: PathBuf,
    /// kind-pack | pack | kind | brand | brand-pack | kind-brand
    #[arg(long, default_value = "kind-pack")]
    mode: String,
    #[arg(long)]
    move_files: bool,
    #[arg(long)]
    dry_run: bool,
    /// skip | rename | overwrite
    #[arg(long, default_value = "skip")]
    conflict: String,
    #[arg(long)]
    include_other: bool,
    #[arg(long, default_value_t = 0)]
    threads: usize,
    #[arg(long)]
    json: bool,
    #[arg(long, default_value_t = 0)]
    per_pack_limit: usize,
    /// 只整理这些包名（每行一个）
    #[arg(long)]
    only_packs: Option<PathBuf>,
    /// 只整理这些厂牌（忽略大小写，可重复）
    #[arg(long = "brand")]
    brands: Vec<String>,
    /// 只整理这些厂牌（文件，每行一个）
    #[arg(long)]
    only_brands: Option<PathBuf>,
    /// 去重范围: pack（默认，同包内） | global（跨包） | off
    #[arg(long, default_value = "pack")]
    dedupe: String,
    #[arg(long, default_value_t = 2000)]
    chunk: usize,
}

#[derive(Args)]
struct ProbeArgs {
    path: PathBuf,
}

fn auto_threads() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(8)
}

fn dedupe_mode(s: &str) -> Dedupe {
    Dedupe::parse(s).unwrap_or(Dedupe::Pack)
}

fn jline(w: &mut impl Write, v: serde_json::Value) {
    let _ = serde_json::to_writer(&mut *w, &v);
    let _ = w.write_all(b"\n");
    let _ = w.flush();
}

fn main() {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Scan(a) => cmd_scan(a),
        Cmd::Organize(a) => cmd_organize(a),
        Cmd::Brands(a) => cmd_brands(a),
        Cmd::Probe(a) => cmd_probe(a),
    }
}

// ---------------------------------------------------------------- scan
fn cmd_scan(a: ScanArgs) {
    let t0 = Instant::now();
    let threads = if a.threads == 0 { auto_threads() } else { a.threads };
    let json = a.json;
    let stdout = std::io::stdout();
    let mut w = BufWriter::new(stdout.lock());
    let mut last = 0usize;

    let mut recs = scan::scan_all(&a.root, threads, a.chunk, |done, total| {
        if json && (done == 0 || done == total || done - last >= 2000) {
            last = done;
            jline(
                &mut w,
                serde_json::json!({"t":"p","phase":"scan","done":done,"total":total}),
            );
        }
    });

    let dups = scan::mark_dups(&mut recs, dedupe_mode(&a.dedupe));

    if let Some(k) = a.kind.as_deref() {
        let want = match k.to_ascii_lowercase().as_str() {
            "s1" | "serum1" => Some(Kind::Serum1),
            "s2" | "serum2" => Some(Kind::Serum2),
            "sy1" | "sylenth" | "sylenth1" => Some(Kind::Sylenth1),
            "other" | "ot" => Some(Kind::Other),
            _ => None,
        };
        if let Some(x) = want {
            recs.retain(|r| r.kind == x);
        }
    }
    if !a.brands.is_empty() {
        let want: HashSet<String> = a.brands.iter().map(|b| b.to_lowercase()).collect();
        recs.retain(|r| want.contains(&r.brand.to_lowercase()));
    }

    let secs = t0.elapsed().as_secs_f64();
    let n_brands = {
        let mut s: HashSet<&str> = HashSet::new();
        for r in &recs {
            s.insert(r.brand.as_str());
        }
        s.len()
    };

    if json {
        for r in &recs {
            jline(&mut w, serde_json::to_value(r).unwrap_or_default());
        }
        jline(
            &mut w,
            serde_json::json!({
                "t":"done","total":recs.len(),"dups":dups,"secs":secs,"threads":threads,
                "s1":recs.iter().filter(|r| r.kind==Kind::Serum1).count(),
                "s2":recs.iter().filter(|r| r.kind==Kind::Serum2).count(),
                "sy1":recs.iter().filter(|r| r.kind==Kind::Sylenth1).count(),
                "other":recs.iter().filter(|r| r.kind==Kind::Other).count(),
                "packs": scan::count_packs(&recs),
                "brands": n_brands,
            }),
        );
        return;
    }

    println!("扫描完成：{:.2} 秒（{} 线程）", secs, threads);
    let s1 = recs.iter().filter(|r| r.kind == Kind::Serum1).count();
    let s2 = recs.iter().filter(|r| r.kind == Kind::Serum2).count();
    let sy1 = recs.iter().filter(|r| r.kind == Kind::Sylenth1).count();
    let ot = recs.iter().filter(|r| r.kind == Kind::Other).count();
    let mut brand_set: HashSet<&str> = HashSet::new();
    for r in &recs {
        brand_set.insert(r.brand.as_str());
    }
    println!(
        "  总计 {}   Serum1 {}   Serum2 {}   Sylenth1 {}   Other {}",
        recs.len(),
        s1,
        s2,
        sy1,
        ot
    );
    println!(
        "  包 {}   厂牌 {}   重复 {}",
        scan::count_packs(&recs),
        brand_set.len(),
        dups
    );

    if a.brand_stats {
        let g = organize::group_counts(&recs, "brand");
        println!("\n厂牌统计（共 {} 个，列出前 40）:", g.len());
        for (b, n, sz) in g.iter().take(40) {
            println!("  {:>6} 个  {:>10}  {}", n, human(*sz), b);
        }
    }
    if a.packs {
        let g = organize::group_counts(&recs, "kind-pack");
        println!("\n包统计（共 {} 个，列出前 40）:", g.len());
        for (p, n, sz) in g.iter().take(40) {
            println!("  {:>6} 个  {:>10}  {}", n, human(*sz), p);
        }
    }
    if a.limit > 0 {
        println!("\n前 {} 条:", a.limit.min(recs.len()));
        for r in recs.iter().take(a.limit) {
            println!(
                "  [{}] {:<26} {:<44} {}",
                r.kind.tag(),
                truncate(&r.brand, 26),
                truncate(&r.pack, 44),
                r.path
            );
        }
    }
}

// ---------------------------------------------------------------- brands
fn cmd_brands(a: BrandsArgs) {
    let threads = if a.threads == 0 { auto_threads() } else { a.threads };
    let mut recs = scan::scan_all(&a.root, threads, 2000, |_, _| {});
    scan::mark_dups(&mut recs, Dedupe::Pack);

    let g = organize::group_counts(&recs, "brand");
    println!("厂牌 {} 个（根 {}）\n", g.len(), a.root.display());
    println!("{:>7}  {:>10}  {:>6}  厂牌", "预设", "大小", "包数");
    let lim = if a.limit == 0 { g.len() } else { a.limit };
    for (b, n, sz) in g.iter().take(lim) {
        let packs = {
            let mut s: HashSet<&str> = HashSet::new();
            for r in &recs {
                if &r.brand == b {
                    s.insert(r.pack.as_str());
                }
            }
            s.len()
        };
        println!("{:>7}  {:>10}  {:>6}  {}", n, human(*sz), packs, b);
    }
}

// ---------------------------------------------------------------- organize
fn cmd_organize(a: OrgArgs) {
    let t0 = Instant::now();
    let threads = if a.threads == 0 { auto_threads() } else { a.threads };
    let json = a.json;
    let stdout = std::io::stdout();
    let mut w = BufWriter::new(stdout.lock());
    let mut last = 0usize;

    let mut recs = scan::scan_all(&a.root, threads, a.chunk, |done, total| {
        if json && (done == 0 || done == total || done - last >= 2000) {
            last = done;
            jline(
                &mut w,
                serde_json::json!({"t":"p","phase":"scan","done":done,"total":total}),
            );
        }
    });
    let scan_secs = t0.elapsed().as_secs_f64();
    let dups = scan::mark_dups(&mut recs, dedupe_mode(&a.dedupe));

    if !a.include_other {
        recs.retain(|r| r.kind != Kind::Other);
    }
    recs.retain(|r| r.dup_of.is_none());

    // 厂牌筛选
    let mut brand_filter: HashSet<String> = HashSet::new();
    for b in &a.brands {
        brand_filter.insert(b.to_lowercase());
    }
    if let Some(fp) = &a.only_brands {
        if let Ok(f) = File::open(scan::lp(fp)) {
            for l in BufReader::new(f).lines().filter_map(|l| l.ok()) {
                let t = l.trim();
                if !t.is_empty() {
                    brand_filter.insert(t.to_lowercase());
                }
            }
        }
    }
    if !brand_filter.is_empty() {
        recs.retain(|r| brand_filter.contains(&r.brand.to_lowercase()));
    }

    if let Some(fp) = &a.only_packs {
        if let Ok(f) = File::open(scan::lp(fp)) {
            let want: HashSet<String> = BufReader::new(f)
                .lines()
                .filter_map(|l| l.ok())
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            if !want.is_empty() {
                recs.retain(|r| want.contains(&r.pack));
            }
        }
    }

    if a.per_pack_limit > 0 {
        let mut cnt: std::collections::HashMap<(Kind, String), usize> =
            std::collections::HashMap::new();
        recs.retain(|r| {
            let e = cnt.entry((r.kind, r.pack.clone())).or_insert(0);
            *e += 1;
            *e <= a.per_pack_limit
        });
    }

    let total = recs.len();
    let opts = OrgOpts {
        out: a.out.clone(),
        mode: a.mode.clone(),
        move_files: a.move_files,
        dry_run: a.dry_run,
        conflict: a.conflict.clone(),
    };

    if json {
        jline(
            &mut w,
            serde_json::json!({"t":"p","phase":"copy","done":0,"total":total}),
        );
    } else {
        println!(
            "扫描 {:.2}s，待整理 {} 个（重复 {} 已跳过），模式 {}",
            scan_secs, total, dups, a.mode
        );
    }

    let stats = organize::run(&recs, &opts, threads, a.chunk, |done, t| {
        if json {
            jline(
                &mut w,
                serde_json::json!({"t":"p","phase":"copy","done":done,"total":t}),
            );
        } else if total > 5000 {
            eprint!("\r  复制 {}/{}", done, t);
        }
    });
    if !json && total > 5000 {
        eprintln!();
    }

    if json {
        jline(
            &mut w,
            serde_json::json!({
                "t":"done","total":total,"written":stats.written,"skipped":stats.skipped,
                "planned":stats.planned,"failed":stats.failed,"dups":dups,
                "dirs":stats.dirs,"packs":scan::count_packs(&recs),
                "secs":stats.secs,"dry_run":a.dry_run,"errors":stats.errors,
            }),
        );
        return;
    }

    println!("整理完成，用时 {:.2}s", stats.secs);
    if a.dry_run {
        println!("  [演练] 计划放置 {}（涉及 {} 个目录）", stats.planned, stats.dirs);
    } else {
        println!("  写入 {}", stats.written);
        println!("  跳过 {}", stats.skipped);
        println!("  失败 {}", stats.failed);
        println!("  目录 {}", stats.dirs);
    }
    if !stats.errors.is_empty() {
        println!("  错误样例:");
        for e in stats.errors.iter().take(10) {
            println!("    {}", e);
        }
    }
}

// ---------------------------------------------------------------- probe
fn cmd_probe(a: ProbeArgs) {
    let p = &a.path;
    println!("path        = {}", p.display());
    println!("debug       = {:?}", p);
    println!("exists      = {}", p.exists());
    if let Some(par) = p.parent() {
        println!("parent      = {}", par.display());
        println!("parent exist= {}", par.exists());
        match fs::metadata(par) {
            Ok(m) => println!("parent mode = readonly:{}", m.permissions().readonly()),
            Err(e) => println!("parent stat = ERR {}", e),
        }
    }
    println!("--- create_dir_all ---");
    match fs::create_dir_all(p) {
        Ok(()) => println!("OK"),
        Err(e) => println!("ERR {} | kind={:?} raw={:?}", e, e.kind(), e.raw_os_error()),
    }
    println!("--- write file ---");
    let f = p.join("probe.txt");
    match fs::write(&f, b"x") {
        Ok(()) => println!("OK -> {}", f.display()),
        Err(e) => println!("ERR {} | raw={:?}", e, e.raw_os_error()),
    }
}

#[allow(dead_code)]
fn unused(_: &Path) {}