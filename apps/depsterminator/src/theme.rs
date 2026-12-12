//! Colors, fonts and icon glyphs.

use gpui::{Background, Hsla, linear_color_stop, linear_gradient, rgb};

pub const BG: u32 = 0x0A0A0A;
pub const SURFACE: u32 = 0x111111;
pub const SURFACE_HOVER: u32 = 0x1A1A1A;
pub const BORDER: u32 = 0x232323;
pub const BORDER_HOVER: u32 = 0x3A3A3A;
pub const TEXT: u32 = 0xEDEDED;
pub const TEXT_SOFT: u32 = 0xB5B5B5;
pub const MUTED: u32 = 0x8F8F8F;
pub const DIM: u32 = 0x5A5A5A;
pub const ACCENT: u32 = 0x635BFF;
pub const ACCENT_2: u32 = 0x00D4FF;
pub const DANGER: u32 = 0xF2555A;
pub const WARN: u32 = 0xF5A524;
pub const OK: u32 = 0x22C55E;
pub const WHITE: u32 = 0xFFFFFF;

pub const MONO: &str = "Cascadia Mono";
pub const ICONS: &str = "Segoe Fluent Icons";

/// Segoe Fluent Icons code points.
pub mod glyph {
    pub const MINIMIZE: &str = "\u{E921}";
    pub const MAXIMIZE: &str = "\u{E922}";
    pub const CLOSE: &str = "\u{E8BB}";
    pub const SCAN: &str = "\u{E72A}";
    pub const FOLDER_OPEN: &str = "\u{E838}";
    pub const CHECK: &str = "\u{E73E}";
    pub const SEARCH: &str = "\u{E721}";
    pub const SORT_DOWN: &str = "\u{E70D}";
    pub const SORT_UP: &str = "\u{E70E}";
    pub const DELETE: &str = "\u{E74D}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const LOCK: &str = "\u{E72E}";
    pub const BLOCK: &str = "\u{E733}";
}

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn alpha(hex: u32, a: f32) -> Hsla {
    Hsla { a, ..color(hex) }
}

pub fn accent_gradient(angle: f32) -> Background {
    linear_gradient(angle, linear_color_stop(color(ACCENT), 0.), linear_color_stop(color(ACCENT_2), 1.))
}

/// Inter when installed, Segoe UI otherwise.
pub fn ui_font(installed: &[String]) -> &'static str {
    if installed.iter().any(|f| f == "Inter") { "Inter" } else { "Segoe UI" }
}

/// Pill color for a dependency kind, by ecosystem.
pub fn kind_color(kind: &str) -> u32 {
    match kind {
        "Node" | "Bower" | "Next.js" | "Nuxt" | "SvelteKit" | "Angular" | "Turborepo" | "Parcel" | "Expo" => 0x22C55E,
        "Rust" => 0xF0743E,
        "Maven" | "Gradle" => 0xE76F51,
        ".NET" => 0x8B5CF6,
        k if k.starts_with("Python") => 0x3B82F6,
        _ => 0x8B9AAE,
    }
}
