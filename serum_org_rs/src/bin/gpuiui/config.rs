//! 本地 UI 配置持久化（exe 同目录 serum-org-config.json）

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

use serum_org::state::AppModel;
use serum_org::theme::ThemePreference;

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct UiConfig {
    pub theme: ThemePreference,
    pub roots: Vec<String>,
    pub out: String,
    pub mode: String,
    pub conflict: String,
    pub include_other: bool,
    pub show_dups: bool,
    pub dedupe_global: bool,
    pub dry_run: bool,
}

impl UiConfig {
    fn path() -> Option<PathBuf> {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("serum-org-config.json")))
    }

    pub fn load_into(model: &mut AppModel) {
        let Some(p) = Self::path() else { return };
        let Ok(raw) = fs::read_to_string(p) else { return };
        let Ok(cfg) = serde_json::from_str::<UiConfig>(&raw) else { return };
        model.theme_pref = cfg.theme;
        if !cfg.roots.is_empty() {
            model.roots = cfg.roots;
        }
        if !cfg.out.trim().is_empty() {
            model.out = cfg.out;
        }
        if !cfg.mode.is_empty() {
            model.mode = cfg.mode;
        }
        if !cfg.conflict.is_empty() {
            model.conflict = cfg.conflict;
        }
        model.include_other = cfg.include_other;
        model.show_dups = cfg.show_dups;
        model.dedupe_global = cfg.dedupe_global;
        model.dry_run = cfg.dry_run;
    }

    pub fn save_from(model: &AppModel) {
        let Some(p) = Self::path() else { return };
        let cfg = UiConfig {
            theme: model.theme_pref,
            roots: model.roots.clone(),
            out: model.out.clone(),
            mode: model.mode.clone(),
            conflict: model.conflict.clone(),
            include_other: model.include_other,
            show_dups: model.show_dups,
            dedupe_global: model.dedupe_global,
            dry_run: model.dry_run,
        };
        if let Ok(json) = serde_json::to_string_pretty(&cfg) {
            let _ = fs::write(p, json);
        }
    }
}
