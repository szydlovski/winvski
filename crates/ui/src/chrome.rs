//! Window chrome shared by every app: the title bar and the bottom bar.

use crate::*;
use gpui::{
    AnyElement, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, Stateful, StatefulInteractiveElement,
    Styled, WindowControlArea, div, prelude::FluentBuilder, px,
};

/// Title bar height.
pub const TITLE_H: f32 = 40.;
/// Bottom (status) bar height.
pub const STATUS_H: f32 = 28.;

/// The window's root: the title bar, then `body`, which fills the rest.
///
/// The title bar must stay **outside** any element that tracks focus or handles mouse-down. On
/// Windows, GPUI first hands a press on the title bar to the app as a mouse-down; if anything
/// handles it (and `track_focus` does, by focusing on mouse-down), GPUI skips the window action, so
/// the window can't be dragged, minimized, maximized or closed. Put `track_focus`, `on_key_down`
/// and root mouse handlers on `body`, never on this root.
pub fn window(title_bar: impl IntoElement, body: impl IntoElement) -> Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .overflow_hidden()
        .bg(color(BG))
        .font_family(font())
        .text_color(color(TEXT))
        .child(title_bar)
        .child(body)
}

/// The 40px title bar: mark, name and version on the left (the drag area), then any `extra`
/// element (such as [`not_admin`]), then the window buttons. Fixed-size windows pass
/// `maximizable: false` and get no maximize button.
pub fn title_bar(tool: Tool, version: &'static str, maximizable: bool, extra: Option<AnyElement>) -> Div {
    div()
        .flex()
        .flex_none()
        .h(px(TITLE_H))
        .items_center()
        .border_b_1()
        .border_color(color(LINE))
        .child(
            div()
                .id("drag")
                .flex()
                .flex_1()
                .h_full()
                .items_center()
                .gap(px(10.))
                .pl(px(16.))
                .window_control_area(WindowControlArea::Drag)
                .child(mark(tool, 16.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(tool.name()))
                .child(div().font_family(MONO).text_size(px(11.)).text_color(color(DIM)).child(version)),
        )
        .children(extra)
        .child(window_button("min", glyph::MINIMIZE, WindowControlArea::Min))
        .when(maximizable, |d| d.child(window_button("max", glyph::MAXIMIZE, WindowControlArea::Max)))
        .child(window_button("close", glyph::CLOSE, WindowControlArea::Close))
}

fn window_button(id: &'static str, icon: &'static str, area: WindowControlArea) -> impl IntoElement {
    let close = matches!(area, WindowControlArea::Close);
    div()
        .id(id)
        .w(px(46.))
        .h_full()
        .flex()
        .items_center()
        .justify_center()
        .font_family(ICONS)
        .text_size(px(10.))
        .text_color(color(DIM))
        .window_control_area(area)
        .hover(move |s| {
            if close {
                s.bg(color(0xE81123)).text_color(color(WHITE))
            } else {
                s.bg(color(RAISED)).text_color(color(TEXT))
            }
        })
        .child(icon)
}

/// "Not admin · Restart as admin", for the title bar of an app that works better elevated. Attach
/// the click handler (usually [`winvski_sys::relaunch_as_admin`] then quit).
/// `compact` drops the action from the label (it stays in the tooltip) for narrow windows.
pub fn not_admin(compact: bool) -> Stateful<Div> {
    let label = if compact { "Not admin" } else { "Not admin · Restart as admin" };
    div()
        .id("not-admin")
        .flex()
        .items_center()
        .gap(px(6.))
        .h_full()
        .px(px(12.))
        .text_size(px(11.5))
        .text_color(alpha(WARN, 0.85))
        .cursor_pointer()
        .hover(|s| s.text_color(color(WARN)))
        .tooltip(crate::tip("Restart as admin, to see and act on every process and file"))
        .child(div().font_family(ICONS).text_size(px(11.)).child(glyph::SHIELD))
        .child(label)
}

/// The 28px bottom bar: one line of mono text, coloured by `tone`. Apps whose bottom holds a
/// primary action use [`action_bar`] instead.
pub fn status_bar(text: impl Into<gpui::SharedString>, tone: Tone) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .h(px(STATUS_H))
        .px(px(16.))
        .border_t_1()
        .border_color(color(LINE))
        .font_family(MONO)
        .text_size(px(11.))
        .text_color(color(tone.color()))
        .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text.into()))
}

/// A 56px bottom bar for an app whose main action lives at the bottom (depsterminator's Delete).
/// It replaces the status bar and shows flash messages in its left side.
pub fn action_bar() -> Div {
    div().flex_none().flex().items_center().gap(px(16.)).h(px(56.)).px(px(20.)).border_t_1().border_color(color(LINE))
}

/// What a message means, and so its colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tone {
    #[default]
    Muted,
    Dim,
    Ok,
    Warn,
    Danger,
}

impl Tone {
    pub fn color(self) -> u32 {
        match self {
            Tone::Muted => MUTED,
            Tone::Dim => DIM,
            Tone::Ok => OK,
            Tone::Warn => WARN,
            Tone::Danger => DANGER,
        }
    }
}
