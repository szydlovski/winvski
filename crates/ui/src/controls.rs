//! Buttons, chips, checkboxes, tooltips, fields and progress.

use crate::*;
use gpui::{
    Animation, AnimationExt, AnyElement, AnyView, App, AppContext, Context, Div, ElementId, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, pulsating_between, px, relative,
};
use std::time::Duration;

/// Button styles. Every app uses these and nothing else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// White, for the one main action on screen (Scan, Open, Update all).
    Primary,
    /// Outlined, for everything else (Cancel, Install, Kill).
    Secondary,
    /// Outlined in red, for a destructive action that is ready but not armed.
    Danger,
    /// Solid red: the first click armed it, the next one acts. Pair with [`pulse`].
    Armed,
    /// Greyed out; ignores clicks.
    Disabled,
}

/// Button sizes: regular (32px, 13px text) and small (28px, 12px text).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Size {
    Regular,
    Small,
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: Kind, size: Size) -> Stateful<Div> {
    let (h, pad, text) = match size {
        Size::Regular => (32., 16., 13.),
        Size::Small => (28., 12., 12.),
    };
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .h(px(h))
        .px(px(pad))
        .rounded(px(8.))
        .text_size(px(text))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label.into());
    match kind {
        Kind::Primary => base
            .bg(color(TEXT))
            .text_color(color(BG))
            .cursor_pointer()
            .hover(|s| s.bg(color(WHITE)))
            .active(|s| s.opacity(0.85)),
        Kind::Secondary => base
            .border_1()
            .border_color(color(LINE))
            .text_color(color(TEXT))
            .cursor_pointer()
            .hover(|s| s.bg(color(RAISED)).border_color(color(LINE_STRONG))),
        Kind::Danger => base
            .border_1()
            .border_color(alpha(DANGER, 0.35))
            .text_color(color(DANGER))
            .cursor_pointer()
            .hover(|s| s.bg(alpha(DANGER, 0.12)).border_color(alpha(DANGER, 0.6))),
        Kind::Armed => base.bg(color(DANGER)).text_color(color(WHITE)).cursor_pointer(),
        Kind::Disabled => base.bg(color(RAISED)).text_color(color(DIM)),
    }
}

/// Pulse an armed button so it reads as "waiting for you". Pass `on: false` to leave it still.
pub fn pulse(mut el: Stateful<Div>, on: bool) -> AnyElement {
    if on {
        let id = el.interactivity().element_id.clone().unwrap_or_else(|| "pulse".into());
        el.with_animation(
            id,
            Animation::new(Duration::from_millis(700)).repeat().with_easing(pulsating_between(0.75, 1.)),
            |el, delta| el.opacity(delta),
        )
        .into_any_element()
    } else {
        el.into_any_element()
    }
}

/// A quiet text action ("Show in Explorer", "Excludes"): muted, brightens on hover.
pub fn link(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .text_size(px(12.5))
        .text_color(color(MUTED))
        .cursor_pointer()
        .hover(|s| s.text_color(color(TEXT)))
        .child(label.into())
}

/// A 24px icon button with a tooltip.
pub fn icon_button(id: impl Into<ElementId>, icon: &'static str, tooltip: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(24.))
        .rounded(px(6.))
        .font_family(ICONS)
        .text_size(px(12.))
        .text_color(color(MUTED))
        .cursor_pointer()
        .hover(|s| s.bg(color(RAISED_HOVER)).text_color(color(TEXT)))
        .tooltip(tip(tooltip))
        .child(icon)
}

/// A tooltip builder for `.tooltip(...)`. Shortcuts belong here, not in the status bar.
pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font_family(font())
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(color(0x1A1A1A))
            .border_1()
            .border_color(color(LINE))
            .text_size(px(11.5))
            .text_color(color(TEXT_SOFT))
            .child(self.0.clone())
    }
}

/// Checkbox states.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Check {
    Off,
    On,
    /// Some of the rows it stands for are selected.
    Some,
    /// Can't be selected right now (a protected row): a faint empty box.
    Inert,
}

/// A 15px checkbox. Neutral, not red: selecting is not deleting yet.
pub fn checkbox(state: Check) -> Div {
    let base = div().flex().flex_none().items_center().justify_center().size(px(15.)).rounded(px(4.));
    match state {
        Check::Off => base.border_1().border_color(color(LINE_STRONG)),
        Check::Inert => base.border_1().border_color(color(LINE)),
        Check::On => {
            base.bg(color(TEXT)).text_color(color(BG)).font_family(ICONS).text_size(px(10.)).child(glyph::CHECK)
        }
        Check::Some => base.border_1().border_color(color(TEXT)).child(div().w(px(7.)).h(px(2.)).bg(color(TEXT))),
    }
}

/// A pill-shaped tag: 11px text on a 12% tint of `hex`. Pass `None` for a neutral outlined chip.
pub fn chip(label: impl Into<SharedString>, hex: Option<u32>) -> Div {
    let base = div().flex_none().px(px(8.)).py(px(1.)).rounded_full().text_size(px(11.)).whitespace_nowrap();
    match hex {
        Some(hex) => base.bg(alpha(hex, 0.12)).text_color(color(hex)),
        None => base.border_1().border_color(color(LINE_STRONG)).text_color(color(TEXT_SOFT)),
    }
    .child(label.into())
}

/// One option of a segmented control ("Any · 3 mo · 6 mo · 1 yr").
pub fn segment(id: impl Into<ElementId>, label: impl Into<SharedString>, selected: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(10.))
        .py(px(4.))
        .rounded(px(6.))
        .text_size(px(12.))
        .cursor_pointer()
        .map(|d| if selected { d.bg(color(RAISED_HOVER)).text_color(color(TEXT)) } else { d.text_color(color(MUTED)) })
        .hover(|s| s.text_color(color(TEXT)))
        .child(label.into())
}

/// A single-line search/filter field, drawn (apps feed it keys from their root `on_key`).
/// `accent` colours the caret when focused.
pub fn search_field(value: &str, placeholder: &'static str, focused: bool, accent: u32) -> Div {
    let empty = value.is_empty();
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.))
        .h(px(30.))
        .px(px(10.))
        .rounded(px(8.))
        .bg(color(RAISED))
        .child(div().font_family(ICONS).text_size(px(11.)).text_color(color(DIM)).child(glyph::SEARCH))
        .child(
            div()
                .flex()
                .flex_1()
                .items_center()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_size(px(12.5))
                .when(!empty, |d| d.child(value.to_string()))
                .when(focused, |d| d.child(div().w(px(1.5)).h(px(14.)).ml(px(1.)).bg(color(accent))))
                .when(empty, |d| d.child(div().text_color(color(DIM)).child(placeholder))),
        )
}

/// A 2px progress line in the app's gradient. `fraction` None draws a dim full-width bar for
/// work whose length isn't known.
pub fn progress(tool: Tool, fraction: Option<f32>) -> Div {
    let (from, to) = tool.gradient();
    div().h(px(2.)).w_full().bg(color(RAISED)).child(match fraction {
        Some(f) => div().h_full().w(relative(f.clamp(0., 1.))).bg(gradient(90., from, to)),
        None => div().h_full().w_full().bg(alpha(from, 0.35)),
    })
}

/// The centred empty state: a 20px title over a muted line.
pub fn empty_state(title: impl Into<SharedString>, subtitle: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(8.))
        .child(div().text_size(px(20.)).font_weight(FontWeight::SEMIBOLD).child(title.into()))
        .child(div().text_size(px(13.)).text_color(color(MUTED)).child(subtitle.into()))
}
