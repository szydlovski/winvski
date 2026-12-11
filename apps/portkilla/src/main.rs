#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod sys;

use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Application, Bounds, BoxShadow, Context, ElementId,
    FocusHandle, FontWeight, Hsla, KeyDownEvent, MouseButton, SharedString, TitlebarOptions,
    Window, WindowBackgroundAppearance, WindowBounds, WindowOptions, div, linear_color_stop,
    linear_gradient, point, prelude::*, pulsating_between, px, rgb, size,
};

use sys::Owner;

// ---------------------------------------------------------------------------
// Look
// ---------------------------------------------------------------------------

const UI_FONT: &str = "Segoe UI";
const MONO_FONT: &str = "Cascadia Mono";
const ICON_FONT: &str = "Segoe Fluent Icons";

const BG_TOP: u32 = 0x0d0f1a;
const BG_BOTTOM: u32 = 0x140e24;
const TEXT: u32 = 0xeef0ff;
const MUTED: u32 = 0x8a8fb3;
const CYAN: u32 = 0x22d3ee;
const PINK: u32 = 0xf472b6;
const RED: u32 = 0xff4d6d;
const GREEN: u32 = 0x34d399;
const AMBER: u32 = 0xfbbf24;

const ICON_BOLT: &str = "\u{E945}";
const ICON_CLOSE: &str = "\u{E8BB}";
const ICON_MIN: &str = "\u{E921}";

const WINDOW_W: f32 = 360.;
const WINDOW_H: f32 = 420.;

fn c(hex: u32, alpha: f32) -> Hsla {
    let mut color: Hsla = rgb(hex).into();
    color.a = alpha;
    color
}

fn glow(hex: u32, alpha: f32, blur: f32) -> BoxShadow {
    BoxShadow {
        color: c(hex, alpha),
        offset: point(px(0.), px(0.)),
        blur_radius: px(blur),
        spread_radius: px(0.),
    }
}

fn icon(code: &'static str) -> gpui::Div {
    div().font_family(ICON_FONT).child(code)
}

fn blink(id: &'static str, el: gpui::Div) -> impl IntoElement {
    el.with_animation(
        id,
        Animation::new(Duration::from_millis(1100)).repeat(),
        |el, t| el.opacity(if t < 0.55 { 1. } else { 0. }),
    )
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

struct PortKilla {
    focus: FocusHandle,
    input: String,
    owners: Vec<Owner>,
    scan_error: Option<String>,
    /// Transient message (text, is_error), cleared after a few seconds.
    status: Option<(SharedString, bool)>,
    status_generation: u64,
    /// PID whose kill button was clicked once and is waiting for confirmation.
    armed: Option<u32>,
    arm_generation: u64,
    elevated: bool,
}

impl PortKilla {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);

        // Keep the list live while a port is entered.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let alive = this
                    .update(cx, |view, cx| {
                        if view.port().is_some() {
                            view.rescan(cx);
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        Self {
            focus,
            input: String::new(),
            owners: Vec::new(),
            scan_error: None,
            status: None,
            status_generation: 0,
            armed: None,
            arm_generation: 0,
            elevated: sys::is_elevated(),
        }
    }

    fn port(&self) -> Option<u16> {
        self.input.parse::<u16>().ok().filter(|p| *p > 0)
    }

    fn set_input(&mut self, value: String, cx: &mut Context<Self>) {
        if value == self.input {
            return;
        }
        self.input = value;
        self.armed = None;
        self.rescan(cx);
    }

    fn flash(&mut self, text: impl Into<SharedString>, is_error: bool, cx: &mut Context<Self>) {
        self.status = Some((text.into(), is_error));
        self.status_generation += 1;
        let generation = self.status_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            this.update(cx, |view, cx| {
                if view.status_generation == generation {
                    view.status = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        match self.port() {
            Some(port) => match sys::find_owners(port) {
                Ok(owners) => {
                    if let Some(pid) = self.armed
                        && !owners.iter().any(|o| o.pid == pid)
                    {
                        self.armed = None;
                    }
                    self.owners = owners;
                    self.scan_error = None;
                }
                Err(e) => {
                    self.owners.clear();
                    self.scan_error = Some(e);
                }
            },
            None => {
                self.owners.clear();
                self.scan_error = None;
            }
        }
        cx.notify();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let ctrl = ks.modifiers.control || ks.modifiers.platform;
        match ks.key.as_str() {
            "backspace" => {
                let mut next = self.input.clone();
                if ctrl {
                    next.clear();
                } else {
                    next.pop();
                }
                self.set_input(next, cx);
            }
            "escape" | "delete" => self.set_input(String::new(), cx),
            "enter" => self.rescan(cx),
            "up" | "down" => {
                let current = self.input.parse::<u32>().unwrap_or(0);
                let next = if ks.key == "up" {
                    (current + 1).min(65535)
                } else {
                    current.saturating_sub(1).max(1)
                };
                self.set_input(next.to_string(), cx);
            }
            "v" if ctrl => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let digits: String = text
                        .rsplit(':') // "localhost:3000" pastes as 3000
                        .next()
                        .unwrap_or("")
                        .chars()
                        .filter(|ch| ch.is_ascii_digit())
                        .take(5)
                        .collect();
                    if digits.parse::<u32>().is_ok_and(|p| p <= 65535) {
                        self.set_input(digits, cx);
                    }
                }
            }
            key if !ctrl && !ks.modifiers.alt && key.len() == 1 => {
                let ch = key.chars().next().unwrap();
                if ch.is_ascii_digit() {
                    let mut next = if self.input == "0" {
                        String::new()
                    } else {
                        self.input.clone()
                    };
                    next.push(ch);
                    if next.parse::<u32>().is_ok_and(|p| p <= 65535) {
                        self.set_input(next, cx);
                    }
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn kill_clicked(&mut self, pid: u32, cx: &mut Context<Self>) {
        if self.armed != Some(pid) {
            // First click arms; it disarms itself after a moment.
            self.armed = Some(pid);
            self.arm_generation += 1;
            let generation = self.arm_generation;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                this.update(cx, |view, cx| {
                    if view.arm_generation == generation {
                        view.armed = None;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
            cx.notify();
            return;
        }

        self.armed = None;
        let name = self
            .owners
            .iter()
            .find(|o| o.pid == pid)
            .map(|o| o.name.trim_end_matches(".exe").to_string())
            .unwrap_or_else(|| "process".into());
        match sys::kill(pid) {
            Ok(()) => self.flash(format!("killed {name}"), false, cx),
            Err(e) => self.flash(e, true, cx),
        }
        self.rescan(cx);
    }

    // -----------------------------------------------------------------------
    // View
    // -----------------------------------------------------------------------

    fn titlebar(&self) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .h(px(40.))
            .child(
                // Drag handle: everything left of the buttons.
                div()
                    .id("drag")
                    .flex()
                    .flex_1()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(16.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                        sys::begin_window_drag();
                    })
                    .child(
                        icon(ICON_BOLT)
                            .text_size(px(12.))
                            .text_color(c(PINK, 0.9)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(MUTED, 0.8))
                            .child("portkilla"),
                    ),
            )
            .child(chrome_button("min", ICON_MIN, false).on_click(|_, window, _| {
                window.minimize_window();
            }))
            .child(chrome_button("close", ICON_CLOSE, true).on_click(|_, _, cx| cx.quit()))
    }

    fn port_field(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let empty = self.input.is_empty();
        let busy = !self.owners.is_empty();
        let accent = if busy { PINK } else { CYAN };
        let caret = || {
            div()
                .w(px(2.))
                .h(px(44.))
                .rounded(px(1.))
                .bg(c(accent, 1.))
                .shadow(vec![glow(accent, 0.9, 8.)])
        };

        div()
            .id("port")
            .flex()
            .flex_col()
            .gap(px(6.))
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|view, _, window, cx| {
                    window.focus(&view.focus);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(px(64.))
                    .font_family(MONO_FONT)
                    .text_size(px(52.))
                    .font_weight(FontWeight::BOLD)
                    .when(focused && empty, |d| d.child(blink("caret0", caret().mr(px(4.)))))
                    .child(
                        div()
                            .text_color(if empty { c(MUTED, 0.18) } else { c(TEXT, 1.) })
                            .child(if empty { "port".to_string() } else { self.input.clone() }),
                    )
                    .when(focused && !empty, |d| d.child(blink("caret", caret().ml(px(4.))))),
            )
            .child(
                div().h(px(2.)).rounded(px(1.)).bg(linear_gradient(
                    90.,
                    linear_color_stop(c(CYAN, if focused { 0.8 } else { 0.25 }), 0.),
                    linear_color_stop(c(PINK, if focused { 0.8 } else { 0.25 }), 1.),
                )),
            )
    }

    fn results(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if self.port().is_none() {
            return div().into_any_element();
        }

        if let Some(error) = &self.scan_error {
            return note(RED, error.clone()).into_any_element();
        }

        if self.owners.is_empty() {
            return note(GREEN, "free".to_string()).into_any_element();
        }

        let rows: Vec<_> = self
            .owners
            .iter()
            .enumerate()
            .map(|(i, owner)| self.row(owner, i > 0, cx).into_any_element())
            .collect();

        div()
            .id("rows")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            // Bleed past the content padding so button glows aren't clipped.
            .mx(px(-24.))
            .px(px(24.))
            .overflow_y_scroll()
            .children(rows)
            .into_any_element()
    }

    fn row(&self, owner: &Owner, divider: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let pid = owner.pid;
        let armed = self.armed == Some(pid);
        let name = owner.name.trim_end_matches(".exe").to_string();

        let button = div()
            .id(ElementId::from(SharedString::from(format!("kill-{pid}"))))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(28.))
            .w(px(64.))
            .rounded(px(14.))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD);

        let button = if owner.is_protected() {
            button
                .text_color(c(MUTED, 0.4))
                .child("system")
                .into_any_element()
        } else if armed {
            button
                .bg(c(RED, 1.))
                .text_color(c(0xffffff, 1.))
                .shadow(vec![glow(RED, 0.7, 16.)])
                .cursor_pointer()
                .child("sure?")
                .on_click(cx.listener(move |view, _, _, cx| view.kill_clicked(pid, cx)))
                .with_animation(
                    SharedString::from(format!("armed-{pid}")),
                    Animation::new(Duration::from_millis(700))
                        .repeat()
                        .with_easing(pulsating_between(0.75, 1.)),
                    |el, t| el.opacity(t),
                )
                .into_any_element()
        } else {
            button
                .bg(c(0xffffff, 0.06))
                .text_color(c(TEXT, 0.85))
                .cursor_pointer()
                .hover(|s| {
                    s.bg(c(RED, 0.9))
                        .text_color(c(0xffffff, 1.))
                        .shadow(vec![glow(RED, 0.5, 14.)])
                })
                .child("kill")
                .on_click(cx.listener(move |view, _, _, cx| view.kill_clicked(pid, cx)))
                .into_any_element()
        };

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .py(px(12.))
            .when(divider, |d| d.border_t_1().border_color(c(0xffffff, 0.06)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(TEXT, 1.))
                            .truncate()
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(MONO_FONT)
                            .text_size(px(11.))
                            .text_color(c(MUTED, 0.6))
                            .child(pid.to_string()),
                    ),
            )
            .child(button)
    }

    fn footer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let base = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(36.))
            .px(px(24.))
            .text_size(px(11.5));

        if let Some((text, is_error)) = &self.status {
            let color = if *is_error { RED } else { GREEN };
            return base
                .text_color(c(color, 0.95))
                .child(div().truncate().child(text.clone()))
                .into_any_element();
        }

        if !self.elevated {
            return base
                .child(
                    div()
                        .id("elevate")
                        .text_color(c(AMBER, 0.7))
                        .cursor_pointer()
                        .hover(|s| s.text_color(c(AMBER, 1.)))
                        .child("not admin · elevate")
                        .on_click(cx.listener(|view, _, _, cx| match sys::relaunch_as_admin() {
                            Ok(()) => cx.quit(),
                            Err(e) => view.flash(e, true, cx),
                        })),
                )
                .into_any_element();
        }

        base.into_any_element()
    }
}

impl Render for PortKilla {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("root")
            .key_context("PortKilla")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(UI_FONT)
            .text_color(c(TEXT, 1.))
            .bg(linear_gradient(
                165.,
                linear_color_stop(c(BG_TOP, 0.95), 0.),
                linear_color_stop(c(BG_BOTTOM, 0.97), 1.),
            ))
            // One soft ambient glow.
            .child(
                div()
                    .absolute()
                    .top(px(-20.))
                    .right(px(20.))
                    .size(px(30.))
                    .rounded(px(15.))
                    .shadow(vec![BoxShadow {
                        color: c(PINK, 0.18),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(120.),
                        spread_radius: px(50.),
                    }]),
            )
            .child(self.titlebar())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(24.))
                    .px(px(24.))
                    .pt(px(20.))
                    .child(self.port_field(window, cx))
                    .child(self.results(cx)),
            )
            .child(self.footer(cx))
    }
}

fn chrome_button(id: &'static str, glyph: &'static str, danger: bool) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .w(px(44.))
        .h_full()
        .text_size(px(9.))
        .text_color(c(MUTED, 0.8))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .hover(move |s| {
            if danger {
                s.bg(c(0xe81123, 1.)).text_color(c(0xffffff, 1.))
            } else {
                s.bg(c(0xffffff, 0.07)).text_color(c(TEXT, 1.))
            }
        })
        .child(icon(glyph))
}

fn note(color: u32, text: String) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .text_size(px(13.))
        .text_color(c(color, 0.9))
        .child(
            div()
                .size(px(6.))
                .rounded(px(3.))
                .bg(c(color, 1.))
                .shadow(vec![glow(color, 0.9, 8.)]),
        )
        .child(text)
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(WINDOW_W), px(WINDOW_H)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("portkilla".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_background: WindowBackgroundAppearance::Blurred,
                is_resizable: false,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| PortKilla::new(window, cx)),
        )
        .expect("failed to open window");

        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}
