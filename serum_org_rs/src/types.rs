//! 基础类型

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Serum1,
    Serum2,
    Sylenth1,
    Other,
}

impl Kind {
    /// 输出目录名
    pub fn dir(self) -> &'static str {
        match self {
            Kind::Serum1 => "Serum 1",
            Kind::Serum2 => "Serum 2",
            Kind::Sylenth1 => "Sylenth1",
            Kind::Other => "Other",
        }
    }
    /// 短标签
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Serum1 => "S1",
            Kind::Serum2 => "S2",
            Kind::Sylenth1 => "SY1",
            Kind::Other => "OT",
        }
    }
    /// 中文显示名
    pub fn cn(self) -> &'static str {
        match self {
            Kind::Serum1 => "Serum 1",
            Kind::Serum2 => "Serum 2",
            Kind::Sylenth1 => "Sylenth1",
            Kind::Other => "其他",
        }
    }
}

/// 一条预设记录
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Rec {
    pub path: String,
    pub kind: Kind,
    /// 厂牌（供应商）
    pub brand: String,
    /// 包名（采样包文件夹名）
    pub pack: String,
    /// 预设名（不含扩展名）
    pub name: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dup_of: Option<String>,
}

impl Rec {
    /// 该记录在指定分组模式下的目标子目录
    pub fn group_key(&self, mode: &str) -> String {
        match mode {
            "brand" => self.brand.clone(),
            "brand-pack" => format!("{}\\{}", self.brand, self.pack),
            "pack" => self.pack.clone(),
            "kind" => self.kind.dir().to_string(),
            "kind-brand" => format!("{}\\{}", self.kind.dir(), self.brand),
            _ => format!("{}\\{}", self.kind.dir(), self.pack),
        }
    }
}

/// 人类可读大小
pub fn human(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0usize;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", n)
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}

/// 截断显示
pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{}…", t)
    }
}