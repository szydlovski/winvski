#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod sys;

use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, Application, Bounds, Context, Div, ElementId, FocusHandle,
    FontWeight, KeyDownEvent, MouseButton, SharedString, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use winvski_ui::{self as ui, Kind, Size, Tone, Tool, color};

use sys::{Listener, Owner};

const TOOL: Tool = Tool::Portkilla;
const WINDOW_W: f32 = 360.;
const WINDOW_H: f32 = 440.;
/// How often the list refreshes.
const REFRESH: Duration = Duration::from_millis(1500);

struct PortKilla {
    focus: FocusHandle,
    input: String,
    /// Owners of the typed port.
    owners: Vec<Owner>,
    /// Every port in use, for the idle screen.
    listening: Vec<Listener>,
    scan_error: Option<String>,
    flash: ui::Flash,
    /// The PID whose Kill was clicked once and waits for the second click.
    arm: ui::Arm<u32>,
    elevated: bool,
}

impl PortKilla {
    fn new(initial: Option<u16>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);

        // Keep whichever list is on screen live.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                if this.update(cx, |view, cx| view.rescan(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();

        let mut view = Self {
            focus,
            input: initial.map(|p| p.to_string()).unwrap_or_default(),
            owners: Vec::new(),
            listening: Vec::new(),
            scan_error: None,
            flash: ui::Flash::default(),
            arm: ui::Arm::default(),
            elevated: winvski_sys::is_elevated(),
        };
        view.scan();
        view
    }

    fn port(&self) -> Option<u16> {
        self.input.parse::<u16>().ok().filter(|p| *p > 0)
    }

    fn set_input(&mut self, value: String, cx: &mut Context<Self>) {
        if value == self.input {
            return;
        }
        self.input = value;
        self.arm.disarm();
        self.rescan(cx);
    }

    fn flash(&mut self, text: impl Into<SharedString>, tone: Tone, cx: &mut Context<Self>) {
        ui::Flash::show(self, cx, |v| &mut v.flash, text, tone);
    }

    fn rescan(&mut self, cx: &mut Context<Self>) {
        self.scan();
        cx.notify();
    }

    fn scan(&mut self) {
        let result = match self.port() {
            Some(port) => sys::find_owners(port).map(|owners| {
                self.owners = owners;
                self.listening.clear();
            }),
            None if self.input.is_empty() => sys::listening().map(|listening| {
                self.listening = listening;
                self.owners.clear();
            }),
            // "0": nothing to look up.
            None => {
                self.owners.clear();
                self.listening.clear();
                Ok(())
            }
        };
        match result {
            Ok(()) => self.scan_error = None,
            Err(e) => {
                self.owners.clear();
                self.listening.clear();
                self.scan_error = Some(e);
            }
        }
        if self.arm.any() && !self.owners.iter().any(|o| self.arm.is(&o.pid)) {
            self.arm.disarm();
        }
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
            "escape" if self.arm.any() => {
                self.arm.disarm();
                cx.notify();
            }
            "escape" | "delete" => self.set_input(String::new(), cx),
            "enter" => self.rescan(cx),
            "up" | "down" => {
                let current = self.input.parse::<u32>().unwrap_or(0);
                let next = if ks.key == "up" { (current + 1).min(65535) } else { current.saturating_sub(1).max(1) };
                self.set_input(next.to_string(), cx);
            }
            "v" if ctrl => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text())
                    && let Some(port) = parse_pasted(&text)
                {
                    self.set_input(port, cx);
                }
            }
            key if !ctrl && !ks.modifiers.alt && key.len() == 1 => {
                let ch = key.chars().next().unwrap();
                if ch.is_ascii_digit() {
                    let mut next = if self.input == "0" { String::new() } else { self.input.clone() };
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
        if !ui::Arm::click(self, cx, |v| &mut v.arm, pid) {
            return;
        }
        let name = self
            .owners
            .iter()
            .find(|o| o.pid == pid)
            .map(|o| o.display_name().to_string())
            .unwrap_or_else(|| "process".into());
        match sys::kill(pid) {
            Ok(()) => self.flash(format!("Killed {name}"), Tone::Ok, cx),
            Err(e) => self.flash(e, Tone::Danger, cx),
        }
        self.rescan(cx);
    }

    // -- View -------------------------------------------------------------------------------------

    fn title_bar(&self, cx: &mut Context<Self>) -> Div {
        let extra = (!self.elevated).then(|| {
            ui::not_admin(true)
                .on_click(cx.listener(|view, _, _, cx| match winvski_sys::relaunch_as_admin() {
                    Ok(()) => cx.quit(),
                    Err(e) => view.flash(e, Tone::Danger, cx),
                }))
                .into_any_element()
        });
        ui::title_bar(TOOL, env!("CARGO_PKG_VERSION"), false, extra)
    }

    fn port_field(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(window);
        let empty = self.input.is_empty();
        let (from, to) = TOOL.gradient();
        let accent = if empty { from } else { to };
        let caret = |id: &'static str| blink(id, div().w(px(2.)).h(px(42.)).rounded(px(1.)).bg(color(accent)));

        div()
            .id("port")
            .flex()
            .flex_col()
            .gap(px(8.))
            .cursor_text()
            .tooltip(ui::tip("↑/↓ change port · Esc clear · Ctrl+V paste"))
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
                    .gap(px(4.))
                    .h(px(60.))
                    .font_family(ui::MONO)
                    .text_size(px(52.))
                    .font_weight(FontWeight::BOLD)
                    .when(focused && empty, |d| d.child(caret("caret-empty")))
                    .child(if empty {
                        div().text_color(color(ui::GHOST)).child("port")
                    } else {
                        div().text_color(color(ui::TEXT)).child(self.input.clone())
                    })
                    .when(focused && !empty, |d| d.child(caret("caret"))),
            )
            .child(div().h(px(2.)).rounded(px(1.)).bg(ui::gradient(90., from, to)))
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        if let Some(error) = &self.scan_error {
            return note(ui::DANGER, error.clone()).into_any_element();
        }
        match self.port() {
            Some(port) if self.owners.is_empty() => note(ui::OK, format!("Nothing is using {port}")).into_any_element(),
            Some(_) => self.owners_list(cx).into_any_element(),
            None if self.input.is_empty() => self.in_use_list(cx).into_any_element(),
            None => div().into_any_element(),
        }
    }

    /// The idle screen: every port in use; a click fills the port.
    fn in_use_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.listening.iter().map(|listener| {
            let port = listener.port;
            let system = listener.owners.iter().all(Owner::is_protected);
            let mut names: Vec<&str> = listener.owners.iter().map(Owner::display_name).collect();
            names.sort_unstable();
            names.dedup();
            div()
                .id(ElementId::Integer(port as u64))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .h(px(30.))
                .mx(px(-8.))
                .px(px(8.))
                .rounded(px(6.))
                .text_size(px(12.5))
                .cursor_pointer()
                .hover(|s| s.bg(color(ui::RAISED)))
                .on_click(cx.listener(move |view, _, window, cx| {
                    window.focus(&view.focus);
                    view.set_input(port.to_string(), cx);
                }))
                .child(
                    div()
                        .flex_none()
                        .w(px(44.))
                        .font_family(ui::MONO)
                        .text_color(color(if system { ui::DIM } else { ui::TEXT }))
                        .child(port.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(color(if system { ui::DIM } else { ui::MUTED }))
                        .child(names.join(", ")),
                )
        });

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex_none()
                    .mb(px(6.))
                    .text_size(px(12.))
                    .text_color(color(ui::DIM))
                    .child(if self.listening.is_empty() { "Nothing is listening" } else { "In use now" }),
            )
            .child(
                div()
                    .id("in-use")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .mx(px(-8.))
                    .px(px(8.))
                    .pb(px(12.))
                    .overflow_y_scroll()
                    .children(rows),
            )
    }

    /// The processes holding the typed port.
    fn owners_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.owners.iter().map(|owner| {
            let pid = owner.pid;
            let action = if owner.is_protected() {
                div().flex_none().text_size(px(12.)).text_color(color(ui::DIM)).child("System").into_any_element()
            } else {
                let armed = self.arm.is(&pid);
                let (label, kind) = if armed { ("Click again", Kind::Armed) } else { ("Kill", Kind::Secondary) };
                ui::pulse(
                    ui::button(ElementId::Integer(pid as u64), label, kind, Size::Small)
                        .on_click(cx.listener(move |view, _, _, cx| view.kill_clicked(pid, cx))),
                    armed,
                )
            };
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(12.))
                .h(px(52.))
                .child(
                    div()
                        .flex_none()
                        .max_w(px(180.))
                        .truncate()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(owner.display_name().to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .font_family(ui::MONO)
                        .text_size(px(11.))
                        .text_color(color(ui::DIM))
                        .child(pid.to_string()),
                )
                .child(action)
        });

        div().id("owners").flex().flex_col().flex_1().min_h_0().overflow_y_scroll().children(rows)
    }
}

impl Render for PortKilla {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.flash.get().map(|(text, tone)| ui::status_bar(text.clone(), tone));
        div()
            .id("root")
            .key_context("PortKilla")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(color(ui::BG))
            .font_family(ui::font())
            .text_color(color(ui::TEXT))
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(28.))
                    .px(px(24.))
                    .pt(px(28.))
                    .child(self.port_field(window, cx))
                    .child(self.body(cx)),
            )
            .children(status)
    }
}

/// A blinking caret.
fn blink(id: &'static str, el: Div) -> impl IntoElement {
    el.with_animation(id, Animation::new(Duration::from_millis(1100)).repeat(), |el, t| {
        el.opacity(if t < 0.55 { 1. } else { 0. })
    })
}

/// One quiet line of text in a status colour.
fn note(hex: u32, text: String) -> Div {
    div().text_size(px(13.)).text_color(color(hex)).child(text)
}

/// "localhost:3000", "http://127.0.0.1:8080/x" or " 5173 " → the port, if it is one.
fn parse_pasted(text: &str) -> Option<String> {
    let digits: String = text
        .rsplit(':') // "localhost:3000" pastes as 3000
        .next()
        .unwrap_or("")
        .chars()
        .filter(|ch| ch.is_ascii_digit())
        .take(5)
        .collect();
    digits.parse::<u32>().is_ok_and(|p| p <= 65535).then_some(digits)
}

fn main() {
    // `portkilla 3000` opens with the port filled in.
    let initial = std::env::args().nth(1).and_then(|a| a.parse::<u16>().ok()).filter(|p| *p > 0);
    Application::new().run(move |cx: &mut App| {
        ui::init(cx);
        let bounds = Bounds::centered(None, size(px(WINDOW_W), px(WINDOW_H)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("portkilla".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_background: WindowBackgroundAppearance::Opaque,
                is_resizable: false,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| PortKilla::new(initial, window, cx)),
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

#[cfg(test)]
mod tests {
    use super::parse_pasted;

    #[test]
    fn pastes_ports() {
        assert_eq!(parse_pasted("localhost:3000").as_deref(), Some("3000"));
        assert_eq!(parse_pasted(" 5173 ").as_deref(), Some("5173"));
        assert_eq!(parse_pasted("99999"), None);
        assert_eq!(parse_pasted("hello"), None);
    }
}
