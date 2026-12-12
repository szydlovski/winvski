//! The winvski design system for GPUI.
//!
//! Every app shares these tokens and parts; what sets an app apart is its [`Tool`] (mark shape and
//! gradient) and its own layout. The rules, briefly:
//!
//! - Near-black, neutral UI. The app's gradient appears only in its mark, progress and focus.
//! - Two lines per window: under the title bar and above the bottom bar. Everything between is
//!   separated by space.
//! - Status colours ([`DANGER`], [`WARN`], [`OK`]) carry meaning only.
//! - Sentence case everywhere. Anything destructive arms first ([`Arm`]).
//! - Messages go to the bottom bar ([`Flash`]); shortcuts go in tooltips ([`tip`]).

mod chrome;
mod controls;
mod mark;
mod state;

pub use chrome::*;
pub use controls::*;
pub use mark::*;
pub use state::*;

use gpui::{App, Background, Hsla, SharedString, linear_color_stop, linear_gradient, rgb};
use std::sync::OnceLock;

// -- Tokens -------------------------------------------------------------------------------------

pub const BG: u32 = 0x0A0A0A;
pub const SURFACE: u32 = 0x111111;
/// Hovered or selected rows and tiles.
pub const RAISED: u32 = 0x161616;
pub const RAISED_HOVER: u32 = 0x1C1C1C;
pub const LINE: u32 = 0x232323;
pub const LINE_STRONG: u32 = 0x3A3A3A;
pub const TEXT: u32 = 0xEDEDED;
pub const TEXT_SOFT: u32 = 0xB5B5B5;
pub const MUTED: u32 = 0x8F8F8F;
/// Hints and tertiary text; 4.5:1 on [`BG`] at 11px.
pub const DIM: u32 = 0x6E6E6E;
/// Placeholder text in large fields: barely there on BG.
pub const GHOST: u32 = 0x262626;
/// App tiles (the dark square behind a mark), at rest and selected or hovered.
pub const TILE: u32 = 0x141414;
pub const TILE_RAISED: u32 = 0x1C1C1C;
pub const DANGER: u32 = 0xF2555A;
pub const WARN: u32 = 0xF5A524;
pub const OK: u32 = 0x22C55E;
pub const WHITE: u32 = 0xFFFFFF;

pub const MONO: &str = "Cascadia Mono";
pub const ICONS: &str = "Segoe Fluent Icons";

/// How long an armed destructive button waits for its second click.
pub const ARM_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(4);

/// Segoe Fluent Icons code points used across the apps.
pub mod glyph {
    pub const MINIMIZE: &str = "\u{E921}";
    pub const MAXIMIZE: &str = "\u{E922}";
    pub const CLOSE: &str = "\u{E8BB}";
    pub const SHIELD: &str = "\u{EA18}";
    pub const SEARCH: &str = "\u{E721}";
    pub const CHECK: &str = "\u{E73E}";
    pub const LOCK: &str = "\u{E72E}";
    pub const UP: &str = "\u{E74A}";
    pub const FOLDER_OPEN: &str = "\u{E838}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const DISMISS: &str = "\u{E894}";
    pub const BLOCK: &str = "\u{E733}";
    pub const WARNING: &str = "\u{E7BA}";
}

pub fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

pub fn alpha(hex: u32, a: f32) -> Hsla {
    Hsla { a, ..color(hex) }
}

/// Mix two colours in sRGB space, `t` in 0..=1.
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let ch = |c: u32, s: u32| ((c >> s) & 0xFF) as f32;
    let m = |s: u32| (ch(a, s) + (ch(b, s) - ch(a, s)) * t.clamp(0., 1.)).round() as u32;
    (m(16) << 16) | (m(8) << 8) | m(0)
}

/// A two-stop linear gradient. `angle` follows CSS: 90 runs left to right.
pub fn gradient(angle: f32, from: u32, to: u32) -> Background {
    linear_gradient(angle, linear_color_stop(color(from), 0.), linear_color_stop(color(to), 1.))
}

// -- Font -----------------------------------------------------------------------------------------

static UI_FONT: OnceLock<SharedString> = OnceLock::new();

/// Pick the UI font once at startup: Inter when installed, Segoe UI otherwise. Call before opening
/// the window; set `.font_family(ui::font())` on each window's root.
pub fn init(cx: &App) {
    let installed = cx.text_system().all_font_names();
    let name = if installed.iter().any(|f| f == "Inter") { "Inter" } else { "Segoe UI" };
    let _ = UI_FONT.set(name.into());
}

pub fn font() -> SharedString {
    UI_FONT.get().cloned().unwrap_or_else(|| "Segoe UI".into())
}

// -- Tools ----------------------------------------------------------------------------------------

/// The four winvski apps. Each has its own mark shape and gradient.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Rustree,
    Portkilla,
    Depsterminator,
    Winvski,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Rustree => "rustree",
            Tool::Portkilla => "portkilla",
            Tool::Depsterminator => "depsterminator",
            Tool::Winvski => "winvski",
        }
    }

    /// The app's gradient, start and end. winvski's own UI stays white; its mark uses its siblings'.
    pub fn gradient(self) -> (u32, u32) {
        match self {
            Tool::Rustree => (0x635BFF, 0x00D4FF),
            Tool::Portkilla => (0x22D3EE, 0xF472B6),
            Tool::Depsterminator => (0xFF7A1A, 0xFFC247),
            Tool::Winvski => (0xEDEDED, 0x8F8F8F),
        }
    }

    /// The single colour used where a gradient doesn't fit (a caret, a 1px focus ring).
    pub fn accent(self) -> u32 {
        self.gradient().0
    }

    pub fn from_name(name: &str) -> Option<Tool> {
        [Tool::Rustree, Tool::Portkilla, Tool::Depsterminator, Tool::Winvski].into_iter().find(|t| t.name() == name)
    }
}
