#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod manifest;
mod net;
mod store;
mod sys;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Application, Bounds, BoxShadow, Context, ElementId, FontWeight, Hsla, MouseButton,
    PathPromptOptions, SharedString, TitlebarOptions, Window, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    div, linear_color_stop, linear_gradient, point, prelude::*, pulsating_between, px, relative, rgb, size,
};

use manifest::{AppEntry, Manifest};
use net::Progress;
use store::{Installs, State};

// ---------------------------------------------------------------------------
// Look (shared with portkilla)
// ---------------------------------------------------------------------------

const UI_FONT: &str = "Segoe UI";
const MONO_FONT: &str = "Cascadia Mono";
const ICON_FONT: &str = "Segoe Fluent Icons";

const BG_TOP: u32 = 0x0d0f1a;
const BG_BOTTOM: u32 = 0x140e24;
const TEXT: u32 = 0xeef0ff;
const MUTED: u32 = 0x8a8fb3;
const CYAN: u32 = 0x22d3ee;
const VIOLET: u32 = 0xa78bfa;
const RED: u32 = 0xff4d6d;
const GREEN: u32 = 0x34d399;
const AMBER: u32 = 0xfbbf24;

const ICON_APPS: &str = "\u{E71D}";
const ICON_CLOSE: &str = "\u{E8BB}";
const ICON_MIN: &str = "\u{E921}";
const ICON_REFRESH: &str = "\u{E72C}";
const ICON_SAVE: &str = "\u{E896}";
const ICON_ADOPT: &str = "\u{E8E5}";
const ICON_FOLDER: &str = "\u{E838}";
const ICON_DELETE: &str = "\u{E74D}";
const ICON_SHIELD: &str = "\u{EA18}";

const WINDOW_W: f32 = 560.;
const WINDOW_H: f32 = 620.;

fn c(hex: u32, alpha: f32) -> Hsla {
    let mut color: Hsla = rgb(hex).into();
    color.a = alpha;
    color
}

fn glow(hex: u32, alpha: f32, blur: f32) -> BoxShadow {
    BoxShadow { color: c(hex, alpha), offset: point(px(0.), px(0.)), blur_radius: px(blur), spread_radius: px(0.) }
}

fn icon(code: &'static str) -> gpui::Div {
    div().font_family(ICON_FONT).child(code)
}

fn eid(parts: impl std::fmt::Display) -> ElementId {
    ElementId::from(SharedString::from(parts.to_string()))
}

// ---------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------

enum Catalog {
    Loading,
    Ready(Manifest),
    Failed(String),
}

struct Busy {
    label: &'static str,
    progress: Arc<Progress>,
}

struct Manager {
    source: String,
    catalog: Catalog,
    installs: Installs,
    states: Vec<State>,
    busy: HashMap<String, Busy>,
    /// Tool whose uninstall button was clicked once and waits for confirmation.
    armed: Option<String>,
    arm_generation: u64,
    status: Option<(SharedString, bool)>,
    status_generation: u64,
    /// The manager replaced itself; offer a restart into the new version.
    restart: Option<PathBuf>,
}

impl Manager {
    fn new(_window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            source: manifest::source_from_env(),
            catalog: Catalog::Loading,
            installs: Installs::load(),
            states: Vec::new(),
            busy: HashMap::new(),
            armed: None,
            arm_generation: 0,
            status: None,
            status_generation: 0,
            restart: None,
        };
        this.refresh(cx);
        this
    }

    /// Fetches and verifies the catalog (update check on launch and on the refresh button).
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.catalog = Catalog::Loading;
        let source = self.source.clone();
        let task = cx.background_executor().spawn(async move {
            store::sweep_old();
            let m = manifest::load(&source)?;
            store::accept_manifest(&m.generated)?;
            Ok::<_, String>(m)
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |view, cx| {
                view.catalog = match result {
                    Ok(m) => Catalog::Ready(m),
                    Err(e) => Catalog::Failed(e),
                };
                view.reload_installs();
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn reload_installs(&mut self) {
        self.installs = Installs::load();
        self.states = match &self.catalog {
            Catalog::Ready(m) => m.apps.iter().map(|a| store::state_of(a, &self.installs)).collect(),
            _ => Vec::new(),
        };
    }

    fn flash(&mut self, text: impl Into<SharedString>, is_error: bool, cx: &mut Context<Self>) {
        self.status = Some((text.into(), is_error));
        self.status_generation += 1;
        let generation = self.status_generation;
        let secs = if is_error { 8 } else { 4 };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(secs)).await;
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

    /// Runs blocking work for one tool off the UI thread, with a progress bar on its row.
    fn run(
        &mut self,
        id: String,
        label: &'static str,
        cx: &mut Context<Self>,
        work: impl FnOnce(Arc<Progress>) -> Result<String, String> + Send + 'static,
    ) {
        if self.busy.contains_key(&id) {
            return;
        }
        let progress = Arc::new(Progress::default());
        self.busy.insert(id.clone(), Busy { label, progress: progress.clone() });
        let task = cx.background_executor().spawn(async move { work(progress) });
        let tick_id = id.clone();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            this.update(cx, |view, cx| {
                view.busy.remove(&id);
                view.reload_installs();
                match result {
                    Ok(msg) => view.flash(msg, false, cx),
                    Err(e) => view.flash(e, true, cx),
                }
            })
            .ok();
        })
        .detach();
        // Redraw the progress bar while the work runs.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(80)).await;
                let running = this
                    .update(cx, |view, cx| {
                        cx.notify();
                        view.busy.contains_key(&tick_id)
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn install(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        let source = self.source.clone();
        self.run(app.id.clone(), "installing", cx, move |p| {
            let i = store::install(&app, &source, Some(&p))?;
            Ok(format!("{} {} installed{}", app.name, i.version, if i.shortcut.is_some() { ", Start menu shortcut added" } else { "" }))
        });
    }

    fn update(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        let source = self.source.clone();
        if app.id == store::SELF_ID {
            let id = app.id.clone();
            self.run(id, "updating", cx, move |p| {
                store::self_update(&app, &source, Some(&p))?;
                Ok(format!("winvski {} is ready, restart to use it", app.latest.version))
            });
            if let Ok(me) = std::env::current_exe() {
                self.restart_when_done(me, cx);
            }
            return;
        }
        self.run(app.id.clone(), "updating", cx, move |p| {
            let i = store::update(&app, &source, Some(&p))?;
            Ok(format!("{} updated to {}", app.name, i.version))
        });
    }

    /// After a self-update succeeds, offer the restart (the running exe is now `.old`).
    fn restart_when_done(&mut self, me: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let done = this.update(cx, |view, _| !view.busy.contains_key(store::SELF_ID)).unwrap_or(true);
                if done {
                    break;
                }
            }
            this.update(cx, |view, cx| {
                // Only if the new exe is in place (the status says otherwise on failure).
                if view.status.as_ref().is_some_and(|(_, err)| !err) {
                    view.restart = Some(me);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn uninstall_clicked(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        if self.armed.as_deref() != Some(app.id.as_str()) {
            self.armed = Some(app.id.clone());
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
        self.run(app.id.clone(), "removing", cx, move |_| match store::uninstall(&app.id)? {
            Some(i) if i.managed => Ok(format!("{} uninstalled", app.name)),
            Some(i) => Ok(format!("Stopped tracking {}; {} was left in place", app.name, i.path.display())),
            None => Ok(format!("{} was not installed", app.name)),
        });
    }

    fn adopt(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(format!("Track this copy of {}", app.name).into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update(cx, |view, cx| {
                view.run(app.id.clone(), "adopting", cx, move |_| {
                    let (i, how) = store::adopt(&app, &path)?;
                    Ok(match how {
                        store::VersionSource::Resource => format!("Tracking {} {} in place", app.name, i.version),
                        store::VersionSource::MatchesLatest => {
                            format!("Tracking {} {} in place (matches the latest release)", app.name, i.version)
                        }
                        store::VersionSource::Unknown => {
                            format!("Tracking {} in place; it has no version info, so an update is offered", app.name)
                        }
                    })
                });
            })
            .ok();
        })
        .detach();
    }

    fn save_as(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        let downloads = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads")).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&downloads, Some(&app.exe_name()));
        let source = self.source.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = rx.await else { return };
            this.update(cx, |view, cx| {
                view.run(app.id.clone(), "downloading", cx, move |p| {
                    store::save_as(&app, &source, &dest, Some(&p))?;
                    Ok(format!("Saved {} {} to {} (verified)", app.name, app.latest.version, dest.display()))
                });
            })
            .ok();
        })
        .detach();
    }

    fn launch(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        // ShellExecute waits on the UAC prompt for admin tools; keep that off the UI thread.
        let task = cx.background_executor().spawn(async move { sys::launch(&path) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                this.update(cx, |view, cx| view.flash(e, true, cx)).ok();
            }
        })
        .detach();
    }

    // -----------------------------------------------------------------------
    // View
    // -----------------------------------------------------------------------

    fn titlebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let loading = matches!(self.catalog, Catalog::Loading);
        div()
            .flex()
            .flex_none()
            .h(px(40.))
            .child(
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
                    .child(icon(ICON_APPS).text_size(px(12.)).text_color(c(CYAN, 0.9)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(c(MUTED, 0.8))
                            .child("winvski"),
                    )
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(10.5))
                            .text_color(c(MUTED, 0.45))
                            .child(env!("CARGO_PKG_VERSION")),
                    ),
            )
            .child(
                chrome_button("refresh", ICON_REFRESH, false)
                    .when(loading, |d| d.opacity(0.35))
                    .on_click(cx.listener(|view, _, _, cx| {
                        if !matches!(view.catalog, Catalog::Loading) {
                            view.refresh(cx);
                        }
                    })),
            )
            .child(chrome_button("min", ICON_MIN, false).on_click(|_, window, _| window.minimize_window()))
            .child(chrome_button("close", ICON_CLOSE, true).on_click(|_, _, cx| cx.quit()))
    }

    fn header(&self) -> impl IntoElement {
        let (dot, line): (u32, String) = match &self.catalog {
            Catalog::Loading => (CYAN, "checking the catalog…".into()),
            Catalog::Failed(_) => (RED, "catalog unavailable".into()),
            Catalog::Ready(m) => {
                let updates = self
                    .states
                    .iter()
                    .filter(|s| matches!(s, State::Installed { update: true, .. } | State::Running { update: true, .. }))
                    .count();
                let installed = self.states.iter().filter(|s| matches!(s, State::Installed { .. })).count();
                let mut line = format!("{} tools · {installed} installed", m.apps.len());
                if updates > 0 {
                    line.push_str(&format!(" · {updates} update{}", if updates == 1 { "" } else { "s" }));
                }
                (if updates > 0 { AMBER } else { GREEN }, line)
            }
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(26.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(c(TEXT, 1.))
                    .child("Tools"),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(c(MUTED, 0.9))
                    .child(div().size(px(6.)).rounded(px(3.)).bg(c(dot, 1.)).shadow(vec![glow(dot, 0.9, 8.)]))
                    .child(line),
            )
            .child(div().h(px(2.)).mt(px(6.)).rounded(px(1.)).bg(linear_gradient(
                90.,
                linear_color_stop(c(CYAN, 0.5), 0.),
                linear_color_stop(c(VIOLET, 0.5), 1.),
            )))
    }

    fn body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        match &self.catalog {
            Catalog::Loading => div().into_any_element(),
            Catalog::Failed(e) => div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(note(RED, e.clone()))
                .child(
                    div()
                        .font_family(MONO_FONT)
                        .text_size(px(11.))
                        .text_color(c(MUTED, 0.6))
                        .child(self.source.clone()),
                )
                .into_any_element(),
            Catalog::Ready(m) => {
                let rows: Vec<_> = m
                    .apps
                    .iter()
                    .zip(&self.states)
                    .enumerate()
                    .map(|(i, (app, state))| self.row(app, state, i > 0, cx).into_any_element())
                    .collect();
                div()
                    .id("rows")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .mx(px(-24.))
                    .px(px(24.))
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            }
        }
    }

    fn row(&self, app: &AppEntry, state: &State, divider: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let id = app.id.clone();
        let busy = self.busy.get(&id);
        let latest = app.latest.version.clone();

        // Status line under the name.
        let (chip, chip_color, detail): (&str, u32, String) = match state {
            State::NotInstalled => ("", MUTED, format!("latest {latest}")),
            State::Running { version, update: true } => ("update", AMBER, format!("{version} → {latest} · this manager")),
            State::Running { version, .. } => ("running", GREEN, format!("{version} · this manager")),
            State::Installed { install, missing: true, .. } => ("missing", RED, install.path.display().to_string()),
            State::Installed { install, version, update, .. } => {
                let kind = if install.managed { "installed" } else { "tracked" };
                let where_ = if install.managed { String::new() } else { format!(" · {}", install.path.display()) };
                if *update {
                    ("update", AMBER, format!("{version} → {latest}{where_}"))
                } else {
                    (kind, if install.managed { GREEN } else { CYAN }, format!("{version}{where_}"))
                }
            }
        };

        // Actions.
        let mut primary: Vec<gpui::AnyElement> = Vec::new();
        let mut secondary: Vec<gpui::AnyElement> = Vec::new();
        if let Some(b) = busy {
            primary.push(
                div()
                    .text_size(px(12.))
                    .text_color(c(CYAN, 0.9))
                    .child(match b.progress.fraction() {
                        Some(f) if f < 1. => format!("{} {}%", b.label, (f * 100.) as u32),
                        _ => format!("{}…", b.label),
                    })
                    .into_any_element(),
            );
        } else {
            let a = app.clone();
            match state {
                State::NotInstalled => {
                    primary.push(
                        pill(eid(format!("install-{id}")), "Install", CYAN, true)
                            .on_click(cx.listener(move |v, _, _, cx| v.install(a.clone(), cx)))
                            .into_any_element(),
                    );
                    let a = app.clone();
                    secondary.push(
                        icon_button(eid(format!("adopt-{id}")), ICON_ADOPT, "Track a copy you already have")
                            .on_click(cx.listener(move |v, _, _, cx| v.adopt(a.clone(), cx)))
                            .into_any_element(),
                    );
                }
                State::Running { update, .. } => {
                    if let Some(me) = self.restart.clone() {
                        primary.push(
                            pill("restart".into(), "Restart", GREEN, true)
                                .on_click(cx.listener(move |v, _, _, cx| match sys::launch(&me) {
                                    Ok(()) => cx.quit(),
                                    Err(e) => v.flash(e, true, cx),
                                }))
                                .into_any_element(),
                        );
                    } else if *update {
                        primary.push(
                            pill(eid(format!("update-{id}")), "Update", AMBER, true)
                                .on_click(cx.listener(move |v, _, _, cx| v.update(a.clone(), cx)))
                                .into_any_element(),
                        );
                    }
                }
                State::Installed { install, update, missing, .. } => {
                    if *missing && !install.managed {
                        let a = app.clone();
                        primary.push(
                            pill(eid(format!("adopt-{id}")), "Locate…", CYAN, false)
                                .on_click(cx.listener(move |v, _, _, cx| v.adopt(a.clone(), cx)))
                                .into_any_element(),
                        );
                    } else if *missing || *update {
                        primary.push(
                            pill(eid(format!("update-{id}")), if *missing { "Reinstall" } else { "Update" }, AMBER, true)
                                .on_click(cx.listener(move |v, _, _, cx| v.update(a.clone(), cx)))
                                .into_any_element(),
                        );
                    }
                    if !*missing {
                        let path = install.path.clone();
                        primary.push(
                            pill(eid(format!("open-{id}")), "Open", CYAN, !*update)
                                .on_click(cx.listener(move |v, _, _, cx| v.launch(path.clone(), cx)))
                                .into_any_element(),
                        );
                        let path = install.path.clone();
                        secondary.push(
                            icon_button(eid(format!("reveal-{id}")), ICON_FOLDER, "Show in Explorer")
                                .on_click(move |_, _, _| sys::reveal(&path))
                                .into_any_element(),
                        );
                    }
                    let armed = self.armed.as_deref() == Some(id.as_str());
                    let a = app.clone();
                    let label = if install.managed { "Uninstall" } else { "Stop tracking" };
                    let button = if armed {
                        pill(eid(format!("rm-{id}")), "sure?", RED, true)
                            .on_click(cx.listener(move |v, _, _, cx| v.uninstall_clicked(a.clone(), cx)))
                            .with_animation(
                                eid(format!("armed-{id}")),
                                Animation::new(Duration::from_millis(700))
                                    .repeat()
                                    .with_easing(pulsating_between(0.75, 1.)),
                                |el, t| el.opacity(t),
                            )
                            .into_any_element()
                    } else {
                        icon_button(eid(format!("rm-{id}")), ICON_DELETE, label)
                            .hover(|s| s.text_color(c(RED, 1.)))
                            .on_click(cx.listener(move |v, _, _, cx| v.uninstall_clicked(a.clone(), cx)))
                            .into_any_element()
                    };
                    secondary.push(button);
                }
            }
            let a = app.clone();
            secondary.push(
                icon_button(eid(format!("save-{id}")), ICON_SAVE, "Save as… (download only)")
                    .on_click(cx.listener(move |v, _, _, cx| v.save_as(a.clone(), cx)))
                    .into_any_element(),
            );
        }

        let progress_bar = busy.map(|b| {
            let track = div().h(px(2.)).rounded(px(1.)).bg(c(0xffffff, 0.06)).overflow_hidden();
            match b.progress.fraction() {
                Some(f) => track
                    .child(div().h_full().w(relative(f.max(0.02))).bg(c(CYAN, 0.9)).shadow(vec![glow(CYAN, 0.8, 6.)]))
                    .into_any_element(),
                None => track
                    .child(div().h_full().w_full().bg(c(CYAN, 0.8)))
                    .with_animation(
                        eid(format!("busy-{id}")),
                        Animation::new(Duration::from_millis(900)).repeat().with_easing(pulsating_between(0.3, 1.)),
                        |el, t| el.opacity(t),
                    )
                    .into_any_element(),
            }
        });

        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(8.))
            .py(px(14.))
            .when(divider, |d| d.border_t_1().border_color(c(0xffffff, 0.06)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(15.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(c(TEXT, 1.))
                                            .child(app.name.clone()),
                                    )
                                    .when(app.admin, |d| {
                                        d.child(icon(ICON_SHIELD).text_size(px(11.)).text_color(c(AMBER, 0.7)))
                                    })
                                    .when(!chip.is_empty(), |d| d.child(chip_el(chip, chip_color))),
                            )
                            .when(!app.tagline.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(c(MUTED, 0.9))
                                        .truncate()
                                        .child(app.tagline.clone()),
                                )
                            })
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(10.5))
                                    .text_color(c(MUTED, 0.55))
                                    .truncate()
                                    .child(detail),
                            ),
                    )
                    .child(div().flex().flex_none().items_center().gap(px(2.)).children(secondary))
                    .child(div().flex().flex_none().items_center().gap(px(6.)).children(primary)),
            )
            .children(progress_bar)
    }

    fn footer(&self) -> impl IntoElement {
        let base = div().flex().flex_none().items_center().h(px(36.)).px(px(24.)).text_size(px(11.5));
        if let Some((text, is_error)) = &self.status {
            let color = if *is_error { RED } else { GREEN };
            return base.text_color(c(color, 0.95)).child(div().truncate().child(text.clone())).into_any_element();
        }
        if self.source != manifest::DEFAULT_SOURCE {
            return base
                .font_family(MONO_FONT)
                .text_size(px(10.5))
                .text_color(c(AMBER, 0.6))
                .child(div().truncate().child(format!("catalog: {}", self.source)))
                .into_any_element();
        }
        base.into_any_element()
    }
}

impl Render for Manager {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("root")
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
            .child(
                div().absolute().top(px(-20.)).right(px(40.)).size(px(30.)).rounded(px(15.)).shadow(vec![BoxShadow {
                    color: c(CYAN, 0.14),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(120.),
                    spread_radius: px(50.),
                }]),
            )
            .child(self.titlebar(cx))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .gap(px(8.))
                    .px(px(24.))
                    .pt(px(12.))
                    .child(self.header())
                    .child(self.body(cx)),
            )
            .child(self.footer())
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
        .text_size(px(if glyph == ICON_REFRESH { 11. } else { 9. }))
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

fn pill(id: ElementId, label: &'static str, color: u32, filled: bool) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(14.))
        .rounded(px(14.))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .cursor_pointer()
        .child(label);
    if filled {
        base.bg(c(color, 0.9))
            .text_color(c(0x0d0f1a, 1.))
            .hover(move |s| s.bg(c(color, 1.)).shadow(vec![glow(color, 0.6, 14.)]))
    } else {
        base.bg(c(0xffffff, 0.06))
            .text_color(c(TEXT, 0.85))
            .hover(move |s| s.bg(c(color, 0.9)).text_color(c(0x0d0f1a, 1.)).shadow(vec![glow(color, 0.5, 14.)]))
    }
}

fn icon_button(id: ElementId, glyph: &'static str, tip: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded(px(14.))
        .text_size(px(13.))
        .text_color(c(MUTED, 0.75))
        .cursor_pointer()
        .hover(|s| s.bg(c(0xffffff, 0.07)).text_color(c(TEXT, 1.)))
        .tooltip(move |_, cx| cx.new(|_| Tip(tip)).into())
        .child(icon(glyph))
}

struct Tip(&'static str);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .font_family(UI_FONT)
            .px(px(8.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(c(0x1c1a33, 1.))
            .border_1()
            .border_color(c(0xffffff, 0.08))
            .text_size(px(11.5))
            .text_color(c(TEXT, 0.9))
            .child(self.0)
    }
}

fn chip_el(label: &'static str, color: u32) -> impl IntoElement {
    div()
        .px(px(7.))
        .py(px(1.))
        .rounded(px(8.))
        .bg(c(color, 0.14))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(color, 0.95))
        .child(label)
}

fn note(color: u32, text: String) -> impl IntoElement {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .text_size(px(13.))
        .text_color(c(color, 0.9))
        .child(div().mt(px(6.)).flex_none().size(px(6.)).rounded(px(3.)).bg(c(color, 1.)).shadow(vec![glow(color, 0.9, 8.)]))
        .child(text)
}

fn main() {
    if cli::wanted() {
        std::process::exit(cli::run());
    }

    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(WINDOW_W), px(WINDOW_H)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("winvski".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_background: WindowBackgroundAppearance::Blurred,
                is_resizable: false,
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Manager::new(window, cx)),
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
