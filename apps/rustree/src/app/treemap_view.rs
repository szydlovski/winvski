//! The treemap canvas: layout caching, painting and hit-testing.

use super::Rustree;
use crate::format;
use crate::theme::*;
use crate::tree::Tree;
use crate::treemap::{self, Cell, HEADER_H, Rect};
use gpui::{
    App, Bounds, ContentMask, Context, Font, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, TextRun,
    Window, canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px, quad, size,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

/// Layout of the last painted frame, shared between paint and mouse handlers.
/// Recomputed only when the folder or the canvas bounds change.
#[derive(Clone, Default)]
pub struct CellCache(Rc<RefCell<CachedLayout>>);

#[derive(Default)]
struct CachedLayout {
    key: Option<(u32, Bounds<Pixels>)>,
    cells: Vec<Cell>,
}

impl CellCache {
    pub fn invalidate(&self) {
        self.0.borrow_mut().key = None;
    }

    fn ensure(&self, tree: &Tree, folder: u32, bounds: Bounds<Pixels>) {
        let mut cache = self.0.borrow_mut();
        if cache.key != Some((folder, bounds)) {
            cache.cells = treemap::layout(tree, folder, to_rect(bounds));
            cache.key = Some((folder, bounds));
        }
    }

    /// Deepest node under `pos`.
    fn hit(&self, pos: Point<Pixels>) -> Option<u32> {
        let (x, y) = (f32::from(pos.x), f32::from(pos.y));
        self.0.borrow().cells.iter().rev().find(|c| c.rect.contains(x, y)).map(|c| c.node)
    }
}

impl Rustree {
    pub(super) fn treemap(&self, tree: &Arc<Tree>, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = self.current;
        let hover = self.hover;
        let family = self.ui_font.clone();

        let (layout_cache, layout_tree) = (self.cells.clone(), tree.clone());
        let (paint_cache, paint_tree) = (self.cells.clone(), tree.clone());

        div()
            .id("treemap")
            .flex_1()
            .h_full()
            .p(px(8.))
            .child(
                canvas(
                    move |bounds, _, _| layout_cache.ensure(&layout_tree, folder, bounds),
                    move |_, (), window, cx| {
                        let font = Font { family: family.clone(), ..window.text_style().font() };
                        let painter = Painter { font, window, cx };
                        painter.paint(&paint_tree, &paint_cache.0.borrow().cells, hover);
                    },
                )
                .size_full(),
            )
            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, _, cx| {
                let hit = app.cells.hit(e.position);
                app.set_hover(hit, cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, e: &MouseDownEvent, _, cx| {
                    let Some(ix) = app.cells.hit(e.position) else { return };
                    if e.modifiers.control {
                        app.reveal_in_explorer(ix);
                    } else {
                        app.open(ix, cx);
                    }
                }),
            )
            .on_mouse_down(MouseButton::Right, cx.listener(|app, _: &MouseDownEvent, _, cx| app.go_up(cx)))
    }
}

struct Painter<'a> {
    font: Font,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Painter<'_> {
    fn paint(mut self, tree: &Tree, cells: &[Cell], hover: Option<u32>) {
        let mut hovered = None;
        for cell in cells {
            if Some(cell.node) == hover {
                hovered = Some(cell.rect);
            }
            if cell.is_dir {
                self.folder(tree, cell);
            } else {
                self.file(tree, cell);
            }
        }
        if let Some(r) = hovered {
            self.window.paint_quad(quad(
                to_bounds(r),
                px(3.),
                alpha(WHITE, 0.10),
                px(1.5),
                alpha(WHITE, 0.95),
                Default::default(),
            ));
        }
    }

    fn folder(&mut self, tree: &Tree, cell: &Cell) {
        let r = cell.rect;
        let radius = if r.w > 8. && r.h > 8. { 3. } else { 0. };
        let border = if r.w > 3. && r.h > 3. { 1. } else { 0. };
        self.window.paint_quad(quad(
            to_bounds(r),
            px(radius),
            alpha(WHITE, 0.028),
            px(border),
            alpha(WHITE, 0.075),
            Default::default(),
        ));

        if cell.header {
            let node = tree.node(cell.node);
            let title = format!("{}  ·  {}", node.name, format::bytes(node.size));
            let clip = Rect { x: r.x + 6., y: r.y, w: (r.w - 12.).max(0.), h: HEADER_H };
            self.text(title, alpha(0xD0D0D0, 0.9), 11., (r.x + 6., r.y + 1.5), HEADER_H - 3., clip);
        }
    }

    fn file(&mut self, tree: &Tree, cell: &Cell) {
        let r = cell.rect;
        let node = tree.node(cell.node);
        let hue = file_color(&node.name);
        let radius = if r.w > 8. && r.h > 8. { 2. } else { 0. };
        let border = if r.w > 3. && r.h > 3. { 1. } else { 0. };
        let fill =
            linear_gradient(160., linear_color_stop(alpha(hue, 0.92), 0.), linear_color_stop(alpha(hue, 0.62), 1.));
        self.window.paint_quad(quad(
            to_bounds(r),
            px(radius),
            fill,
            px(border),
            alpha(BLACK, 0.45),
            Default::default(),
        ));

        if r.w > 64. && r.h > 22. {
            let clip = Rect { x: r.x + 5., y: r.y + 3., w: r.w - 10., h: r.h - 6. };
            self.text(node.name.to_string(), alpha(WHITE, 0.92), 11., (r.x + 6., r.y + 4.), 14., clip);
            if r.h > 38. {
                self.text(format::bytes(node.size), alpha(WHITE, 0.6), 10.5, (r.x + 6., r.y + 18.), 14., clip);
            }
        }
    }

    fn text(&mut self, text: String, color: Hsla, font_size: f32, (x, y): (f32, f32), line_height: f32, clip: Rect) {
        let run = TextRun {
            len: text.len(),
            font: self.font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = self.window.text_system().shape_line(text.into(), px(font_size), &[run], None);
        let cx = &mut *self.cx;
        self.window.with_content_mask(Some(ContentMask { bounds: to_bounds(clip) }), |window| {
            // Painting only fails if the glyph atlas is exhausted; skipping a label is fine.
            line.paint(point(px(x), px(y)), px(line_height), window, cx).ok();
        });
    }
}

fn to_rect(b: Bounds<Pixels>) -> Rect {
    Rect { x: f32::from(b.origin.x), y: f32::from(b.origin.y), w: f32::from(b.size.width), h: f32::from(b.size.height) }
}

fn to_bounds(r: Rect) -> Bounds<Pixels> {
    Bounds { origin: point(px(r.x), px(r.y)), size: size(px(r.w), px(r.h)) }
}
