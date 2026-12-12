//! Filter and quick-select row, the hit table, the delete bar, the status bar
//! and the empty state.

use super::{Depsterminator, SortKey};
use crate::format;
use crate::scan::{Method, Protection};
use crate::theme::*;
use gpui::{
    Animation, AnimationExt as _, ClickEvent, Context, Div, FontWeight, Hsla, SharedString, Stateful, div, prelude::*,
    pulsating_between, px, relative, uniform_list,
};
use std::ops::Range;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

const ROW_HEIGHT: f32 = 34.;
const W_CHECK: f32 = 36.;
const W_KIND: f32 = 116.;
const W_AGE: f32 = 128.;
const W_SIZE: f32 = 92.;
const W_REVEAL: f32 = 64.;
/// Projects untouched this long are flagged in the age column.
const STALE_DAYS: i64 = 180;

impl Depsterminator {
    pub(super) fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let filter = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .w(px(340.))
            .h(px(30.))
            .px(px(10.))
            .rounded(px(7.))
            .border_1()
            .border_color(if self.filter.is_empty() { color(BORDER) } else { alpha(ACCENT, 0.8) })
            .bg(color(SURFACE))
            .child(div().font_family(ICONS).text_size(px(11.)).text_color(color(DIM)).child(glyph::SEARCH))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_size(px(12.5)).map(|d| {
                if self.filter.is_empty() {
                    d.text_color(color(DIM)).child("Type to filter by path or kind")
                } else {
                    d.text_color(color(TEXT)).child(format!("{}▏", self.filter))
                }
            }))
            .when(!self.filter.is_empty(), |d| {
                d.child(
                    div()
                        .id("clear-filter")
                        .font_family(ICONS)
                        .text_size(px(9.))
                        .text_color(color(MUTED))
                        .cursor_pointer()
                        .hover(|s| s.text_color(color(TEXT)))
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.set_filter(String::new(), cx)))
                        .child(glyph::CLOSE),
                )
            });

        let chips = [(30, "30 days"), (90, "90 days"), (180, "6 months"), (365, "1 year")].map(|(days, label)| {
            chip(("older", days as usize), label)
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.select_older_than(days, cx)))
        });

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(color(BORDER))
            .child(filter)
            .child(div().w(px(16.)))
            .child(div().text_size(px(12.)).text_color(color(MUTED)).child("Select projects untouched for"))
            .children(chips)
            .child(div().flex_1())
            .child(
                chip("clear-selection", "Clear selection")
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.clear_selection(cx))),
            )
            .child(
                chip("settings", "Excludes & settings")
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.edit_settings(cx))),
            )
    }

    pub(super) fn table(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let all = self.all_visible_selected();
        let some = self.view.iter().any(|&i| self.hits[i].selected);
        let header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(30.))
            .px(px(12.))
            .border_b_1()
            .border_color(color(BORDER))
            .text_size(px(11.))
            .text_color(color(DIM))
            .child(
                div()
                    .id("select-all")
                    .flex()
                    .flex_none()
                    .w(px(W_CHECK))
                    .h_full()
                    .items_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.toggle_all(cx)))
                    .child(checkbox(all, some && !all)),
            )
            .child(self.column("Project", SortKey::Project, None, cx).flex_1())
            .child(self.column("Kind", SortKey::Kind, Some(W_KIND), cx))
            .child(self.column("Last touched", SortKey::Age, Some(W_AGE), cx).justify_end())
            .child(self.column("Size", SortKey::Size, Some(W_SIZE), cx).justify_end())
            .child(div().flex_none().w(px(W_REVEAL)));

        let list = if self.view.is_empty() {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(color(MUTED))
                .child(format!("Nothing matches “{}”", self.filter))
                .into_any_element()
        } else {
            uniform_list(
                "hits",
                self.view.len(),
                cx.processor(|app, range: Range<usize>, _, cx| range.map(|pos| app.row(pos, cx)).collect::<Vec<_>>()),
            )
            .flex_1()
            .into_any_element()
        };

        div().flex().flex_col().flex_1().min_h_0().child(header).child(list)
    }

    fn column(&self, label: &'static str, key: SortKey, width: Option<f32>, cx: &mut Context<Self>) -> Stateful<Div> {
        let active = self.sort == key;
        // Arrow points the way values grow down the list.
        let arrow = match (key, self.descending) {
            (SortKey::Age, d) => {
                if d {
                    glyph::SORT_DOWN
                } else {
                    glyph::SORT_UP
                }
            }
            (_, true) => glyph::SORT_DOWN,
            (_, false) => glyph::SORT_UP,
        };
        div()
            .id(label)
            .flex()
            .h_full()
            .items_center()
            .gap(px(4.))
            .map(|d| match width {
                Some(w) => d.flex_none().w(px(w)),
                None => d,
            })
            .cursor_pointer()
            .text_color(color(if active { TEXT_SOFT } else { DIM }))
            .hover(|s| s.text_color(color(TEXT)))
            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.set_sort(key, cx)))
            .child(label.to_uppercase())
            .when(active, |d| d.child(div().font_family(ICONS).text_size(px(8.)).child(arrow)))
    }

    fn row(&self, pos: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let ix = self.view[pos];
        let hit = &self.hits[ix];
        let hovered = self.hover == Some(ix);
        let deleting_now = self
            .deleting
            .as_ref()
            .is_some_and(|d| d.batch.get(d.progress.current.load(Relaxed)).is_some_and(|(id, _)| *id == hit.id));
        let queued = self.deleting.as_ref().is_some_and(|d| d.batch.iter().any(|(id, _)| *id == hit.id));
        let days = if hit.touched > 0 { (self.now - hit.touched).max(0) / 86_400 } else { -1 };

        div()
            .id(("row", hit.id as usize))
            .w_full()
            .flex()
            .items_center()
            .h(px(ROW_HEIGHT))
            .px(px(12.))
            .border_b_1()
            .border_color(alpha(WHITE, 0.03))
            .when(hit.selected, |d| d.bg(alpha(DANGER, 0.07)))
            .when(hovered, |d| d.bg(alpha(WHITE, 0.05)))
            .when(queued && !deleting_now, |d| d.opacity(0.55))
            .cursor_pointer()
            .on_click(cx.listener(move |app, e: &ClickEvent, _, cx| app.click_row(pos, e.modifiers().shift, cx)))
            .on_hover(cx.listener(move |app, &entered: &bool, _, cx| {
                if entered {
                    app.set_hover(Some(ix), cx);
                } else if app.hover == Some(ix) {
                    app.set_hover(None, cx);
                }
            }))
            .child(div().flex().flex_none().w(px(W_CHECK)).items_center().map(|d| {
                if matches!(hit.protection, Some(Protection::InUse(_))) {
                    d.child(div().font_family(ICONS).text_size(px(12.)).text_color(color(DANGER)).child(glyph::LOCK))
                } else {
                    d.child(checkbox(hit.selected, false))
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(12.5))
                    .when(hit.error.is_some(), |d| {
                        d.child(
                            div()
                                .flex_none()
                                .font_family(ICONS)
                                .text_size(px(12.))
                                .text_color(color(WARN))
                                .child(glyph::WARNING),
                        )
                    })
                    .child(div().flex_shrink().min_w_0().overflow_hidden().text_ellipsis().child(hit.project.clone()))
                    .child(div().flex_none().text_color(color(DIM)).child(format!("\\{}", hit.folder)))
                    .when_some(hit.protection.as_ref(), |d, p| d.child(protection_badge(p)))
                    .when(deleting_now, |d| {
                        d.child(
                            div()
                                .flex_none()
                                .text_size(px(11.))
                                .text_color(color(DANGER))
                                .child("deleting…")
                                .with_animation(
                                    "deleting-now",
                                    Animation::new(Duration::from_millis(700))
                                        .repeat()
                                        .with_easing(pulsating_between(0.4, 1.)),
                                    |el, t| el.opacity(t),
                                ),
                        )
                    }),
            )
            .child(div().flex().flex_none().w(px(W_KIND)).child(kind_pill(hit.kind)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(W_AGE))
                    .justify_end()
                    .text_size(px(12.))
                    .text_color(color(if days >= STALE_DAYS {
                        WARN
                    } else if days > 30 {
                        TEXT_SOFT
                    } else {
                        MUTED
                    }))
                    .child(age(days)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(W_SIZE))
                    .justify_end()
                    .font_family(MONO)
                    .text_size(px(12.))
                    .text_color(color(if hit.size >= 1 << 30 { TEXT } else { TEXT_SOFT }))
                    .child(format::bytes(hit.size)),
            )
            .child(div().flex().flex_none().gap(px(4.)).w(px(W_REVEAL)).justify_end().when(hovered, |d| {
                d.child(
                    div()
                        .id(("exclude", hit.id as usize))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .rounded(px(5.))
                        .font_family(ICONS)
                        .text_size(px(12.))
                        .text_color(color(MUTED))
                        .hover(|s| s.bg(alpha(WHITE, 0.08)).text_color(color(TEXT)))
                        .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            app.exclude_project(ix, cx);
                        }))
                        .child(glyph::BLOCK),
                )
                .child(
                    div()
                        .id(("reveal", hit.id as usize))
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(24.))
                        .rounded(px(5.))
                        .font_family(ICONS)
                        .text_size(px(12.))
                        .text_color(color(MUTED))
                        .hover(|s| s.bg(alpha(WHITE, 0.08)).text_color(color(TEXT)))
                        .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            app.reveal(ix);
                        }))
                        .child(glyph::FOLDER_OPEN),
                )
            }))
    }

    /// Selection summary, the permanence warning and the arm-then-confirm
    /// Delete button; a progress bar while deleting.
    pub(super) fn action_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = div().flex_none().flex().flex_col().border_t_1().border_color(color(BORDER)).bg(color(SURFACE));
        let line = div().flex().items_center().gap(px(16.)).h(px(56.)).px(px(16.));

        if let Some(d) = &self.deleting {
            let p = &d.progress;
            let done = p.bytes.load(Relaxed);
            let current = p.current.load(Relaxed).min(d.batch.len().saturating_sub(1));
            let fraction = (done as f64 / d.total_bytes.max(1) as f64).min(1.) as f32;
            let cancelled = p.cancel.load(Relaxed);
            return bar
                .child(
                    div()
                        .h(px(3.))
                        .w_full()
                        .bg(alpha(WHITE, 0.06))
                        .child(div().h_full().w(relative(fraction)).bg(color(DANGER))),
                )
                .child(
                    line.child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(format!(
                                "{} folder {} of {}  ·  {} of {}  ·  {} files",
                                if cancelled { "Stopping after" } else { "Deleting" },
                                current + 1,
                                d.batch.len(),
                                format::bytes(done),
                                format::bytes(d.total_bytes),
                                format::count(p.files.load(Relaxed)),
                            )))
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(px(11.))
                                    .text_color(color(MUTED))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .child(d.batch[current].1.clone()),
                            ),
                    )
                    .child(
                        button("cancel-delete")
                            .border_1()
                            .border_color(color(BORDER))
                            .bg(color(BG))
                            .hover(|s| s.bg(color(SURFACE_HOVER)))
                            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.cancel_delete(cx)))
                            .child("Stop"),
                    ),
                )
                .into_any_element();
        }

        let (count, bytes) = self.selection();
        let summary = if count == 0 {
            div()
                .text_size(px(13.))
                .text_color(color(MUTED))
                .child("Select folders to delete (click rows, Shift+click for a range)")
        } else {
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(format!("{count} selected")))
                .child(
                    div()
                        .font_family(MONO)
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format::bytes(bytes)),
                )
        };
        let warning = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.5))
            .text_color(color(WARN))
            .child(div().font_family(ICONS).text_size(px(11.)).child(glyph::WARNING))
            .child("Deletes permanently. Nothing goes to the Recycle Bin.");

        let delete = button("delete").gap(px(8.)).min_w(px(172.)).justify_center();
        let delete = if count == 0 {
            delete.bg(alpha(WHITE, 0.05)).text_color(color(DIM)).child("Delete").into_any_element()
        } else if self.armed {
            delete
                .bg(color(DANGER))
                .text_color(color(WHITE))
                .cursor_pointer()
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.delete_clicked(cx)))
                .child(div().font_family(ICONS).text_size(px(12.)).child(glyph::DELETE))
                .child(format!("Click again to delete {count}"))
                .with_animation(
                    "armed",
                    Animation::new(Duration::from_millis(700)).repeat().with_easing(pulsating_between(0.75, 1.)),
                    |el, t| el.opacity(t),
                )
                .into_any_element()
        } else {
            delete
                .bg(alpha(DANGER, 0.14))
                .border_1()
                .border_color(alpha(DANGER, 0.6))
                .text_color(color(DANGER))
                .cursor_pointer()
                .hover(|s| s.bg(color(DANGER)).text_color(color(WHITE)))
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.delete_clicked(cx)))
                .child(div().font_family(ICONS).text_size(px(12.)).child(glyph::DELETE))
                .child(format!("Delete {}", format::bytes(bytes)))
                .into_any_element()
        };

        bar.child(line.child(div().flex().flex_col().flex_1().gap(px(3.)).child(summary).child(warning)).child(delete))
            .into_any_element()
    }

    pub(super) fn status_bar(&self) -> impl IntoElement {
        let (text, tint): (SharedString, Hsla) = if let Some((text, is_error)) = &self.status {
            (text.clone(), color(if *is_error { WARN } else { OK }))
        } else if let Some(hit) = self.hover.and_then(|ix| self.hits.get(ix)) {
            let why = match &hit.protection {
                Some(Protection::InUse(who)) => format!("  ·  in use by {who}: close it and rescan to delete"),
                Some(Protection::Recent) => format!(
                    "  ·  touched in the last {} days: left out of bulk selection, click to pick it anyway",
                    self.settings.recent_days
                ),
                None => String::new(),
            };
            let text = match &hit.error {
                Some(e) => format!("{}  ·  {}", hit.path(), e),
                None => format!(
                    "{}  ·  {}  ·  {} files{why}",
                    hit.path(),
                    format::bytes(hit.size),
                    format::count(hit.files)
                ),
            };
            let tint = if hit.error.is_some() || hit.protection.is_some() { WARN } else { MUTED };
            (text.into(), color(tint))
        } else if self.result.is_some() && !self.hits.is_empty() {
            (
                "Click rows to select  ·  Shift+click for a range  ·  Ctrl+A all  ·  type to filter  ·  hover a row: ⊘ excludes its project"
                    .into(),
                color(DIM),
            )
        } else {
            (SharedString::default(), color(MUTED))
        };
        div()
            .flex_none()
            .h(px(28.))
            .flex()
            .items_center()
            .px(px(16.))
            .border_t_1()
            .border_color(color(BORDER))
            .font_family(MONO)
            .text_size(px(11.))
            .text_color(tint)
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(text)
    }

    pub(super) fn empty_state(&self) -> impl IntoElement {
        let (title, subtitle): (&str, String) = if let Some(scanning) = &self.scanning {
            let subtitle = match scanning.progress.method() {
                Method::Mft => "Reading the NTFS file table directly.".into(),
                Method::Walk => "Walking folders. Run as admin for the much faster MFT scan.".into(),
            };
            ("Scanning…", subtitle)
        } else if self.result.is_some() {
            ("All clean", "No dependency or build folders found here.".into())
        } else {
            ("No scan yet", "Pick a drive above and hit Scan to find node_modules, target, .venv and friends.".into())
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title))
            .child(div().text_size(px(13.)).text_color(color(MUTED)).child(subtitle))
    }
}

fn checkbox(checked: bool, partial: bool) -> Div {
    div().flex().items_center().justify_center().size(px(15.)).rounded(px(4.)).border_1().map(|d| {
        if checked {
            d.bg(color(DANGER))
                .border_color(color(DANGER))
                .text_color(color(WHITE))
                .font_family(ICONS)
                .text_size(px(10.))
                .child(glyph::CHECK)
        } else if partial {
            d.border_color(color(DANGER)).child(div().w(px(7.)).h(px(2.)).rounded(px(1.)).bg(color(DANGER)))
        } else {
            d.border_color(color(BORDER_HOVER))
        }
    })
}

fn protection_badge(p: &Protection) -> Div {
    let (tint, text) = match p {
        Protection::InUse(who) => (DANGER, format!("in use: {}", who.split(" (").next().unwrap_or(who))),
        Protection::Recent => (WARN, "recent".to_string()),
    };
    div()
        .flex_none()
        .px(px(6.))
        .rounded(px(4.))
        .bg(alpha(tint, 0.12))
        .text_size(px(10.5))
        .text_color(color(tint))
        .child(text)
}

fn kind_pill(kind: &'static str) -> Div {
    let tint = kind_color(kind);
    div()
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .bg(alpha(tint, 0.12))
        .border_1()
        .border_color(alpha(tint, 0.35))
        .text_size(px(11.))
        .text_color(color(tint))
        .child(kind)
}

fn chip(id: impl Into<gpui::ElementId>, label: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(10.))
        .py(px(4.))
        .rounded(px(6.))
        .border_1()
        .border_color(color(BORDER))
        .text_size(px(12.))
        .text_color(color(TEXT_SOFT))
        .cursor_pointer()
        .hover(|s| s.border_color(color(BORDER_HOVER)).bg(color(SURFACE_HOVER)).text_color(color(TEXT)))
        .child(label)
}

fn button(id: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(36.))
        .px(px(18.))
        .rounded(px(8.))
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
}

/// Whole days since the project was touched, in words.
fn age(days: i64) -> String {
    match days {
        d if d < 0 => "unknown".into(),
        0 => "today".into(),
        1 => "yesterday".into(),
        d if d < 14 => format!("{d} days ago"),
        d if d < 60 => format!("{} weeks ago", d / 7),
        d if d < 365 => format!("{} months ago", d / 30),
        d => {
            let years = d as f64 / 365.25;
            if years < 2. { format!("{years:.1} years ago") } else { format!("{years:.0} years ago") }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ages_read_naturally() {
        assert_eq!(super::age(0), "today");
        assert_eq!(super::age(20), "2 weeks ago");
        assert_eq!(super::age(200), "6 months ago");
        assert_eq!(super::age(400), "1.1 years ago");
        assert_eq!(super::age(1000), "3 years ago");
    }
}
