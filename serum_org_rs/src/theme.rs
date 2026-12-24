//! gpui-kit 风格主题 token（UI 无关常量层）—— 浅色 / 暗色双主题。
//!
//! 数值逐项对齐 gpui-kit `crates/base/src/theme_tokens.rs`：
//! - 浅色：白底 `hsla(0,0,1,1)`、近黑字 `hsla(0,0,0.039,1)`；
//! - 暗色：`ColorTokens::dark()`（近黑底 0.039 / 近白字 0.98 / primary 反相）。
//! 字阶 12/14/16/18/20、间距 2/4/8/12/16/24/32、圆角 0/3/6/8/12/9999 两主题共用。
//!
//! 颜色用 u8 key 索引（`color::X`），`rgba(key)` 按当前明暗状态取值——
//! GPUI bin 侧的 `h(theme::color::X)` 调用点因此不用关心主题。
//! 明暗状态跟随系统窗口外观（`WindowAppearance`），由 GPUI 层写入。

/// HSLA 颜色（h/s/l ∈ [0,1]，a ∈ [0,1]）
pub type Rgba = (f32, f32, f32, f32);

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

static DARK: AtomicBool = AtomicBool::new(false);

/// 用户主题偏好：跟随系统 / 浅色 / 暗黑
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemePreference {
    pub fn label(self) -> &'static str {
        match self {
            ThemePreference::System => "跟随系统",
            ThemePreference::Light => "浅色",
            ThemePreference::Dark => "暗黑",
        }
    }

    pub fn resolve_dark(self, system_dark: bool) -> bool {
        match self {
            ThemePreference::System => system_dark,
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
        }
    }
}

/// 当前是否暗色主题
pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// 设置明暗主题（GPUI 层在窗口外观变化时调用）
pub fn set_dark(dark: bool) {
    DARK.store(dark, Ordering::Relaxed);
}

// ---------------------------------------------------------------- 颜色 key
pub mod color {
    // 语义 token（对齐 gpui-kit ColorTokens 字段序）
    pub const BACKGROUND: u8 = 0;
    pub const FOREGROUND: u8 = 1;
    pub const SURFACE: u8 = 2;
    pub const SURFACE_FOREGROUND: u8 = 3;
    pub const PRIMARY: u8 = 4;
    pub const PRIMARY_FOREGROUND: u8 = 5;
    pub const SECONDARY: u8 = 6;
    pub const SECONDARY_FOREGROUND: u8 = 7;
    pub const MUTED: u8 = 8;
    pub const MUTED_FOREGROUND: u8 = 9;
    pub const ACCENT: u8 = 10;
    pub const ACCENT_FOREGROUND: u8 = 11;
    pub const DESTRUCTIVE: u8 = 12;
    pub const DESTRUCTIVE_FOREGROUND: u8 = 13;
    pub const BORDER: u8 = 14;
    pub const INPUT: u8 = 15;
    pub const RING: u8 = 16;
    pub const SELECTION: u8 = 17;
    // 状态语义色（对两主题底色均 ≥4.5:1）
    pub const OK: u8 = 18;
    pub const WARN: u8 = 19;
    pub const ERR: u8 = 20;
    // 表格/装饰强调色（浅色对齐原 v1 常量，暗色提亮）
    pub const ACCENT_BLUE: u8 = 21;
    pub const ACCENT_AMBER: u8 = 22;
    pub const ACCENT_GREEN: u8 = 23;
    pub const SEL_BG: u8 = 24;
    pub const HOVER_BG: u8 = 25;
}

/// 取当前主题下的颜色
pub fn rgba(key: u8) -> Rgba {
    if is_dark() {
        dark(key)
    } else {
        light(key)
    }
}

/// 浅色板（gpui-kit ColorTokens::light + 原 v1 语义色）
pub fn light(key: u8) -> Rgba {
    match key {
        color::BACKGROUND => (0., 0., 1., 1.),
        color::FOREGROUND => (0., 0., 0.039, 1.),
        color::SURFACE => (0., 0., 1., 1.),
        color::SURFACE_FOREGROUND => (0., 0., 0.039, 1.),
        color::PRIMARY => (0., 0., 0.09, 1.),
        color::PRIMARY_FOREGROUND => (0., 0., 0.98, 1.),
        color::SECONDARY => (0., 0., 0.898, 1.),
        color::SECONDARY_FOREGROUND => (0., 0., 0.09, 1.),
        color::MUTED => (0., 0., 0.961, 1.),
        color::MUTED_FOREGROUND => (0., 0., 0.451, 1.),
        color::ACCENT => (0., 0., 0.961, 1.),
        color::ACCENT_FOREGROUND => (0., 0., 0.09, 1.),
        color::DESTRUCTIVE => (0., 0.842, 0.602, 1.),
        color::DESTRUCTIVE_FOREGROUND => (0., 0., 0.98, 1.),
        color::BORDER => (0., 0., 0.898, 1.),
        color::INPUT => (0., 0., 0.898, 1.),
        color::RING => (0., 0., 0.639, 1.),
        color::SELECTION => (0.592, 0.965, 0.661, 0.3),
        color::OK => (0.35, 0.72, 0.28, 1.),
        color::WARN => (0.08, 0.52, 0.85, 1.),
        color::ERR => (0., 0.842, 0.602, 1.),
        color::ACCENT_BLUE => (0.58, 0.72, 0.32, 1.),
        color::ACCENT_AMBER => (0.10, 0.80, 0.30, 1.),
        color::ACCENT_GREEN => (0.35, 0.62, 0.26, 1.),
        color::SEL_BG => (0.592, 0.965, 0.661, 0.22),
        color::HOVER_BG => (0., 0., 0.961, 1.),
        _ => (0., 0., 0., 0.),
    }
}

/// 暗色板（gpui-kit ColorTokens::dark + 提亮的装饰色）
pub fn dark(key: u8) -> Rgba {
    match key {
        color::BACKGROUND => (0., 0., 0.039, 1.),
        color::FOREGROUND => (0., 0., 0.98, 1.),
        color::SURFACE => (0., 0., 0.039, 1.),
        color::SURFACE_FOREGROUND => (0., 0., 0.98, 1.),
        // gpui-kit 暗色 primary 反相：近白底 + 近黑字
        color::PRIMARY => (0., 0., 0.98, 1.),
        color::PRIMARY_FOREGROUND => (0., 0., 0.09, 1.),
        color::SECONDARY => (0., 0., 0.149, 1.),
        color::SECONDARY_FOREGROUND => (0., 0., 0.98, 1.),
        color::MUTED => (0., 0., 0.149, 1.),
        color::MUTED_FOREGROUND => (0., 0., 0.639, 1.),
        color::ACCENT => (0., 0., 0.149, 1.),
        color::ACCENT_FOREGROUND => (0., 0., 0.98, 1.),
        color::DESTRUCTIVE => (0., 0.906, 0.708, 1.),
        color::DESTRUCTIVE_FOREGROUND => (0., 0.722, 0.506, 1.),
        color::BORDER => (0., 0., 0.149, 1.),
        color::INPUT => (0., 0., 47. / 255., 1.),
        color::RING => (0., 0., 0.451, 1.),
        // gpui-kit dark selection = rgb(0x1d4ed8).alpha(0.3) → HSLA ≈ (0.623, 0.763, 0.480, 0.3)
        color::SELECTION => (0.623, 0.763, 0.480, 0.3),
        color::OK => (0.35, 0.72, 0.42, 1.),
        color::WARN => (0.55, 0.65, 0.95, 1.),
        color::ERR => (0., 0.906, 0.708, 1.),
        color::ACCENT_BLUE => (0.58, 0.72, 0.55, 1.),
        color::ACCENT_AMBER => (0.12, 0.80, 0.55, 1.),
        color::ACCENT_GREEN => (0.35, 0.68, 0.45, 1.),
        color::SEL_BG => (0.623, 0.763, 0.480, 0.22),
        color::HOVER_BG => (0., 0., 0.149, 1.),
        _ => (0., 0., 0., 0.),
    }
}

// ---------------------------------------------------------------- 字阶
/// 单个字阶：(size, line_height) 单位 px（逻辑像素）
pub type TypeScale = (f32, f32);

pub mod type_scale {
    use super::TypeScale;

    pub const XS: TypeScale = (12., 16.);
    pub const SM: TypeScale = (14., 20.);
    pub const MD: TypeScale = (16., 24.);
    pub const LG: TypeScale = (18., 28.);
    pub const XL: TypeScale = (20., 28.);
    /// 等宽（数字列/类型列）
    pub const MONO_MD: TypeScale = (13., 20.);
}

// ---------------------------------------------------------------- 间距
pub mod space {
    pub const XXS: f32 = 2.;
    pub const XS: f32 = 4.;
    pub const SM: f32 = 8.;
    pub const MD: f32 = 12.;
    pub const LG: f32 = 16.;
    pub const XL: f32 = 24.;
    pub const XXL: f32 = 32.;
}

// ---------------------------------------------------------------- 圆角
pub mod radius {
    pub const NONE: f32 = 0.;
    pub const SM: f32 = 3.;
    pub const MD: f32 = 6.;
    pub const LG: f32 = 8.;
    pub const XL: f32 = 12.;
    pub const FULL: f32 = 9999.;
}

// ---------------------------------------------------------------- 字体
/// 中文字体加载链（与 egui 版一致：优先雅黑 Bold），Windows 路径
pub const FONT_CHAIN: &[&str] = &[
    r"C:\Windows\Fonts\msyhbd.ttc",
    r"C:\Windows\Fonts\Dengb.ttf",
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\Deng.ttf",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\simsun.ttc",
];
/// GPUI 字体族名（Windows 显式族名；.SystemUIFont 由 gpui 解析到系统 UI 字体）
pub const FONT_FAMILY: &str = ".SystemUIFont";
pub const MONO_FAMILY: &str = "Consolas";

// ---------------------------------------------------------------- WCAG
/// WCAG 相对亮度（输入 srgb 0..1）
fn luminance(rgb: (f32, f32, f32)) -> f32 {
    let f = |c: f32| {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(rgb.0) + 0.7152 * f(rgb.1) + 0.0722 * f(rgb.2)
}

/// HSLA(0,0,l,1) 灰阶 → srgb
fn gray_to_rgb(l: f32) -> (f32, f32, f32) {
    (l, l, l)
}

fn contrast_l(fg_l: f32, bg_l: f32) -> f32 {
    let fg = luminance(gray_to_rgb(fg_l));
    let bg = luminance(gray_to_rgb(bg_l));
    let (a, b) = (fg.max(bg), fg.min(bg));
    (a + 0.05) / (b + 0.05)
}

/// 主文字/背景 亮度比（浅色板）
pub fn contrast_fg_bg() -> f32 {
    contrast_l(light(color::FOREGROUND).2, light(color::BACKGROUND).2)
}

/// 次级文字/背景 亮度比（浅色板）
pub fn contrast_muted_bg() -> f32 {
    contrast_l(light(color::MUTED_FOREGROUND).2, light(color::BACKGROUND).2)
}

/// 主文字/背景 亮度比（暗色板）
pub fn contrast_fg_bg_dark() -> f32 {
    contrast_l(dark(color::FOREGROUND).2, dark(color::BACKGROUND).2)
}

/// 次级文字/背景 亮度比（暗色板）
pub fn contrast_muted_bg_dark() -> f32 {
    contrast_l(dark(color::MUTED_FOREGROUND).2, dark(color::BACKGROUND).2)
}
