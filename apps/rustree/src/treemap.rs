//! Squarified, nested treemap layout (Bruls, Huizing & van Wijk).

use crate::tree::Tree;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

#[derive(Clone, Copy)]
pub struct Cell {
    pub rect: Rect,
    pub node: u32,
    pub is_dir: bool,
    /// 1 for the direct children of the folder on screen, 2 for theirs, and so on.
    pub depth: u16,
}

/// Space between the direct children of the folder on screen.
const TOP_GAP: f32 = 4.0;
/// Nodes smaller than this many px² are not drawn.
const MIN_AREA: f64 = 6.0;
/// Hard cap so a pathological tree cannot stall a frame.
const MAX_CELLS: usize = 120_000;

/// Lay out the contents of `root` inside `bounds`, recursing into folders.
/// Cells come out parents-first, so the last cell containing a point is the deepest.
pub fn layout(tree: &Tree, root: u32, bounds: Rect) -> Vec<Cell> {
    let mut cells = Vec::with_capacity(4096);
    // Outset by half a gap so the gaps between top-level cells don't also eat the outer edge.
    let half = TOP_GAP / 2.0;
    let bounds = Rect { x: bounds.x - half, y: bounds.y - half, w: bounds.w + TOP_GAP, h: bounds.h + TOP_GAP };
    lay_out_children(tree, root, bounds, 1, &mut cells);
    cells
}

fn lay_out_children(tree: &Tree, ix: u32, rect: Rect, depth: u16, cells: &mut Vec<Cell>) {
    let node = tree.node(ix);
    if node.size == 0 || rect.w < 1.0 || rect.h < 1.0 || cells.len() > MAX_CELLS {
        return;
    }
    let scale = (rect.w as f64 * rect.h as f64) / node.size as f64;
    // Children are sorted largest-first, so everything after the first tiny one is tiny too.
    let areas: Vec<f64> =
        tree.children(ix).iter().map(|k| k.size as f64 * scale).take_while(|&a| a >= MIN_AREA).collect();

    for (i, r) in squarify(&areas, rect).into_iter().enumerate() {
        let child_ix = node.first_child + i as u32;
        let child = tree.node(child_ix);
        let r = if depth == 1 { inset(r, TOP_GAP / 2.0) } else { r };
        if r.w < 1.0 || r.h < 1.0 {
            continue;
        }
        cells.push(Cell { rect: r, node: child_ix, is_dir: child.is_dir, depth });
        if child.is_dir && child.child_count > 0 && r.w > 4.0 && r.h > 4.0 {
            lay_out_children(tree, child_ix, inset(r, 1.0), depth + 1, cells);
        }
    }
}

fn inset(r: Rect, by: f32) -> Rect {
    let (dx, dy) = (by.min(r.w / 4.0), by.min(r.h / 4.0));
    Rect { x: r.x + dx, y: r.y + dy, w: r.w - 2.0 * dx, h: r.h - 2.0 * dy }
}

/// Split `rect` into one rectangle per area (sorted descending), keeping aspect
/// ratios close to 1. Areas may sum to less than the rect; the rest stays empty.
fn squarify(areas: &[f64], rect: Rect) -> Vec<Rect> {
    let mut out = Vec::with_capacity(areas.len());
    let (mut x, mut y, mut w, mut h) = (rect.x as f64, rect.y as f64, rect.w as f64, rect.h as f64);
    let mut i = 0;
    while i < areas.len() {
        // Grow the current row while that makes its worst aspect ratio better.
        let side = w.min(h).max(1e-6);
        let mut end = i + 1;
        let mut sum = areas[i];
        let mut worst = worst_ratio(areas[i], areas[i], sum, side);
        while end < areas.len() {
            let next = worst_ratio(areas[i], areas[end], sum + areas[end], side);
            if next > worst {
                break;
            }
            worst = next;
            sum += areas[end];
            end += 1;
        }

        let row = &areas[i..end];
        if w >= h {
            let strip = (sum / h).min(w);
            let mut yy = y;
            for a in row {
                out.push(Rect { x: x as f32, y: yy as f32, w: strip as f32, h: (a / strip) as f32 });
                yy += a / strip;
            }
            x += strip;
            w -= strip;
        } else {
            let strip = (sum / w).min(h);
            let mut xx = x;
            for a in row {
                out.push(Rect { x: xx as f32, y: y as f32, w: (a / strip) as f32, h: strip as f32 });
                xx += a / strip;
            }
            y += strip;
            h -= strip;
        }
        i = end;
    }
    out
}

/// Worst aspect ratio of a row with the given largest/smallest areas and sum.
fn worst_ratio(largest: f64, smallest: f64, sum: f64, side: f64) -> f64 {
    let (s2, w2) = (sum * sum, side * side);
    (w2 * largest / s2).max(s2 / (w2 * smallest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squarify_fills_the_rect_exactly() {
        let rect = Rect { x: 0.0, y: 0.0, w: 600.0, h: 400.0 };
        let areas = [96_000.0, 48_000.0, 36_000.0, 24_000.0, 12_000.0, 12_000.0, 6_000.0, 3_000.0, 2_000.0, 1_000.0];
        let rects = squarify(&areas, rect);
        assert_eq!(rects.len(), areas.len());
        for (r, a) in rects.iter().zip(areas) {
            assert!(((r.w * r.h) as f64 - a).abs() < 1.0, "{r:?} should cover {a}");
            assert!(r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= 600.01 && r.y + r.h <= 400.01);
        }
    }
}
