//! 厂牌（供应商）推断
//!
//! 词典来自两处合并：
//!   1. 用户本机实际出现的厂牌（人工确认）
//!   2. ProducerLoops「Sample Labels」全站清单（580 个，来自 sitemap_uk_labels.xml）
//! 数据在 `brands.tsv`，格式 `规范名<TAB>规范化别名`。

use aho_corasick::{AhoCorasick, MatchKind};
use std::collections::HashSet;
use std::sync::OnceLock;

struct BrandMatcher {
    table: Vec<(String, String)>,
    ac: AhoCorasick,
}

static MATCHER: OnceLock<BrandMatcher> = OnceLock::new();

fn matcher() -> &'static BrandMatcher {
    MATCHER.get_or_init(|| {
        let mut v: Vec<(String, String)> = Vec::new();
        for line in include_str!("brands.tsv").lines() {
            let line = line.trim_end();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((canon, alias)) = line.split_once('\t') {
                let canon = canon.trim();
                let alias = alias.trim();
                if !canon.is_empty() && !alias.is_empty() {
                    v.push((canon.to_string(), alias.to_string()));
                }
            }
        }
        // 长别名优先，避免 "sound" 抢先于 "surge sounds"
        v.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        let patterns: Vec<String> = v.iter().map(|(_, alias)| format!(" {} ", alias)).collect();
        let ac = AhoCorasick::builder()
            .match_kind(MatchKind::Standard)
            .build(&patterns)
            .expect("brand AhoCorasick build");
        BrandMatcher { table: v, ac }
    })
}

/// 结构词：出现这些词说明这个文件夹只是在描述「内容类型」，不是产品名
const STRUCT: &[&str] = &[
    "serum", "sylenth", "sylenth1", "preset", "presets", "patch", "patches", "soundbank",
    "soundset", "bank", "banks", "sample", "samples", "pack", "packs", "project", "projects",
    "file", "files", "wav", "midi", "fxp", "fxb", "user", "sound", "sounds", "bundle",
    "collection", "set", "vol", "volume", "part", "disc", "cd", "for",
];

/// 这些不是厂牌（插件名 / 类别 / 占位目录）
const NOT_BRAND: &[&str] = &[
    "a", "b", "c", "d", "e", "x", "y", "z",
    "project", "projects", "melodies", "bells", "clean", "drop", "break",
    "bank", "banks", "distortion", "overdrive", "acoustic", "halion",
    "sylenth", "sylenth1", "sylenth 1", "syleth", "spire", "massive", "vital",
    "fx", "fxs", "kits", "kit", "patches", "sounds", "misc", "other",
    "others", "various", "unknown", "untitled", "new folder", "demo",
    "serum", "presets", "preset", "samples", "sample", "bundle", "pack",
    "未标注",
];

/// 通用提取时停在这些词
const STOP: &[&str] = &[
    "the", "a", "an", "of", "for", "and", "with", "by", "feat", "ft", "vs", "x",
    "vol", "volume", "part", "pt", "disc", "cd", "no", "edition", "series",
    "pack", "packs", "sample", "samples", "samplepack", "preset", "presets",
    "serum", "sylenth", "sylenth1", "soundbank", "soundset", "bank", "banks",
    "individual", "patch", "patches", "wav", "midi", "flp", "fxp", "fxb",
    "project", "projects", "kit", "kits", "construction", "demo", "bonus",
    "new", "free", "full", "complete", "collection", "bundle", "set",
    "drum", "drums", "bass", "basses", "lead", "leads", "pad", "pads",
    "pluck", "plucks", "synth", "synths", "keys", "fx", "fxs", "sfx",
    "chord", "chords", "chrdz", "vocal", "vocals", "arp", "arps",
    "hit", "hits", "loop", "loops", "multi", "multis", "atmos", "atmospheres",
];

/// 归一化：分隔符统一成空格、折叠空白、小写
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    let mut prev_space = true;
    for ch in s.chars() {
        let mapped = match ch {
            '_' | '.' | '(' | ')' | '[' | ']' | '{' | '}' | ',' | '&' | '/' | '+' | '-' => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            for lc in mapped.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        }
    }
    out.trim().to_string()
}

pub fn is_struct_word(t: &str) -> bool {
    STRUCT.contains(&t) || t.chars().all(|c| c.is_ascii_digit())
}

fn tokens_keep_case(s: &str) -> Vec<String> {
    s.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '_' | '-' | '.' | '(' | ')' | '[' | ']' | '{' | '}' | '&' | ',' | '/' | '+'
            )
    })
    .filter(|t| !t.is_empty())
    .map(|t| t.trim().to_string())
    .filter(|t| !t.is_empty())
    .collect()
}

fn is_stop(tok: &str) -> bool {
    STOP.contains(&tok.to_lowercase().as_str())
}

fn all_digits(tok: &str) -> bool {
    !tok.is_empty() && tok.chars().all(|c| c.is_ascii_digit())
}

fn not_a_brand(name: &str) -> bool {
    let l = name.trim().to_lowercase();
    l.is_empty() || l.chars().count() <= 1 || NOT_BRAND.contains(&l.as_str())
}

/// 词典匹配：Aho-Corasick 一次扫描，出现位置最靠前优先，同位置取最长别名
fn dict_match(normalized: &str) -> Option<&'static str> {
    if normalized.is_empty() {
        return None;
    }
    let m = matcher();
    let hay = format!(" {} ", normalized);
    let mut best: Option<(usize, usize, &'static str)> = None;
    for mat in m.ac.find_overlapping_iter(&hay) {
        let idx = mat.pattern().as_usize();
        let pos = mat.start();
        let len = m.table[idx].1.len();
        let canon = m.table[idx].0.as_str();
        let cand = (pos, len, canon);
        best = match best {
            None => Some(cand),
            Some(b) => {
                if cand.0 < b.0 || (cand.0 == b.0 && cand.1 > b.1) {
                    Some(cand)
                } else {
                    Some(b)
                }
            }
        };
    }
    best.map(|(_, _, c)| c)
}

/// 从包名推断厂牌
pub fn brand_of(pack: &str) -> String {
    let normalized = normalize(pack);
    if normalized.is_empty() {
        return "未标注".to_string();
    }

    // 1. 词典（位置最前 + 别名最长）
    if let Some(canon) = dict_match(&normalized) {
        return canon.to_string();
    }

    // 2. 「厂牌 - 包名」约定：取第一个 " - " 之前的部分
    if let Some(head) = split_label(pack) {
        if !not_a_brand(&head) {
            return head;
        }
    }

    // 3. 通用提取：开头 1–3 个 token，遇类别/结构词停
    let toks = tokens_keep_case(pack);
    if toks.is_empty() {
        return "未标注".to_string();
    }
    let mut picked: Vec<String> = Vec::new();
    for t in toks.iter() {
        if picked.len() >= 3 {
            break;
        }
        if all_digits(t) || is_stop(t) {
            break;
        }
        picked.push(t.clone());
    }
    // 首词就是停用词（如 `W.A.Production…` 的 "A"）时，退一步直接取前 3 个非数字词
    if picked.is_empty() {
        for t in toks.iter() {
            if picked.len() >= 3 {
                break;
            }
            if all_digits(t) {
                continue;
            }
            picked.push(t.clone());
        }
    }
    if picked.is_empty() {
        return "未标注".to_string();
    }
    let name = picked.join(" ");
    if not_a_brand(&name) {
        "未标注".to_string()
    } else {
        name
    }
}

/// 取第一个分隔符之前的部分（保大小写）
fn split_label(pack: &str) -> Option<String> {
    let mut best: Option<usize> = None;
    for sep in [" - ", " – ", " — ", " —", " –", " -"] {
        if let Some(i) = pack.find(sep) {
            best = Some(match best {
                None => i,
                Some(b) => b.min(i),
            });
        }
    }
    let i = best?;
    let head = pack[..i].trim();
    if head.is_empty() {
        None
    } else {
        Some(head.to_string())
    }
}

/// 该包名是否「只是厂牌 + 结构词」（如 `Brighter Days - Presets`）
pub fn is_brand_plus_struct(name: &str, brand_norm: &str) -> bool {
    if brand_norm.is_empty() || brand_norm == "未标注" {
        return false;
    }
    let brand_toks: HashSet<&str> = brand_norm.split_whitespace().collect();
    let toks = tokens_keep_case(&normalize(name));
    let rest: Vec<&String> = toks.iter().filter(|t| !brand_toks.contains(t.as_str())).collect();
    if rest.is_empty() {
        return false;
    }
    rest.iter().all(|t| is_struct_word(&t.to_lowercase()))
}

/// 已知厂牌数量（供 UI 显示）
pub fn dict_size() -> usize {
    let mut s: HashSet<&str> = HashSet::new();
    for (c, _) in &matcher().table {
        s.insert(c.as_str());
    }
    s.len()
}