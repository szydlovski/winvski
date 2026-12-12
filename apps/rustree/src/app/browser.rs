//! Breadcrumb, the sorted children list and the empty state.

use super::Rustree;
use crate::format;
use crate::scan::Method;
use crate::tree::Tree;
use gpui::{ClickEvent, Context, Div, Stateful, div, prelude::*, px, uniform_list};
use std::ops::Range;
use winvski_ui::{self as ui, color, glyph};

const ROW_HEIGHT: f32 = 30.;
const LIST_WIDTH: f32 = 340.;

impl Rustree {
    pub(super) fn breadcrumb(&self, tree: &Tree, cx: &mut Context<Self>) -> impl IntoElement {
        let chain = tree.ancestry(self.current);
        let last = chain.len() - 1;
        let crumbs = chain.into_iter().enumerate().flat_map(|(i, ix)| {
            let separator = (i > 0).then(|| div().child("/").into_any_element());
            let name = tree.node(ix).name.to_string();
            // "C:\" reads as "C:" in a crumb line separated by slashes.
            let name = if i == 0 && name.len() == 3 { name.trim_end_matches('\\').to_string() } else { name };
            let crumb = div()
                .id(("crumb", ix as usize))
                .whitespace_nowrap()
                .cursor_pointer()
                .when(i == last, |d| d.text_color(color(ui::TEXT)))
                .hover(|s| s.text_color(color(ui::TEXT)))
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.open(ix, cx)))
                .child(name)
                .into_any_element();
            separator.into_iter().chain([crumb])
        });

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .pl(px(16.))
            .pr(px(8.))
            .pb(px(4.))
            .child(
                div()
                    .id("crumbs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .overflow_hidden()
                    .text_size(px(12.))
                    .text_color(color(ui::DIM))
                    .tooltip(ui::tip("Backspace or right-click to go up"))
                    .children(crumbs),
            )
            .child(
                ui::icon_button("open-in-explorer", glyph::FOLDER_OPEN, "Open in Explorer")
                    .on_click(cx.listener(|app, _: &ClickEvent, _, _| app.open_in_explorer())),
            )
    }

    pub(super) fn file_list(&self, tree: &Tree, cx: &mut Context<Self>) -> impl IntoElement {
        let count = tree.node(self.current).child_count as usize;
        div().flex().flex_col().flex_none().w(px(LIST_WIDTH)).h_full().child(
            uniform_list(
                "children",
                count,
                cx.processor(|app, range: Range<usize>, _, cx| {
                    let Some(tree) = app.tree().cloned() else { return Vec::new() };
                    let first = tree.node(app.current).first_child;
                    range.map(|i| app.list_row(&tree, first + i as u32, cx)).collect::<Vec<_>>()
                }),
            )
            .flex_1(),
        )
    }

    fn list_row(&self, tree: &Tree, ix: u32, cx: &mut Context<Self>) -> Stateful<Div> {
        let node = tree.node(ix);
        let hovered = self.hover == Some(ix);

        div()
            .id(("row", ix as usize))
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(ROW_HEIGHT))
            .pl(px(16.))
            .pr(px(12.))
            .rounded_r(px(6.))
            .text_size(px(12.5))
            .text_color(color(if node.is_dir { ui::TEXT } else { ui::MUTED }))
            .when(hovered, |d| d.bg(color(ui::RAISED)))
            .when(node.is_dir, |d| d.cursor_pointer())
            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                if app.tree().is_some_and(|t| t.node(ix).is_dir) {
                    app.open(ix, cx);
                }
            }))
            .on_hover(cx.listener(move |app, &entered: &bool, _, cx| {
                if entered {
                    app.set_hover(Some(ix), cx);
                } else if app.hover == Some(ix) {
                    app.set_hover(None, cx);
                }
            }))
            .child(div().flex_1().overflow_hidden().whitespace_nowrap().text_ellipsis().child(node.name.to_string()))
            .when(hovered, |d| {
                d.child(ui::icon_button(("reveal", ix as usize), glyph::FOLDER_OPEN, "Show in Explorer").on_click(
                    cx.listener(move |app, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        app.reveal_in_explorer(ix);
                    }),
                ))
            })
            .child(div().flex_none().font_family(ui::MONO).text_size(px(12.)).child(format::bytes(node.size)))
    }

    pub(super) fn empty_state(&self) -> impl IntoElement {
        let (title, subtitle) = match &self.scanning {
            Some(s) if !s.drive => ("Scanning…", "Walking the folder."),
            Some(s) => (
                "Scanning…",
                match s.progress.method() {
                    Method::Mft => "Reading the NTFS file table directly.",
                    Method::Walk => "Walking folders. Run as admin for the fast MFT scan.",
                },
            ),
            None if self.folder.is_some() => ("No scan yet", "Press Scan to scan the folder."),
            None => ("No scan yet", "Pick a drive and press Scan."),
        };
        ui::empty_state(title, subtitle)
    }
}
