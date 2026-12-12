//! The treemap canvas: layout caching, painting and hit-testing.

use super::Rustree;
use crate::colors::file_color;
use crate::tree::Tree;
use crate::treemap::{self, Cell, Rect};
use gpui::{
    App, Bounds, ContentMask, Context, Font, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels, Point, TextRun,
    Window, canvas, div, point, prelude::*, px, quad, size, transparent_black,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use winvski_ui::{self as ui, TEXT, WHITE, alpha, color};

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

        let (layout_cache, layout_tree) = (self.cells.clone(), tree.clone());
        let (paint_cache, paint_tree) = (self.cells.clone(), tree.clone());

        div()
            .id("treemap")
            .flex_1()
            .h_full()
            .child(
                canvas(
                    move |bounds, _, _| layout_cache.ensure(&layout_tree, folder, bounds),
                    move |_, (), window, cx| {
                        let font = Font { family: ui::font(), ..window.text_style().font() };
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
            .on_hover(cx.listener(|app, &entered: &bool, _, cx| {
                if !entered {
                    app.set_hover(None, cx);
                }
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
            self.cell(tree, cell);
        }
        // Label the direct children last, so nested cells don't paint over them.
        for cell in cells.iter().filter(|c| c.depth == 1) {
            let r = cell.rect;
            if r.w > 48. && r.h > 22. {
                let clip = Rect { x: r.x + 6., y: r.y + 2., w: r.w - 12., h: r.h - 4. };
                let name = tree.node(cell.node).name.to_string();
                self.text(name, alpha(WHITE, 0.9), 11., (r.x + 8., r.y + 5.), 15., clip);
            }
        }
        if let Some(r) = hovered {
            // A 1.5px outline 1px outside the cell.
            let out = 2.5;
            let r = Rect { x: r.x - out, y: r.y - out, w: r.w + 2. * out, h: r.h + 2. * out };
            self.window.paint_quad(quad(
                to_bounds(r),
                px(4.),
                transparent_black(),
                px(1.5),
                color(TEXT),
                Default::default(),
            ));
        }
    }

    /// A flat cell: the file's type colour, or a faint ground for a folder. Folder grounds stack,
    /// so nesting shows as slightly lighter areas where files are too small to draw.
    fn cell(&mut self, tree: &Tree, cell: &Cell) {
        let r = cell.rect;
        let fill = if cell.is_dir { alpha(WHITE, 0.03) } else { color(file_color(&tree.node(cell.node).name)) };
        // Nested files get a hairline of space around them so neighbours of one colour stay apart.
        let r = if cell.is_dir || cell.depth == 1 || r.w < 3. || r.h < 3. {
            r
        } else {
            Rect { x: r.x + 0.5, y: r.y + 0.5, w: r.w - 1., h: r.h - 1. }
        };
        let radius = if r.w > 12. && r.h > 12. {
            3.
        } else if r.w > 4. && r.h > 4. {
            1.
        } else {
            0.
        };
        self.window.paint_quad(quad(to_bounds(r), px(radius), fill, px(0.), transparent_black(), Default::default()));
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
