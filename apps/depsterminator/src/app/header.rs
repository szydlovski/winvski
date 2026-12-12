//! The header (reclaimable total, drive picker, scan button, kind bar) and the controls row
//! (age quick-select, sort, filter, excludes).

use super::{Depsterminator, KindFilter, SortKey};
use crate::format;
use crate::scan::Method;
use gpui::{
    AnchoredPositionMode, ClickEvent, Context, Corner, FontWeight, MouseButton, Window, anchored, deferred, div, point,
    prelude::*, px, relative,
};
use std::sync::atomic::Ordering::Relaxed;
use winvski_ui::{self as ui, Kind, Size, Tool, color};

/// The "Untouched for" segments: label and days (None is "Any").
const AGES: [(&str, Option<i64>); 4] = [("Any", None), ("3 mo", Some(91)), ("6 mo", Some(182)), ("1 yr", Some(365))];

impl Depsterminator {
    pub(super) fn header(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let target = self.drives.get(self.selected_drive);
        let place = match (&self.result, target) {
            (Some(r), _) => r.place.clone(),
            (None, Some(d)) => Self::place(d),
            (None, None) => String::new(),
        };

        let (big, sub, tip) = if let Some(s) = &self.scanning {
            let p = &s.progress;
            let how = match p.fraction() {
                Some(f) => format!("reading the file table {:.0}%", f * 100.),
                None => "walking folders".into(),
            };
            (
                "Scanning…".to_string(),
                format!(
                    "{} files · {} folders {place} · {how} · {:.1} s",
                    format::count(p.files.load(Relaxed)),
                    format::count(p.dirs.load(Relaxed)),
                    s.started.elapsed().as_secs_f64()
                ),
                None,
            )
        } else if let Some(r) = &self.result {
            let total: u64 = self.hits.iter().map(|h| h.size).sum();
            let projects = self.hits.iter().map(|h| h.project.as_str()).collect::<std::collections::HashSet<_>>().len();
            let mut sub = match projects {
                0 => format!("reclaimable {place}"),
                1 => format!("reclaimable in 1 project {place}"),
                n => format!("reclaimable in {} projects {place}", format::count(n as u64)),
            };
            if self.checking_use {
                sub.push_str(" · checking running programs…");
            }
            let method = match r.method {
                Method::Mft => "Read the NTFS file table".to_string(),
                Method::Walk => "Walked the folders (restart as admin for the faster file-table scan)".to_string(),
            };
            let folders = format::count(self.hits.len() as u64);
            let tip = format!("{folders} folders · {method} in {:.2} s", r.elapsed.as_secs_f64());
            (format::bytes(total), sub, Some(tip))
        } else {
            ("—".to_string(), format!("reclaimable {place} · not scanned yet"), None)
        };

        let button = if self.scanning.is_some() {
            ui::button("scan", "Cancel", Kind::Secondary, Size::Regular)
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.cancel_scan(cx)))
        } else if self.deleting.is_some() {
            ui::button("scan", if self.result.is_some() { "Rescan" } else { "Scan" }, Kind::Disabled, Size::Regular)
        } else {
            let (label, kind) =
                if self.result.is_some() { ("Rescan", Kind::Secondary) } else { ("Scan", Kind::Primary) };
            ui::button("scan", label, kind, Size::Regular)
                .tooltip(ui::tip("F5"))
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.start_scan(cx)))
        };

        let total = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .min_w_0()
            .child(
                div()
                    .font_family(ui::MONO)
                    .text_size(px(34.))
                    .line_height(relative(1.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(big),
            )
            .child(
                div()
                    .id("summary")
                    .text_size(px(12.5))
                    .text_color(color(ui::MUTED))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .when_some(tip, |d, tip| d.tooltip(ui::tip(tip)))
                    .child(sub),
            );

        let top = div()
            .flex()
            .items_end()
            .gap(px(16.))
            .child(total)
            .child(div().flex_1())
            .child(self.picker(window, cx))
            .child(button);

        let below = if let Some(s) = &self.scanning {
            Some(ui::progress(Tool::Depsterminator, s.progress.fraction()).into_any_element())
        } else if self.result.is_some() && !self.kinds.is_empty() {
            Some(self.kind_bar(cx).into_any_element())
        } else {
            None
        };

        div().flex_none().flex().flex_col().gap(px(14.)).pt(px(28.)).px(px(20.)).pb(px(20.)).child(top).children(below)
    }

    /// "C: ▾", opening a menu of drives and command-line folders. Picking one scans it.
    fn picker(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = self.drives.get(self.selected_drive).map_or("Pick a drive".into(), |d| d.title.clone());
        let busy = self.busy();
        let trigger = div()
            .id("picker")
            .flex()
            .items_center()
            .h(px(32.))
            .text_size(px(12.))
            .text_color(color(if self.picker_open { ui::TEXT } else { ui::MUTED }))
            .whitespace_nowrap()
            .when(!busy, |d| {
                d.cursor_pointer()
                    .hover(|s| s.text_color(color(ui::TEXT)))
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.toggle_picker(cx)))
            })
            .child(format!("{title} ▾"));

        let mut wrap = div().relative().flex_none().child(trigger);
        if self.picker_open {
            let viewport = window.viewport_size();
            // A full-window catcher under the menu: a click anywhere else closes it.
            let backdrop = deferred(
                anchored().position(point(px(0.), px(0.))).position_mode(AnchoredPositionMode::Window).child(
                    div()
                        .id("picker-backdrop")
                        .w(viewport.width)
                        .h(viewport.height)
                        .occlude()
                        .on_mouse_down(MouseButton::Left, cx.listener(|app, _, _, cx| app.close_picker(cx))),
                ),
            )
            .with_priority(1);
            let items = self.drives.iter().enumerate().map(|(i, d)| {
                let selected = i == self.selected_drive;
                let folder = d.root.len() > 3;
                div()
                    .id(("drive", i))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(30.))
                    .px(px(10.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .when(selected, |d| d.bg(color(ui::RAISED)))
                    .hover(|s| s.bg(color(ui::RAISED_HOVER)))
                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.select_drive(i, cx)))
                    .child(
                        div()
                            .flex_none()
                            .max_w(px(140.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.5))
                            .text_color(color(if selected { ui::TEXT } else { ui::TEXT_SOFT }))
                            .child(d.title.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.))
                            .text_color(color(ui::MUTED))
                            .child(if folder { d.root.clone() } else { d.label.clone() }),
                    )
                    .when(!folder, |row| {
                        row.child(
                            div()
                                .flex_none()
                                .font_family(ui::MONO)
                                .text_size(px(11.))
                                .text_color(color(ui::DIM))
                                .child(format!("{} free of {}", format::bytes(d.free), format::bytes(d.total))),
                        )
                    })
            });
            let menu = deferred(
                anchored().anchor(Corner::TopRight).snap_to_window_with_margin(px(8.)).child(
                    div()
                        .id("picker-menu")
                        .occlude()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .w(px(320.))
                        .p(px(4.))
                        .rounded(px(8.))
                        .bg(color(ui::SURFACE))
                        .border_1()
                        .border_color(color(ui::LINE))
                        .font_family(ui::font())
                        .children(items),
                ),
            )
            .with_priority(2);
            wrap = wrap.child(backdrop).child(div().absolute().top(px(30.)).right_0().child(menu));
        }
        wrap
    }

    /// One 6px bar split by kind, in shades of the app's orange, with its legend under it. Clicking
    /// a segment or a legend item filters the list to that kind; clicking again clears.
    fn kind_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let segments = self.segments();
        let total: u64 = segments.iter().map(|s| s.1).sum::<u64>().max(1);
        let n = segments.len();
        let active = self.kind_filter.clone();
        let dimmed = move |f: &KindFilter| active.as_ref().is_some_and(|a| a != f);

        let bar =
            div().flex().h(px(6.)).gap(px(2.)).children(segments.iter().enumerate().map(|(i, (label, bytes, f))| {
                let filter = f.clone();
                let tip = if self.kind_filter.as_ref() == Some(f) {
                    "Show every kind".to_string()
                } else {
                    format!("Show only {label}")
                };
                div()
                    .id(("kind-bar", i))
                    .h_full()
                    .w(relative(*bytes as f32 / total as f32))
                    .min_w(px(3.))
                    .rounded(px(3.))
                    .bg(shade(i, n, matches!(f, KindFilter::Other)))
                    .cursor_pointer()
                    .when(dimmed(f), |d| d.opacity(0.3))
                    .tooltip(ui::tip(tip))
                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.toggle_kind(filter.clone(), cx)))
            }));

        let legend = div().flex().gap(px(24.)).text_size(px(12.)).text_color(color(ui::MUTED)).children(
            segments.iter().enumerate().map(|(i, (label, bytes, f))| {
                let filter = f.clone();
                let other = matches!(f, KindFilter::Other);
                div()
                    .id(("kind-legend", i))
                    .flex()
                    .gap(px(6.))
                    .cursor_pointer()
                    .when(dimmed(f), |d| d.opacity(0.45))
                    .hover(|s| s.opacity(1.))
                    .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.toggle_kind(filter.clone(), cx)))
                    .child(div().when(!other, |d| d.text_color(color(ui::TEXT))).child(label.clone()))
                    .child(div().font_family(ui::MONO).child(format::bytes(*bytes)))
            }),
        );

        div().flex().flex_col().gap(px(8.)).child(bar).child(legend)
    }

    /// "Untouched for" segments on the left; sort, filter and excludes on the right.
    pub(super) fn controls(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ages = AGES.iter().map(|&(label, days)| {
            ui::segment(("age", days.unwrap_or(0) as usize), label, self.age_pick == days)
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.pick_age(days, cx)))
        });
        let sort = ui::link("sort", if self.sort == SortKey::Size { "Size ▾" } else { "Age ▾" })
            .tooltip(ui::tip(if self.sort == SortKey::Size {
                "Largest first. Click to sort oldest first"
            } else {
                "Oldest first. Click to sort largest first"
            }))
            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.toggle_sort(cx)));
        let focused = self.focus.is_focused(window);

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .px(px(20.))
            .pb(px(12.))
            .child(div().mr(px(4.)).text_size(px(12.)).text_color(color(ui::DIM)).child("Untouched for"))
            .children(ages)
            .child(div().flex_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(sort)
                    .child(div().id("filter").tooltip(ui::tip("Type to filter by path or kind. Esc clears")).child(
                        ui::search_field(&self.filter, "Filter", focused, Tool::Depsterminator.accent()).w(px(240.)),
                    ))
                    .child(
                        ui::link("excludes", "Excludes")
                            .tooltip(ui::tip("Open the settings file in Notepad. Applies on the next scan"))
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.edit_settings(cx))),
                    ),
            )
    }
}

/// The colour of segment `i` of `n`: the largest kind gets the gradient's bright start, the next
/// ones darker shades of it, "Other" the darkest.
fn shade(i: usize, n: usize, other: bool) -> gpui::Background {
    let (from, to) = Tool::Depsterminator.gradient();
    if other {
        return color(ui::mix(from, ui::BG, 0.8)).into();
    }
    match i {
        0 => ui::gradient(90., from, ui::mix(from, to, 0.35)),
        _ => {
            let step = if n <= 2 { 0.3 } else { 0.3 + 0.25 * (i as f32 - 1.) };
            color(ui::mix(from, ui::BG, step)).into()
        }
    }
}
