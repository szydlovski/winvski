//! Title bar, drive picker, scan button and the stats strip.

use super::Depsterminator;
use crate::drives::Drive;
use crate::format;
use crate::scan::{Method, Protection};
use crate::theme::*;
use gpui::{ClickEvent, Context, Div, FontWeight, Stateful, WindowControlArea, div, prelude::*, px, relative};
use std::sync::atomic::Ordering::Relaxed;

impl Depsterminator {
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
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("depsterminator"))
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
            drive_card(i, drive, i == self.selected_drive)
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.select_drive(i, cx)))
        });

        let button = div()
            .id("scan")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(36.))
            .px(px(18.))
            .rounded(px(8.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD);
        let button = if self.scanning.is_some() {
            button
                .cursor_pointer()
                .border_1()
                .border_color(color(BORDER))
                .bg(color(SURFACE))
                .hover(|s| s.bg(color(SURFACE_HOVER)))
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.cancel_scan(cx)))
                .child("Cancel")
        } else if self.deleting.is_some() {
            button.bg(alpha(TEXT, 0.3)).text_color(color(BG)).child("Scan")
        } else {
            button
                .cursor_pointer()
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

    /// Progress bar plus live (or final) scan numbers, with the total up front.
    pub(super) fn stats(&self) -> impl IntoElement {
        let (fraction, stats) = if let Some(s) = &self.scanning {
            let p = &s.progress;
            let secs = s.started.elapsed().as_secs_f64();
            let status = match p.fraction() {
                Some(f) => format!("Reading MFT {:.0}%", f * 100.),
                None => "Walking folders…".into(),
            };
            let stats = vec![
                ("Status", status),
                ("Method", method_label(p.method()).into()),
                ("Files", format::count(p.files.load(Relaxed))),
                ("Folders", format::count(p.dirs.load(Relaxed))),
                ("Elapsed", format!("{secs:.1}s")),
            ];
            (p.fraction().unwrap_or(0.), stats)
        } else if let Some(r) = &self.result {
            let total: u64 = self.hits.iter().map(|h| h.size).sum();
            let (shown, shown_bytes) = self.view.iter().fold((0, 0u64), |(n, b), &i| (n + 1, b + self.hits[i].size));
            let method = match r.method {
                Method::Mft => method_label(Method::Mft).into(),
                Method::Walk => format!("{} (run as admin for MFT)", method_label(Method::Walk)),
            };
            let mut stats = vec![
                ("Reclaimable", format::bytes(total)),
                ("Folders", format::count(self.hits.len() as u64)),
                ("Files", format::count(self.hits.iter().map(|h| h.files).sum())),
            ];
            let in_use = self.hits.iter().filter(|h| matches!(h.protection, Some(Protection::InUse(_)))).count();
            let recent = self.hits.iter().filter(|h| h.protection == Some(Protection::Recent)).count();
            stats.push((
                "Protected",
                if self.checking_use {
                    format!("{recent} recent · checking programs…")
                } else {
                    format!("{in_use} in use · {recent} recent")
                },
            ));
            if !self.filter.is_empty() {
                stats.push(("Matching filter", format!("{} · {}", format::count(shown), format::bytes(shown_bytes))));
            }
            stats.push(("Scanned", r.root.clone()));
            stats.push(("Method", method));
            stats.push(("Elapsed", format!("{:.2}s", r.elapsed.as_secs_f64())));
            (1.0, stats)
        } else {
            (0.0, Vec::new())
        };

        // An indeterminate walk shows a full, dim bar rather than a fake percentage.
        let walking = self.scanning.as_ref().is_some_and(|s| s.progress.fraction().is_none());
        div()
            .flex_none()
            .flex()
            .flex_col()
            .border_y_1()
            .border_color(color(BORDER))
            .child(div().h(px(2.)).w_full().bg(alpha(WHITE, 0.04)).child(div().h_full().map(|d| {
                if walking {
                    d.w_full().bg(alpha(ACCENT, 0.35))
                } else {
                    d.w(relative(fraction)).bg(accent_gradient(90.))
                }
            })))
            .child(
                div()
                    .flex()
                    .gap(px(36.))
                    .px(px(16.))
                    .py(px(10.))
                    .min_h(px(56.))
                    .overflow_hidden()
                    .children(stats.into_iter().enumerate().map(|(i, (label, value))| stat(label, value, i == 0))),
            )
    }
}

/// The app icon in miniature: a stack of folders with one struck out.
fn logo() -> impl IntoElement {
    let bar = |w: f32, hex: u32| div().w(px(w)).h(px(3.)).rounded(px(1.)).bg(color(hex));
    div().flex().flex_col().gap(px(1.5)).child(bar(13., ACCENT)).child(bar(10., 0x3A8CFF)).child(bar(14., DANGER))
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

fn drive_card(ix: usize, drive: &Drive, selected: bool) -> Stateful<Div> {
    let used = if drive.total > 0 { drive.used() as f32 / drive.total as f32 } else { 0. };
    let bar = if used > 0.9 {
        DANGER
    } else if selected {
        ACCENT
    } else {
        0x9A9A9A
    };
    div()
        .id(("drive", ix))
        .flex()
        .flex_col()
        .flex_none()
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
                .child(
                    div()
                        .flex_none()
                        .max_w(px(96.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(drive.title.clone()),
                )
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

fn stat(label: &'static str, value: String, lead: bool) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(2.))
        .child(div().text_size(px(10.)).text_color(color(DIM)).child(label.to_uppercase()))
        .child(
            div()
                .font_family(MONO)
                .text_size(px(if lead { 18. } else { 14. }))
                .when(lead, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(value),
        )
}

fn method_label(method: Method) -> &'static str {
    match method {
        Method::Mft => "MFT",
        Method::Walk => "Walk",
    }
}
