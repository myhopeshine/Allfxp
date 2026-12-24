//! 持久化增量扫描缓存：记录 path -> (size, mtime_100ns, kind)
//!
//! 下次扫描同一根目录时，如果文件的大小和修改时间均未变化，则直接复用缓存的 Kind，
//! 彻底免去机械硬盘上上万次随机 `File::open` + 32 字节读取。

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{BufReader, BufWriter};
use std::path::PathBuf;

use crate::types::Kind;

/// 规则版本号：分类/类型识别规则变更时递增，自动使旧缓存失效
pub const CACHE_VERSION: u32 = 2;

#[derive(Serialize, Deserialize, Clone, Copy, Debug)]
pub struct CachedEntry {
    pub size: u64,
    pub mtime: u64,
    pub kind: Kind,
}

#[derive(Serialize, Deserialize, Default)]
pub struct ScanCache {
    pub version: u32,
    pub entries: HashMap<String, CachedEntry>,
}

impl ScanCache {
    pub fn default_path() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("serum-org-scan-cache.json")))
    }

    pub fn load() -> Self {
        let Some(p) = Self::default_path() else {
            return Self {
                version: CACHE_VERSION,
                entries: HashMap::new(),
            };
        };
        let Ok(f) = fs::File::open(p) else {
            return Self {
                version: CACHE_VERSION,
                entries: HashMap::new(),
            };
        };
        let reader = BufReader::new(f);
        match serde_json::from_reader::<_, ScanCache>(reader) {
            Ok(c) if c.version == CACHE_VERSION => c,
            _ => Self {
                version: CACHE_VERSION,
                entries: HashMap::new(),
            },
        }
    }

    pub fn save(&self) {
        let Some(p) = Self::default_path() else {
            return;
        };
        if let Ok(f) = fs::File::create(&p) {
            let writer = BufWriter::new(f);
            let _ = serde_json::to_writer(writer, self);
        }
    }

    pub fn clear_file() -> bool {
        match Self::default_path() {
            Some(p) if p.exists() => fs::remove_file(p).is_ok(),
            _ => true,
        }
    }

    pub fn lookup(&self, path: &str, size: u64, mtime: u64) -> Option<Kind> {
        if mtime == 0 {
            return None;
        }
        self.entries
            .get(path)
            .filter(|e| e.size == size && e.mtime == mtime)
            .map(|e| e.kind)
    }
}
