//! App marks: each tool has its own shape, filled with its own gradient.
//!
//! Shapes are drawn on a 16-unit grid and scaled. They match `tools/make_icons.py`, which draws the
//! same shapes into each app's `.ico`.
//!
//! - rustree: a treemap (three blocks)
//! - portkilla: a lightning bolt
//! - depsterminator: three bars, each shorter than the last
//! - winvski: a 2×2 grid, one tile per sibling's gradient

use crate::{MUTED, TILE, TILE_RAISED, Tool, color, gradient, mix};
use gpui::{Div, FontWeight, ParentElement, Path, Styled, canvas, div, point, px};

/// `(x, y, w, h, radius)` in grid units.
type Block = (f32, f32, f32, f32, f32);

const RUSTREE: [Block; 3] = [(1., 1., 8., 14., 1.4), (10., 1., 5., 8., 1.4), (10., 10., 5., 5., 1.4)];
const DEPSTERMINATOR: [Block; 3] = [(1., 1.5, 14., 3.2, 1.6), (1., 6.4, 9.5, 3.2, 1.6), (1., 11.3, 5., 3.2, 1.6)];
const WINVSKI: [Block; 4] =
    [(1., 1., 6., 6., 1.6), (9., 1., 6., 6., 1.6), (1., 9., 6., 6., 1.6), (9., 9., 6., 6., 1.6)];
/// The bolt, split at its two inner corners into two convex halves.
const BOLT: [[(f32, f32); 4]; 2] =
    [[(9.6, 0.8), (2.6, 9.2), (7.2, 9.2), (8.6, 6.6)], [(7.2, 9.2), (6.0, 15.2), (13.4, 6.6), (8.6, 6.6)]];

/// The app's mark at `size` px square.
pub fn mark(tool: Tool, size: f32) -> Div {
    let u = size / 16.;
    let base = div().flex_none().relative().size(px(size));
    match tool {
        Tool::Rustree => blocks(base, &RUSTREE, u, |_| Tool::Rustree.gradient()),
        Tool::Depsterminator => blocks(base, &DEPSTERMINATOR, u, |_| Tool::Depsterminator.gradient()),
        Tool::Winvski => blocks(base, &WINVSKI, u, |i| {
            [Tool::Rustree, Tool::Portkilla, Tool::Depsterminator, Tool::Winvski][i].gradient()
        }),
        Tool::Portkilla => base.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let (from, to) = Tool::Portkilla.gradient();
                    // The bolt sits in the middle of the diagonal, so stretch the gradient over the
                    // bolt itself; otherwise both halves get mid-gradient lavender.
                    let (lo, hi) = span(BOLT.iter().flatten().map(|p| p.0 + p.1));
                    for half in BOLT {
                        let at = |(x, y): (f32, f32)| point(bounds.origin.x + px(x * u), bounds.origin.y + px(y * u));
                        let mut path = Path::new(at(half[0]));
                        for p in &half[1..] {
                            path.line_to(at(*p));
                        }
                        let (a, b) = span(half.iter().map(|p| p.0 + p.1));
                        let (t0, t1) = ((a - lo) / (hi - lo), (b - lo) / (hi - lo));
                        window.paint_path(path, gradient(135., mix(from, to, t0), mix(from, to, t1)));
                    }
                },
            )
            .size_full(),
        ),
    }
}

/// Position each block absolutely, with the slice of the gradient that falls on it, so the blocks
/// read as one gradient running from the top-left corner to the bottom-right.
fn blocks(base: Div, blocks: &[Block], u: f32, colors: impl Fn(usize) -> (u32, u32)) -> Div {
    let single = blocks.len() < 4;
    base.children(blocks.iter().enumerate().map(|(i, &(x, y, w, h, r))| {
        let (from, to) = colors(i);
        let (t0, t1) = if single { ((x + y) / 32., (x + w + y + h) / 32.) } else { (0., 1.) };
        div().absolute().left(px(x * u)).top(px(y * u)).w(px(w * u)).h(px(h * u)).rounded(px(r * u)).bg(gradient(
            135.,
            mix(from, to, t0),
            mix(from, to, t1),
        ))
    }))
}

/// Where a shape starts and ends along the top-left to bottom-right diagonal (x + y over 32).
fn span(sums: impl Iterator<Item = f32>) -> (f32, f32) {
    let (lo, hi) = sums.fold((f32::MAX, f32::MIN), |(lo, hi), s| (lo.min(s), hi.max(s)));
    (lo / 32., hi / 32.)
}

/// The mark on a rounded dark tile, as used for app icons inside the manager.
pub fn mark_tile(tool: Tool, size: f32, raised: bool) -> Div {
    tile(size, raised).child(mark(tool, (size * 0.55).round()))
}

/// A tile for something without a mark (a catalog entry that isn't one of the apps): its initial.
pub fn letter_tile(name: &str, size: f32, raised: bool) -> Div {
    tile(size, raised)
        .text_size(px((size * 0.4).round()))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(MUTED))
        .child(name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default())
}

fn tile(size: f32, raised: bool) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(size * 0.24))
        .bg(color(if raised { TILE_RAISED } else { TILE }))
}
