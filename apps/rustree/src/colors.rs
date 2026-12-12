//! Data colours: one flat colour per file type, used by the treemap.

use winvski_ui as ui;

/// Treemap colour for a file, by extension category.
pub fn file_color(name: &str) -> u32 {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => 0x7C5CFF,
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "raw" | "cr2" | "nef" | "arw" | "heic"
        | "psd" | "svg" => 0x00B8D9,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => 0xFF5CAA,
        "zip" | "rar" | "7z" | "gz" | "tar" | "xz" | "zst" | "iso" | "cab" | "msi" | "img" | "vhd" | "vhdx"
        | "vmdk" | "wim" => 0xF5A524,
        "exe" | "dll" | "sys" | "so" | "dylib" | "lib" | "a" | "o" | "obj" | "pdb" | "rlib" | "node" => ui::DANGER,
        "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "c" | "h" | "cpp" | "hpp" | "cs" | "go" | "java" | "json"
        | "toml" | "yaml" | "yml" | "html" | "css" | "md" => 0x22C55E,
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "epub" => 0x3B82F6,
        "pak" | "bundle" | "assets" | "upk" | "uasset" | "vpk" | "bin" | "dat" | "db" | "sqlite" | "log" | "etl"
        | "tmp" | "cache" => 0x8B9AAE,
        _ => 0x5B6472,
    }
}
