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
pub const WHITE: u32 = 0xFFFFFF;
pub const BLACK: u32 = 0x000000;

pub const MONO: &str = "Cascadia Mono";
pub const ICONS: &str = "Segoe Fluent Icons";

/// Segoe Fluent Icons code points.
pub mod glyph {
    pub const MINIMIZE: &str = "\u{E921}";
    pub const MAXIMIZE: &str = "\u{E922}";
    pub const CLOSE: &str = "\u{E8BB}";
    pub const SCAN: &str = "\u{E72A}";
    pub const UP: &str = "\u{E74A}";
    pub const FOLDER_OPEN: &str = "\u{E838}";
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

/// Treemap/list color for a file, by extension category.
pub fn file_color(name: &str) -> u32 {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => 0x7C5CFF,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "raw" | "cr2" | "nef" | "arw" | "heic"
        | "psd" | "svg" => 0x00B8D9,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => 0xFF5CAA,
        "zip" | "rar" | "7z" | "gz" | "tar" | "xz" | "zst" | "iso" | "cab" | "msi" | "img" | "vhd" | "vhdx"
        | "vmdk" | "wim" => 0xF5A524,
        "exe" | "dll" | "sys" | "so" | "dylib" | "lib" | "a" | "o" | "obj" | "pdb" | "rlib" | "node" => DANGER,
        "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "c" | "h" | "cpp" | "hpp" | "cs" | "go" | "java" | "json"
        | "toml" | "yaml" | "yml" | "html" | "css" | "md" => 0x22C55E,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "epub" => 0x3B82F6,
        "pak" | "bundle" | "assets" | "upk" | "uasset" | "vpk" | "bin" | "dat" | "db" | "sqlite" | "log" | "etl"
        | "tmp" | "cache" => 0x8B9AAE,
        _ => 0x5B6472,
    }
}
