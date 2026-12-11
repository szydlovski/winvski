//! Title bar, drive picker, scan button and the stats strip.

use super::Rustree;
use crate::drives::Drive;
use crate::format;
use crate::scan::Method;
use crate::theme::*;
use gpui::{ClickEvent, Context, Div, FontWeight, Stateful, WindowControlArea, div, prelude::*, px, relative};
use std::sync::atomic::Ordering::Relaxed;

impl Rustree {
    pub(super) fn title_bar(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .h(px(40.))
            .items_center()
            .border_b_1()
            .border_color(color(BORDER))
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
                    .child(logo())
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("rustree"))
                    .child(
                        div()
                            .text_size(px(11.))
                            .px(px(6.))
                            .py(px(1.))
                            .rounded_full()
                            .border_1()
                            .border_color(color(BORDER))
                            .text_color(color(MUTED))
                            .child(concat!("v", env!("CARGO_PKG_VERSION"))),
                    ),
            )
            .child(window_button("min", glyph::MINIMIZE, WindowControlArea::Min))
            .child(window_button("max", glyph::MAXIMIZE, WindowControlArea::Max))
            .child(window_button("close", glyph::CLOSE, WindowControlArea::Close))
    }

    pub(super) fn toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let drives = self.drives.iter().enumerate().map(|(i, drive)| {
            drive_card(drive, i == self.selected_drive)
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.select_drive(i, cx)))
        });

        let button = div()
            .id("scan")
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(36.))
            .px(px(18.))
            .rounded(px(8.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer();
        let button = if self.scanning.is_some() {
            button
                .border_1()
                .border_color(color(BORDER))
                .bg(color(SURFACE))
                .hover(|s| s.bg(color(SURFACE_HOVER)))
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.cancel_scan(cx)))
                .child("Cancel")
        } else {
            button
                .bg(color(TEXT))
                .text_color(color(BG))
                .hover(|s| s.bg(color(WHITE)))
                .active(|s| s.opacity(0.85))
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.start_scan(cx)))
                .child(if self.result.is_some() { "Rescan" } else { "Scan" })
                .child(div().font_family(ICONS).text_size(px(11.)).child(glyph::SCAN))
        };

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.))
            .px(px(16.))
            .py(px(12.))
            .child(div().flex().flex_1().gap(px(8.)).overflow_hidden().children(drives))
            .child(button)
    }

    /// Progress bar plus live (or final) scan numbers.
    pub(super) fn stats(&self) -> impl IntoElement {
        let (fraction, stats) = if let Some(s) = &self.scanning {
            let p = &s.progress;
            let fraction = p.fraction(s.used);
            let files = p.files.load(Relaxed);
            let secs = s.started.elapsed().as_secs_f64();
            let stats = vec![
                ("Status", format!("Scanning {:.0}%", fraction * 100.)),
                ("Method", method_label(p.method()).into()),
                ("Files", format::count(files)),
                ("Folders", format::count(p.dirs.load(Relaxed))),
                ("Size", format::bytes(p.bytes.load(Relaxed))),
                ("Elapsed", format!("{secs:.1}s")),
                ("Rate", rate(files, secs)),
            ];
            (fraction, stats)
        } else if let Some(r) = &self.result {
            let secs = r.elapsed.as_secs_f64();
            let root = r.tree.root();
            let method = match r.method {
                Method::Mft => method_label(Method::Mft).into(),
                Method::Walk => format!("{} (run as admin for MFT)", method_label(Method::Walk)),
            };
            let stats = vec![
                ("Status", "Done".into()),
                ("Method", method),
                ("Files", format::count(root.items)),
                ("Folders", format::count(r.dirs)),
                ("Size", format::bytes(root.size)),
                ("Elapsed", format!("{secs:.2}s")),
                ("Rate", rate(root.items, secs)),
            ];
            (1.0, stats)
        } else {
            (0.0, Vec::new())
        };

        div()
            .flex_none()
            .flex()
            .flex_col()
            .border_y_1()
            .border_color(color(BORDER))
            .child(
                div()
                    .h(px(2.))
                    .w_full()
                    .bg(alpha(WHITE, 0.04))
                    .child(div().h_full().w(relative(fraction)).bg(accent_gradient(90.))),
            )
            .child(
                div()
                    .flex()
                    .gap(px(36.))
                    .px(px(16.))
                    .py(px(10.))
                    .children(stats.into_iter().map(|(label, value)| stat(label, value))),
            )
    }
}

/// The app icon in miniature: a three-block treemap.
fn logo() -> impl IntoElement {
    let block = |w: f32, h: f32, hex: u32| div().w(px(w)).h(px(h)).rounded(px(1.5)).bg(color(hex));
    div()
        .flex()
        .gap(px(1.5))
        .child(block(6.5, 14., ACCENT))
        .child(div().flex().flex_col().gap(px(1.5)).child(block(6., 7.5, 0x3A8CFF)).child(block(6., 5., ACCENT_2)))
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
        .text_color(color(MUTED))
        .window_control_area(area)
        .hover(move |s| {
            if close {
                s.bg(color(0xE81123)).text_color(color(WHITE))
            } else {
                s.bg(alpha(WHITE, 0.06)).text_color(color(TEXT))
            }
        })
        .child(icon)
}

fn drive_card(drive: &Drive, selected: bool) -> Stateful<Div> {
    let used = if drive.total > 0 { drive.used() as f32 / drive.total as f32 } else { 0. };
    let bar = if used > 0.9 {
        DANGER
    } else if selected {
        ACCENT
    } else {
        0x9A9A9A
    };
    div()
        .id(("drive", drive.letter as usize))
        .flex()
        .flex_col()
        .gap(px(6.))
        .w(px(176.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(if selected { alpha(ACCENT, 0.9) } else { color(BORDER) })
        .bg(if selected { alpha(ACCENT, 0.08) } else { color(SURFACE) })
        .cursor_pointer()
        .hover(|s| s.border_color(color(BORDER_HOVER)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(format!("{}:", drive.letter)))
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(12.))
                        .text_color(color(MUTED))
                        .child(drive.label.clone()),
                ),
        )
        .child(
            div()
                .h(px(3.))
                .w_full()
                .rounded(px(2.))
                .bg(alpha(WHITE, 0.08))
                .child(div().h_full().w(relative(used)).rounded(px(2.)).bg(color(bar))),
        )
        .child(div().font_family(MONO).text_size(px(11.)).text_color(color(DIM)).child(format!(
            "{} free of {}",
            format::bytes(drive.free),
            format::bytes(drive.total)
        )))
}

fn stat(label: &'static str, value: String) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().text_size(px(10.)).text_color(color(DIM)).child(label.to_uppercase()))
        .child(div().font_family(MONO).text_size(px(14.)).child(value))
}

fn method_label(method: Method) -> &'static str {
    match method {
        Method::Mft => "MFT",
        Method::Walk => "Walk",
    }
}

fn rate(files: u64, secs: f64) -> String {
    format!("{}/s", format::count((files as f64 / secs.max(0.001)) as u64))
}
