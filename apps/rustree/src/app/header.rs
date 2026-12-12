//! The header row: total size and scan summary, drive tabs and the scan button.

use super::Rustree;
use crate::drives::Drive;
use crate::format;
use crate::scan::Method;
use gpui::{ClickEvent, Context, Div, FontWeight, Stateful, div, prelude::*, px, relative};
use std::sync::atomic::Ordering::Relaxed;
use winvski_ui::{self as ui, Kind, Size, Tool, color};

impl Rustree {
    pub(super) fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let drives = self.drives.iter().enumerate().map(|(i, drive)| {
            drive_tab(drive, self.folder.is_none() && i == self.selected_drive)
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.select_drive(i, cx)))
        });

        let button = if self.scanning.is_some() {
            ui::button("scan", "Cancel", Kind::Secondary, Size::Regular)
                .tooltip(ui::tip("Esc"))
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.cancel_scan(cx)))
        } else {
            let label = if self.result.is_some() { "Rescan" } else { "Scan" };
            ui::button("scan", label, Kind::Primary, Size::Regular)
                .tooltip(ui::tip("F5"))
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.start_scan(cx)))
        };

        let (total, line, detail) = self.summary();
        let summary = div()
            .id("summary")
            .flex()
            .flex_col()
            .gap(px(6.))
            .min_w_0()
            .child(div().font_family(ui::MONO).text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(total))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(color(ui::MUTED))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(line),
            )
            .when_some(detail, |d, detail| d.tooltip(ui::tip(detail)));

        let progress = match &self.scanning {
            Some(s) if s.used > 0 || s.progress.method() == Method::Mft => {
                ui::progress(Tool::Rustree, Some(s.progress.fraction(s.used)))
            }
            // A folder walk has no yardstick.
            Some(_) => ui::progress(Tool::Rustree, None),
            // Keep the space so the layout doesn't jump when a scan starts.
            None => div().h(px(2.)),
        };

        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(32.))
                    .pt(px(20.))
                    .px(px(16.))
                    .pb(px(14.))
                    .child(summary)
                    .child(div().flex_1())
                    .child(div().flex().flex_none().items_center().gap(px(4.)).children(drives))
                    .child(button),
            )
            .child(progress)
    }

    /// The big number, the muted line under it, and the extra detail for its tooltip.
    fn summary(&self) -> (String, String, Option<String>) {
        if let Some(s) = &self.scanning {
            let p = &s.progress;
            let secs = s.started.elapsed().as_secs_f64();
            let mut line = format!(
                "{} files · {} folders · {secs:.1} s",
                format::short_count(p.files.load(Relaxed)),
                format::short_count(p.dirs.load(Relaxed)),
            );
            if s.drive && p.method() == Method::Walk {
                line += " · folder walk";
            }
            (format::bytes(p.bytes.load(Relaxed)), line, None)
        } else if let Some(r) = &self.result {
            let root = r.tree.root();
            let secs = r.elapsed.as_secs_f64();
            let mut line = format!("{} files · {secs:.1} s", format::short_count(root.items));
            if r.drive && r.method == Method::Walk {
                line += " · folder walk, run as admin for MFT";
            }
            let method = match r.method {
                Method::Mft => "MFT",
                Method::Walk => "Folder walk",
            };
            let rate = format::count((root.items as f64 / secs.max(0.001)) as u64);
            let detail = format!("{method} · {} folders · {rate} files/s", format::count(r.dirs));
            (format::bytes(root.size), line, Some(detail))
        } else if let Some(folder) = &self.folder {
            ("—".into(), folder.clone(), None)
        } else if let Some(d) = self.drives.get(self.selected_drive) {
            (format::bytes(d.used()), format!("used on {}: · {} free", d.letter, format::bytes(d.free)), None)
        } else {
            ("—".into(), "No drives found".into(), None)
        }
    }
}

/// A small drive tab: the letter over a 2px usage line.
fn drive_tab(drive: &Drive, selected: bool) -> Stateful<Div> {
    let used = if drive.total > 0 { drive.used() as f32 / drive.total as f32 } else { 0. };
    let fill = div().h_full().w(relative(used)).rounded(px(1.));
    let fill = if used > 0.9 {
        fill.bg(color(ui::DANGER))
    } else if selected {
        let (from, to) = Tool::Rustree.gradient();
        fill.bg(ui::gradient(90., from, to))
    } else {
        fill.bg(color(ui::DIM))
    };
    div()
        .id(("drive", drive.letter as usize))
        .flex()
        .flex_col()
        .gap(px(5.))
        .w(px(84.))
        .px(px(10.))
        .py(px(6.))
        .rounded(px(8.))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .map(|d| if selected { d.bg(color(ui::RAISED)) } else { d.text_color(color(ui::MUTED)) })
        .hover(|s| s.text_color(color(ui::TEXT)))
        .tooltip(ui::tip(format!(
            "{} · {} free of {}",
            drive.label,
            format::bytes(drive.free),
            format::bytes(drive.total)
        )))
        .child(format!("{}:", drive.letter))
        .child(div().h(px(2.)).w_full().rounded(px(1.)).bg(color(ui::LINE)).child(fill))
}
