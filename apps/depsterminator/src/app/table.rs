//! The project list, the bottom (action) bar and the empty state.

use super::{Depsterminator, RowState};
use crate::format;
use crate::scan::{Method, Protection};
use gpui::{
    Animation, AnimationExt as _, ClickEvent, Context, FontWeight, Stateful, div, prelude::*, pulsating_between, px,
    uniform_list,
};
use std::ops::Range;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;
use winvski_ui::{self as ui, Kind, Size, Tool, color};

const ROW_HEIGHT: f32 = 40.;
const W_NAME: f32 = 220.;
const W_AGE: f32 = 90.;
const W_SIZE: f32 = 80.;
const W_ACTIONS: f32 = 56.;
/// Projects untouched this long show their age in amber.
const STALE_DAYS: i64 = 365;

impl Depsterminator {
    pub(super) fn list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() {
            let what = if self.filter.is_empty() { "this kind".to_string() } else { format!("“{}”", self.filter) };
            return ui::empty_state("Nothing matches", format!("No projects match {what}. Esc clears the filter."))
                .into_any_element();
        }
        uniform_list(
            "projects",
            self.rows.len(),
            cx.processor(|app, range: Range<usize>, _, cx| range.map(|pos| app.row(pos, cx)).collect::<Vec<_>>()),
        )
        .flex_1()
        .into_any_element()
    }

    fn row(&self, pos: usize, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let row = &self.rows[pos];
        let state = self.row_state(row);
        let check = self.row_check(row);
        let hovered = self.hover == Some(pos);
        let days = if row.touched > 0 { (self.now - row.touched).max(0) / 86_400 } else { -1 };
        let quiet = state != RowState::Free;

        let current = self.deleting.as_ref().and_then(|d| d.batch.get(d.progress.current.load(Relaxed)).map(|b| b.0));
        let deleting_now = current.is_some_and(|id| row.hits.iter().any(|&i| self.hits[i].id == id));
        let queued = self
            .deleting
            .as_ref()
            .is_some_and(|d| row.hits.iter().any(|&i| d.batch.iter().any(|(id, _)| *id == self.hits[i].id)));

        let lead = match state {
            RowState::Locked => div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(15.))
                .font_family(ui::ICONS)
                .text_size(px(12.))
                .text_color(color(ui::DIM))
                .child(ui::glyph::LOCK),
            RowState::Recent if check == ui::Check::Off => ui::checkbox(ui::Check::Inert),
            _ => ui::checkbox(check),
        };

        // What the row is about: its folder kinds, or why it is protected, or what went wrong.
        let error = row
            .hits
            .iter()
            .find_map(|&i| self.hits[i].error.as_ref().map(|e| (self.hits[i].folder.clone(), e.clone())));
        let in_use: Vec<(String, String)> = row
            .hits
            .iter()
            .filter_map(|&i| match &self.hits[i].protection {
                Some(Protection::InUse(who)) => {
                    Some((self.hits[i].folder.clone(), who.split(" (").next().unwrap_or(who).to_string()))
                }
                _ => None,
            })
            .collect();
        let kinds = {
            let mut seen: Vec<&str> = Vec::new();
            for &i in &row.hits {
                let f = self.hits[i].folder.as_str();
                if !seen.iter().any(|s| s.eq_ignore_ascii_case(f)) {
                    seen.push(f);
                }
            }
            seen.join(", ")
        };
        let detail = div()
            .id(("detail", pos))
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .overflow_hidden()
            .whitespace_nowrap();
        let detail = if deleting_now {
            detail.child(div().text_size(px(12.)).text_color(color(ui::TEXT_SOFT)).child("Deleting…").with_animation(
                "deleting-now",
                Animation::new(Duration::from_millis(700)).repeat().with_easing(pulsating_between(0.4, 1.)),
                |el, t| el.opacity(t),
            ))
        } else if let Some((folder, e)) = error {
            detail
                .tooltip(ui::tip(format!("{folder}: {e}")))
                .text_color(color(ui::WARN))
                .child(div().flex_none().font_family(ui::ICONS).text_size(px(11.)).child(ui::glyph::WARNING))
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .text_size(px(12.))
                        .child(format!("{folder}: {e}")),
                )
        } else if state == RowState::Locked {
            let who = in_use.first().map_or(String::new(), |(_, who)| who.clone());
            detail.text_size(px(12.)).child(format!("In use by {who}"))
        } else if state == RowState::Recent {
            detail
                .tooltip(ui::tip(format!(
                    "Touched in the last {} days: left out of bulk selection. Click to pick it anyway",
                    self.settings.recent_days
                )))
                .text_size(px(12.))
                .child("Recent")
                .child(div().font_family(ui::MONO).text_size(px(11.)).child(format!("· {kinds}")))
        } else {
            detail
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .font_family(ui::MONO)
                        .text_size(px(11.))
                        .text_color(color(ui::DIM))
                        .child(kinds),
                )
                .when_some(in_use.first(), |d, (folder, who)| {
                    d.child(
                        div()
                            .flex_none()
                            .text_size(px(12.))
                            .text_color(color(ui::DIM))
                            .child(format!("· {folder} in use by {who}")),
                    )
                })
        };

        let actions = div().flex().flex_none().gap(px(4.)).w(px(W_ACTIONS)).justify_end().when(
            hovered && self.deleting.is_none(),
            |d| {
                d.child(
                    ui::icon_button(("exclude", pos), ui::glyph::BLOCK, "Exclude this project from now on").on_click(
                        cx.listener(move |app, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            app.exclude_project(pos, cx);
                        }),
                    ),
                )
                .child(
                    ui::icon_button(("reveal", pos), ui::glyph::FOLDER_OPEN, "Show in Explorer").on_click(cx.listener(
                        move |app, _: &ClickEvent, _, cx| {
                            cx.stop_propagation();
                            app.reveal(pos);
                        },
                    )),
                )
            },
        );

        let selected = check != ui::Check::Off;
        div()
            .id(("row", pos))
            .w_full()
            .flex()
            .items_center()
            .gap(px(14.))
            .h(px(ROW_HEIGHT))
            .px(px(20.))
            .text_size(px(12.5))
            .when(quiet, |d| d.text_color(color(ui::DIM)))
            .when(hovered, |d| d.bg(color(ui::RAISED)))
            .when(queued && !deleting_now, |d| d.opacity(0.55))
            .when(state != RowState::Locked, |d| d.cursor_pointer())
            .on_click(cx.listener(move |app, e: &ClickEvent, _, cx| app.click_row(pos, e.modifiers().shift, cx)))
            .on_hover(cx.listener(move |app, &entered: &bool, _, cx| {
                if entered {
                    app.set_hover(Some(pos), cx);
                } else if app.hover == Some(pos) {
                    app.set_hover(None, cx);
                }
            }))
            .child(lead)
            .child(
                div()
                    .id(("name", pos))
                    .flex_none()
                    .w(px(W_NAME))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .tooltip(ui::tip(format!(
                        "{} · {} files",
                        row.project,
                        format::count(row.hits.iter().map(|&i| self.hits[i].files).sum())
                    )))
                    .child(row.name.clone()),
            )
            .child(detail)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(W_AGE))
                    .justify_end()
                    .text_size(px(12.))
                    .when(!quiet, |d| d.text_color(color(if days >= STALE_DAYS { ui::WARN } else { ui::MUTED })))
                    .child(age(days)),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(W_SIZE))
                    .justify_end()
                    .font_family(ui::MONO)
                    .when(!quiet, |d| d.text_color(color(if selected { ui::TEXT } else { ui::TEXT_SOFT })))
                    .child(format::bytes(row.size)),
            )
            .child(actions)
    }

    /// The bottom bar: the selection (or a message, or delete progress) and the Delete button.
    pub(super) fn bottom(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = ui::action_bar();

        if let Some(d) = &self.deleting {
            let p = &d.progress;
            let done = p.bytes.load(Relaxed);
            let current = p.current.load(Relaxed).min(d.batch.len().saturating_sub(1));
            let fraction = (done as f64 / d.total_bytes.max(1) as f64).min(1.) as f32;
            let verb = if p.cancel.load(Relaxed) { "Stopping after" } else { "Deleting" };
            return bar
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .gap(px(6.))
                                .text_size(px(13.))
                                .child(format!("{verb} {} of {}", current + 1, d.batch.len()))
                                .child(div().text_color(color(ui::MUTED)).child("·"))
                                .child(
                                    div()
                                        .font_family(ui::MONO)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format::bytes(done)),
                                )
                                .child(
                                    div()
                                        .text_color(color(ui::MUTED))
                                        .child(format!("of {}", format::bytes(d.total_bytes))),
                                ),
                        )
                        .child(
                            div()
                                .font_family(ui::MONO)
                                .text_size(px(11.))
                                .text_color(color(ui::MUTED))
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis()
                                .child(d.batch[current].1.clone()),
                        )
                        .child(ui::progress(Tool::Depsterminator, Some(fraction))),
                )
                .child(
                    ui::button("stop", "Stop", Kind::Secondary, Size::Regular)
                        .tooltip(ui::tip("Finish the current file and stop"))
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.cancel_delete(cx))),
                )
                .into_any_element();
        }

        let (folders, bytes, projects) = self.selection();
        let left = if let Some((text, tone)) = self.flash.get() {
            div().text_size(px(13.)).text_color(color(tone.color())).child(text.clone())
        } else if folders > 0 {
            let projects = if projects == 1 { "1 project".to_string() } else { format!("{projects} projects") };
            div()
                .flex()
                .gap(px(6.))
                .text_size(px(13.))
                .child(div().font_family(ui::MONO).font_weight(FontWeight::SEMIBOLD).child(format::bytes(bytes)))
                .child(div().text_color(color(ui::MUTED)).child(format!("in {projects} · deleted permanently")))
        } else if self.result.is_some() && !self.hits.is_empty() {
            div().text_size(px(13.)).text_color(color(ui::MUTED)).child("Select projects to delete")
        } else {
            div()
        };
        let left = left.flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis();

        let armed = self.arm.any();
        let delete = if folders == 0 || self.scanning.is_some() {
            ui::pulse(ui::button("delete", "Delete", Kind::Disabled, Size::Regular), false)
        } else if armed {
            ui::pulse(
                ui::button("delete", format!("Click again to delete {projects}"), Kind::Armed, Size::Regular)
                    .tooltip(ui::tip("Esc cancels"))
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.delete_clicked(cx))),
                true,
            )
        } else {
            ui::pulse(
                ui::button("delete", "Delete", Kind::Danger, Size::Regular)
                    .tooltip(ui::tip("Deletes permanently. Nothing goes to the Recycle Bin"))
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.delete_clicked(cx))),
                false,
            )
        };

        bar.child(left).child(delete).into_any_element()
    }

    pub(super) fn empty(&self, _cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(scanning) = &self.scanning {
            let subtitle = match scanning.progress.method() {
                Method::Mft => "Reading the NTFS file table directly.",
                Method::Walk => "Walking folders. Restart as admin for the much faster file-table scan.",
            };
            ui::empty_state("Scanning…", subtitle)
        } else if self.result.is_some() {
            ui::empty_state("All clean", "No dependency or build folders found here.")
        } else {
            ui::empty_state(
                "No scan yet",
                "Scan finds node_modules, target, .venv and friends. Nothing is deleted until you confirm.",
            )
        }
    }
}

/// Whole days since the project was touched, briefly.
fn age(days: i64) -> String {
    match days {
        d if d < 0 => "unknown".into(),
        0 => "today".into(),
        d if d < 14 => format!("{d} d"),
        d if d < 60 => format!("{} wk", d / 7),
        d if d < 730 => format!("{} mo", d / 30),
        d => format!("{} yr", d / 365),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn ages_read_briefly() {
        assert_eq!(super::age(-1), "unknown");
        assert_eq!(super::age(0), "today");
        assert_eq!(super::age(2), "2 d");
        assert_eq!(super::age(20), "2 wk");
        assert_eq!(super::age(95), "3 mo");
        assert_eq!(super::age(400), "13 mo");
        assert_eq!(super::age(800), "2 yr");
    }
}
