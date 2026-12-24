//! 包名推断：从预设文件所在路径回溯出"归属包文件夹"

/// 曲风名 —— 这些是「分类文件夹」，不是产品名
const GENRE: &[&str] = &[
    "dubstep", "melodic dubstep", "future bass", "future house", "bass house",
    "tech house", "deep house", "slap house", "house", "techno", "trance",
    "edm", "trap", "drill", "phonk", "hyperpop", "lofi", "lo fi", "chill",
    "chillstep", "ambient", "cinematic", "hardstyle", "hardcore", "dnb",
    "drum and bass", "drum n bass", "jungle", "garage", "grime", "hip hop",
    "hiphop", "rap", "rnb", "r&b", "pop", "rock", "metal", "punk",
    "reggaeton", "afrobeat", "afro house", "amapiano", "dancehall",
    "orchestral", "soundtrack", "world", "ethnic", "jazz", "funk", "soul",
    "disco", "synthwave", "retrowave", "midtempo", "glitch hop",
    "melodic", "future", "deep", "progressive", "electro", "big room",
    "mainstage", "festival", "tropical", "moombahton", "vocal chop",
];

/// 通用容器名 —— 只是"预设放在这里"的目录，不是包
const GENERIC: &[&str] = &[
    "presets", "preset", "serum presets", "serum preset", "serum2 presets",
    "serum 2 presets", "serum presets folder", "presets folder",
    "serum", "serum2", "serum 2", "serum1", "serum vst", "fxp", "fxb",
    "sylenth", "sylenth1", "sylenth 1", "sylenth presets", "sylenth1 presets",
    "sylenth 1 presets", "sylenth bank", "sylenth1 bank", "sylenth soundbank",
    "sylenth1 soundbank", "lennar digital", "sylenth预设", "sylenth1预设",
    "patches", "patch", "sounds", "sound", "soundbank", "soundbanks",
    "library", "libraries", "content", "files", "file", "misc",
    "miscellaneous", "extra", "extras", "others", "other", "new folder",
    "untitled", "root", "pack", "packs", "kit", "kits",
    "bonus", "bonus presets", "additional", "addons", "addon",
    "预设", "预置", "音色", "音色库", "采样", "预制", "serum预设", "serum 预设",
    "合成器预设", "vst预设", "vst 预设", "其它", "其他",
];

/// 类别名 —— 包内部的分类子目录
const CATEGORY: &[&str] = &[
    "bass", "basses", "sub", "sub bass", "808", "808s", "reese",
    "lead", "leads", "pad", "pads", "pluck", "plucks", "plucked",
    "synth", "synths", "keys", "key", "keyboard", "keyboards",
    "piano", "pianos", "e piano", "ep", "bell", "bells",
    "arp", "arps", "arpeggio", "seq", "seqs", "sequence", "sequences",
    "drum", "drums", "drumkit", "perc", "percussion", "kick", "snare",
    "fx", "fx sounds", "fxs", "sfx", "effects", "effect", "noise",
    "glitch", "riser", "risers", "impact", "impacts",
    "vocal", "vocals", "vox", "voice", "choir",
    "chord", "chords", "stab", "stabs",
    "texture", "textures", "soundscape", "soundscapes", "ambient", "drone",
    "brass", "guitar", "guitars", "organ", "organs",
    "string", "strings", "woodwind", "woodwinds",
    "mallet", "mallets", "orchestral", "orchestra",
    "loop", "loops", "hit", "hits", "instrument", "instruments",
    "template", "templates", "init",
    "贝斯", "低音", "主音", "铺底", "拨弦", "合成器", "键盘", "钢琴",
    "琶音", "序列", "鼓", "鼓组", "音效", "人声", "和弦", "纹理",
    "铜管", "吉他", "风琴", "弦乐", "木管", "击弦", "管弦", "循环", "模板",
    "wav", "wavs", "aiff", "aif", "midi", "midis", "mid", "one shots",
    "oneshots", "one shot", "one-shot", "samples", "sample", "stems",
    "construction kits", "construction kit", "loops & samples",
    "sounds & presets", "demo", "demos", "artwork", "docs", "documentation",
];

/// 去空白 / 零宽字符 / 转小写
pub fn norm(s: &str) -> String {
    s.trim()
        .trim_matches('\u{feff}')
        .trim_matches(|c: char| c.is_whitespace())
        .to_lowercase()
}

/// 切成 token：空白与 `_ - . ( ) [ ] { } & , / +` 都算分隔
pub fn tokens(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| {
            c.is_whitespace()
                || matches!(
                    c,
                    '_' | '-' | '.' | '(' | ')' | '[' | ']' | '{' | '}' | '&' | ',' | '/' | '+'
                )
        })
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

fn in_list(list: &[&str], t: &str) -> bool {
    list.contains(&t)
}

/// 这个名字只是"容器"吗（不该当作包名）
pub fn is_container(seg: &str) -> bool {
    let raw = norm(seg);
    if raw.is_empty() {
        return true;
    }
    let t = tokens(seg);
    if t.is_empty() {
        return true;
    }

    if in_list(GENERIC, &raw) || in_list(CATEGORY, &raw) || in_list(GENRE, &raw) {
        return true;
    }

    // 3 个 token 以内且全部是 曲风/类别/通用词 → 分类文件夹
    if t.len() <= 3
        && t.iter()
            .all(|x| in_list(GENERIC, x) || in_list(CATEGORY, x) || in_list(GENRE, x))
    {
        return true;
    }

    if t.len() == 1 {
        let x = &t[0];
        if in_list(GENERIC, x) || in_list(CATEGORY, x) {
            return true;
        }
        if x.chars().all(|c| c.is_ascii_digit()) {
            return true;
        }
    }

    // 含 xfer / vst / vsti 的一律是容器
    if t.iter().any(|x| x == "xfer" || x == "vst" || x == "vsti") {
        return true;
    }

    // "Serum 1.368" / "Sylenth1 3.067"：首词插件名其余全数字
    if matches!(
        t[0].as_str(),
        "serum" | "serum1" | "serum2" | "sylenth" | "sylenth1"
    ) && t.len() >= 2
        && t[1..].iter().all(|x| x.chars().all(|c| c.is_ascii_digit()))
    {
        return true;
    }

    // 两个 token 且至少一个是类别/通用词：_Leads_Sounds / Sylenth1 Presets
    if t.len() == 2 {
        let hits = t
            .iter()
            .filter(|x| in_list(GENERIC, x) || in_list(CATEGORY, x))
            .count();
        if hits >= 1 {
            return true;
        }
    }

    // 四个及以内全部命中
    if t.len() <= 4 {
        let hits = t
            .iter()
            .filter(|x| in_list(GENERIC, x) || in_list(CATEGORY, x))
            .count();
        if hits == t.len() {
            return true;
        }
    }

    // Kit 01 / Kit_02_(Key_Em)_(85BPM)
    if matches!(t[0].as_str(), "kit" | "kits" | "patch" | "patches")
        && t.len() >= 2
        && t[1].chars().all(|c| c.is_ascii_digit())
    {
        return true;
    }
    // "07 - Serum Presets" 两位数编号前缀
    if t[0].chars().all(|c| c.is_ascii_digit()) && t[0].len() <= 2 && t.len() >= 2 {
        return true;
    }
    // disc / cd / vol / part + 编号
    if matches!(
        t[0].as_str(),
        "disc" | "disk" | "cd" | "vol" | "volume" | "part" | "pt"
    ) && t.len() <= 2
    {
        return true;
    }

    false
}

/// Windows 不允许的字符替换掉
pub fn clean_name(s: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if (c as u32) < 0x20 => '_',
            c => c,
        })
        .collect();
    let t = t.trim().trim_end_matches('.').to_string();
    if t.is_empty() {
        "Unknown".to_string()
    } else if t.chars().count() > 120 {
        t.chars().take(120).collect()
    } else {
        t
    }
}

/// 从相对目录分量推断包名（rel_dirs 不含文件名）
///
/// 规则（从文件所在目录往上走，最多 8 层）：
///   a) `X (Serum Presets)` 且 `X` 恰好等于父目录名 → 只是个括号后缀，继续往上
///   b) 老规则：纯容器名（Presets / Kits / _Leads_Sounds / 07 - Serum Presets …）→ 继续往上
///   c) 新规则：只是「厂牌 + 结构词」（如 `Brighter Days - Presets`），且父目录以同一厂牌开头
///      → 说明这是产品内部的子目录，产品本身在上一层
///   d) 其余情况即包名
pub fn infer_pack(rel_dirs: &[String], fallback: &str, brand_norm: &str) -> String {
    if rel_dirs.is_empty() {
        return clean_name(fallback);
    }
    let mut skipped = 0usize;
    for i in (0..rel_dirs.len()).rev() {
        if skipped >= 8 {
            break;
        }
        let seg = &rel_dirs[i];
        let parent: Option<&String> = if i > 0 { Some(&rel_dirs[i - 1]) } else { None };

        // a) 括号后缀只是描述内容类型
        if let Some(base) = strip_struct_paren(seg) {
            if let Some(p) = parent {
                if norm(&base) == norm(p) {
                    skipped += 1;
                    continue;
                }
            }
        }

        // b) 纯容器
        if is_container(seg) {
            skipped += 1;
            continue;
        }

        // c) 厂牌 + 结构词，且上一层是真正的产品目录
        //    例：Brighter Days - Presets / Clouds - Serum Soundbank / Horizons (Serum Presets)
        if crate::brand::is_brand_plus_struct(seg, brand_norm) {
            if let Some(p) = parent {
                if !is_container(p) && norm(p) != norm(seg) {
                    skipped += 1;
                    continue;
                }
            }
        }

        return clean_name(seg);
    }
    clean_name(&rel_dirs[rel_dirs.len() - 1])
}

/// 去掉结尾的「结构词括号」，如 `X (Serum Presets)` / `Y (WAV,Serum)` → 主体
fn strip_struct_paren(name: &str) -> Option<String> {
    let t = name.trim_end();
    let (open, close) = if t.ends_with(')') {
        ('(', ')')
    } else if t.ends_with(']') {
        ('[', ']')
    } else {
        return None;
    };
    let _ = close;
    let idx = t.rfind(open)?;
    let inner = &t[idx + 1..t.len() - 1];
    let its = tokens(inner);
    if its.is_empty() {
        return None;
    }
    if !its.iter().all(|x| crate::brand::is_struct_word(x)) {
        return None;
    }
    let base = t[..idx].trim();
    if base.is_empty() {
        None
    } else {
        Some(base.to_string())
    }
}

/// 老规则下第一个非容器的目录名 —— 用来先猜一个厂牌
pub fn provisional_name(rel_dirs: &[String], fallback: &str) -> String {
    if rel_dirs.is_empty() {
        return fallback.to_string();
    }
    let mut skipped = 0usize;
    for i in (0..rel_dirs.len()).rev() {
        if skipped >= 8 {
            break;
        }
        let seg = &rel_dirs[i];
        if is_container(seg) {
            skipped += 1;
            continue;
        }
        return seg.clone();
    }
    rel_dirs[rel_dirs.len() - 1].clone()
}