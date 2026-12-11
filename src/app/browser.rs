//! Breadcrumb, the sorted children list, the status bar and the empty state.

use super::Rustree;
use crate::format;
use crate::scan::Method;
use crate::theme::*;
use crate::tree::{Node, ROOT, Tree};
use gpui::{ClickEvent, Context, Div, FontWeight, Stateful, div, prelude::*, px, relative, uniform_list};
use std::ops::Range;

const ROW_HEIGHT: f32 = 30.;

impl Rustree {
    pub(super) fn breadcrumb(&self, tree: &Tree, cx: &mut Context<Self>) -> impl IntoElement {
        let up = div()
            .id("up")
            .flex()
            .items_center()
            .justify_center()
            .size(px(24.))
            .rounded(px(6.))
            .font_family(ICONS)
            .text_size(px(11.))
            .text_color(color(if self.current == ROOT { DIM } else { TEXT }))
            .hover(|s| s.bg(alpha(WHITE, 0.06)))
            .cursor_pointer()
            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.go_up(cx)))
            .child(glyph::UP);

        let chain = tree.ancestry(self.current);
        let last = chain.len() - 1;
        let crumbs = chain.into_iter().enumerate().flat_map(|(i, ix)| {
            let separator =
                (i > 0).then(|| div().text_size(px(12.)).text_color(color(DIM)).child("/").into_any_element());
            let crumb = div()
                .id(("crumb", ix as usize))
                .px(px(6.))
                .py(px(2.))
                .rounded(px(5.))
                .text_size(px(12.))
                .whitespace_nowrap()
                .text_color(color(if i == last { TEXT } else { MUTED }))
                .hover(|s| s.bg(alpha(WHITE, 0.06)).text_color(color(TEXT)))
                .cursor_pointer()
                .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| app.open(ix, cx)))
                .child(tree.node(ix).name.to_string())
                .into_any_element();
            separator.into_iter().chain([crumb])
        });

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(36.))
            .px(px(12.))
            .border_b_1()
            .border_color(color(BORDER))
            .child(up)
            .child(div().flex().flex_1().items_center().gap(px(4.)).overflow_hidden().children(crumbs))
            .child(
                div()
                    .id("open-in-explorer")
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .h(px(24.))
                    .px(px(8.))
                    .rounded(px(6.))
                    .text_size(px(12.))
                    .text_color(color(MUTED))
                    .hover(|s| s.bg(alpha(WHITE, 0.06)).text_color(color(TEXT)))
                    .cursor_pointer()
                    .on_click(cx.listener(|app, _: &ClickEvent, _, _| app.open_in_explorer()))
                    .child(div().font_family(ICONS).text_size(px(12.)).child(glyph::FOLDER_OPEN))
                    .child("Open in Explorer"),
            )
    }

    pub(super) fn file_list(&self, tree: &Tree, cx: &mut Context<Self>) -> impl IntoElement {
        let count = tree.node(self.current).child_count as usize;
        div().flex().flex_col().flex_none().w(px(360.)).h_full().border_r_1().border_color(color(BORDER)).child(
            uniform_list(
                "children",
                count,
                cx.processor(|app, range: Range<usize>, _, cx| {
                    let Some(tree) = app.tree().cloned() else { return Vec::new() };
                    let parent = tree.node(app.current);
                    let (first, size) = (parent.first_child, parent.size);
                    range.map(|i| app.list_row(&tree, first + i as u32, size, cx)).collect::<Vec<_>>()
                }),
            )
            .flex_1(),
        )
    }

    fn list_row(&self, tree: &Tree, ix: u32, parent_size: u64, cx: &mut Context<Self>) -> Stateful<Div> {
        let node = tree.node(ix);
        let share = node.size as f32 / parent_size.max(1) as f32;
        let tint = node_color(node);
        let hovered = self.hover == Some(ix);

        div()
            .id(("row", ix as usize))
            .relative()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(ROW_HEIGHT))
            .px(px(12.))
            .when(hovered, |d| d.bg(alpha(WHITE, 0.05)))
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
            // Share of the parent, as a hairline along the bottom of the row.
            .child(
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .h(px(2.))
                    .w(relative(share))
                    .bg(alpha(tint, if node.is_dir { 0.7 } else { 0.6 })),
            )
            .child(div().flex_none().size(px(8.)).map(|d| {
                if node.is_dir {
                    d.rounded(px(2.)).border_1().border_color(color(0xBDBDBD))
                } else {
                    d.rounded_full().bg(color(tint))
                }
            }))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(12.5))
                    .text_color(color(if node.is_dir { TEXT } else { TEXT_SOFT }))
                    .child(node.name.to_string()),
            )
            // Share of the parent; swapped for a "Show in Explorer" button on hover.
            .child(div().flex_none().w(px(44.)).flex().justify_end().map(|d| {
                if hovered {
                    d.child(
                        div()
                            .id(("reveal", ix as usize))
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(22.))
                            .rounded(px(5.))
                            .font_family(ICONS)
                            .text_size(px(12.))
                            .text_color(color(MUTED))
                            .hover(|s| s.bg(alpha(WHITE, 0.08)).text_color(color(TEXT)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                app.reveal_in_explorer(ix);
                            }))
                            .child(glyph::FOLDER_OPEN),
                    )
                } else {
                    d.font_family(MONO).text_size(px(11.)).text_color(color(DIM)).child(format!("{:.1}%", share * 100.))
                }
            }))
            .child(
                div()
                    .flex_none()
                    .w(px(72.))
                    .flex()
                    .justify_end()
                    .font_family(MONO)
                    .text_size(px(12.))
                    .child(format::bytes(node.size)),
            )
    }

    pub(super) fn status_bar(&self) -> impl IntoElement {
        let text = match (self.tree(), self.hover) {
            (Some(tree), Some(ix)) => {
                let node = tree.node(ix);
                let share = node.size as f64 / tree.root().size.max(1) as f64 * 100.;
                let files =
                    if node.is_dir { format!("  ·  {} files", format::count(node.items)) } else { String::new() };
                format!("{}  ·  {}  ·  {share:.2}% of disk{files}", tree.full_path(ix), format::bytes(node.size))
            }
            (Some(_), None) => {
                "Click a folder to zoom in  ·  right-click to go up  ·  Ctrl+click to show in Explorer".into()
            }
            (None, _) => String::new(),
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
            .text_color(color(MUTED))
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .child(text)
    }

    pub(super) fn empty_state(&self) -> impl IntoElement {
        let (title, subtitle) = if let Some(scanning) = &self.scanning {
            let subtitle = match scanning.progress.method() {
                Method::Mft => "Reading the NTFS file table directly.",
                Method::Walk => "Walking folders. Run as admin for the fast MFT scan.",
            };
            ("Scanning…", subtitle)
        } else {
            ("No scan yet", "Pick a drive above and hit Scan.")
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

/// Folders use the accent; files their type color.
fn node_color(node: &Node) -> u32 {
    if node.is_dir { ACCENT } else { file_color(&node.name) }
}
