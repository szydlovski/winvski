#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli;
mod manifest;
mod net;
mod store;
mod sys;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Application, Bounds, ClickEvent, Context, Div, ElementId, FocusHandle, FontWeight, KeyDownEvent,
    PathPromptOptions, SharedString, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use winvski_ui::{self as ui, Kind, Size, Tone, Tool};

use manifest::{AppEntry, Manifest};
use net::Progress;
use store::{Installs, State};

const WINDOW_W: f32 = 880.;
const WINDOW_H: f32 = 600.;
const DETAIL_W: f32 = 270.;
const GRID_COLUMNS: usize = 3;

fn eid(parts: impl std::fmt::Display) -> ElementId {
    ElementId::from(SharedString::from(parts.to_string()))
}

/// The tool's own mark, or a neutral one for catalog entries that aren't one of the four apps.
fn tool_of(id: &str) -> Option<Tool> {
    Tool::from_name(id)
}

fn tool_tile(app: &AppEntry, size: f32, raised: bool) -> Div {
    match tool_of(&app.id) {
        Some(tool) => ui::mark_tile(tool, size, raised),
        None => ui::letter_tile(&app.name, size, raised),
    }
}

/// Progress in the tool's gradient; unknown tools use the manager's neutral one.
fn tool_progress(id: &str, fraction: Option<f32>) -> Div {
    ui::progress(tool_of(id).unwrap_or(Tool::Winvski), fraction)
}

fn has_update(state: &State) -> bool {
    matches!(state, State::Installed { update: true, .. } | State::Running { update: true, .. })
}

/// "just now", "1 min ago", "3 h ago".
fn ago(elapsed: Duration) -> String {
    let mins = elapsed.as_secs() / 60;
    match mins {
        0 => "just now".into(),
        1..=59 => format!("{mins} min ago"),
        _ => format!("{} h ago", mins / 60),
    }
}

/// Which catalog tool an exe the user picked is, by its file name: `portkilla.exe`, or
/// `portkilla-0.2.0.exe` (the longest id the name starts with wins).
fn match_exe<'a>(apps: &'a [AppEntry], path: &Path) -> Option<&'a AppEntry> {
    let stem = path.file_stem()?.to_string_lossy().to_lowercase();
    apps.iter()
        .filter(|a| {
            stem == a.id
                || (stem.starts_with(&a.id) && !stem[a.id.len()..].starts_with(|c: char| c.is_ascii_alphabetic()))
        })
        .max_by_key(|a| a.id.len())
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

impl Busy {
    /// "Installing 42%", or "Installing…" while the size is unknown.
    fn text(&self) -> String {
        match self.progress.fraction() {
            Some(f) if f < 1. => format!("{} {}%", self.label, (f * 100.) as u32),
            _ => format!("{}…", self.label),
        }
    }
}

struct Manager {
    focus: FocusHandle,
    source: String,
    catalog: Catalog,
    /// A catalog fetch is in flight (the last good catalog stays on screen meanwhile).
    checking: bool,
    checked_at: Option<Instant>,
    installs: Installs,
    states: Vec<State>,
    busy: HashMap<String, Busy>,
    selected: Option<String>,
    /// Tool whose Uninstall was clicked once and waits for the second click.
    arm: ui::Arm<String>,
    flash: ui::Flash,
    /// The manager replaced itself; offer a restart into the new version.
    restart: Option<PathBuf>,
}

impl Manager {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let mut this = Self {
            focus,
            source: manifest::source_from_env(),
            catalog: Catalog::Loading,
            checking: false,
            checked_at: None,
            installs: Installs::load(),
            states: Vec::new(),
            busy: HashMap::new(),
            selected: None,
            arm: ui::Arm::default(),
            flash: ui::Flash::default(),
            restart: None,
        };
        this.refresh(cx);
        // Keep "Catalog checked N min ago" current.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(30)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    /// Fetches and verifies the catalog (on launch and on F5).
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.checking {
            return;
        }
        self.checking = true;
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
                view.checking = false;
                view.catalog = match result {
                    Ok(m) => {
                        view.checked_at = Some(Instant::now());
                        Catalog::Ready(m)
                    }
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
        // Keep the selection on a tool that still exists, else pick the first one.
        let order = self.order();
        if !self.selected.as_ref().is_some_and(|id| order.iter().any(|&i| &self.apps()[i].id == id)) {
            self.selected = order.first().map(|&i| self.apps()[i].id.clone());
        }
    }

    fn apps(&self) -> &[AppEntry] {
        match &self.catalog {
            Catalog::Ready(m) => &m.apps,
            _ => &[],
        }
    }

    /// Installed tools (the manager last), in catalog order.
    fn installed(&self) -> Vec<usize> {
        let mut out: Vec<usize> =
            (0..self.states.len()).filter(|&i| !matches!(self.states[i], State::NotInstalled)).collect();
        out.sort_by_key(|&i| matches!(self.states[i], State::Running { .. }));
        out
    }

    fn not_installed(&self) -> Vec<usize> {
        (0..self.states.len()).filter(|&i| matches!(self.states[i], State::NotInstalled)).collect()
    }

    /// Everything selectable, in the order it is drawn.
    fn order(&self) -> Vec<usize> {
        let mut all = self.installed();
        all.extend(self.not_installed());
        all
    }

    fn selected_index(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.apps().iter().position(|a| &a.id == id)
    }

    fn select(&mut self, id: String, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&id) {
            self.arm.disarm();
            self.selected = Some(id);
            cx.notify();
        }
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let order = self.order();
        if order.is_empty() {
            return;
        }
        let at = self.selected_index().and_then(|s| order.iter().position(|&i| i == s));
        let next = match at {
            Some(p) => (p as isize + delta).clamp(0, order.len() as isize - 1) as usize,
            None => 0,
        };
        let id = self.apps()[order[next]].id.clone();
        self.select(id, cx);
    }

    fn flash(&mut self, text: impl Into<SharedString>, tone: Tone, cx: &mut Context<Self>) {
        ui::Flash::show(self, cx, |m| &mut m.flash, text, tone);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "f5" => self.refresh(cx),
            "escape" => {
                if self.arm.any() {
                    self.arm.disarm();
                    cx.notify();
                }
            }
            "enter" => {
                if let Some(i) = self.selected_index() {
                    self.open(i, cx);
                }
            }
            "left" | "up" => self.step(-1, cx),
            "right" | "down" => self.step(1, cx),
            _ => {}
        }
    }

    /// Runs blocking work for one tool off the UI thread, with progress on its tile.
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
                    Ok(msg) => {
                        if id == store::SELF_ID && label == "Updating" {
                            view.restart = std::env::current_exe().ok();
                        }
                        view.flash(msg, Tone::Ok, cx)
                    }
                    Err(e) => view.flash(e, Tone::Danger, cx),
                }
            })
            .ok();
        })
        .detach();
        // Redraw the progress while the work runs.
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
        self.run(app.id.clone(), "Installing", cx, move |p| {
            let i = store::install(&app, &source, Some(&p))?;
            Ok(format!(
                "{} {} installed{}",
                app.name,
                i.version,
                if i.shortcut.is_some() { ", Start menu shortcut added" } else { "" }
            ))
        });
    }

    fn update(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        let source = self.source.clone();
        if app.id == store::SELF_ID {
            self.run(app.id.clone(), "Updating", cx, move |p| {
                store::self_update(&app, &source, Some(&p))?;
                Ok(format!("winvski {} is ready, restart to use it", app.latest.version))
            });
            return;
        }
        self.run(app.id.clone(), "Updating", cx, move |p| {
            let i = store::update(&app, &source, Some(&p))?;
            Ok(format!("{} updated to {}", app.name, i.version))
        });
    }

    fn update_all(&mut self, cx: &mut Context<Self>) {
        let due: Vec<AppEntry> = self
            .apps()
            .iter()
            .zip(&self.states)
            .filter(|(a, s)| has_update(s) && !(a.id == store::SELF_ID && self.restart.is_some()))
            .map(|(a, _)| a.clone())
            .collect();
        for app in due {
            self.update(app, cx);
        }
    }

    fn uninstall_clicked(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        if !ui::Arm::click(self, cx, |m| &mut m.arm, app.id.clone()) {
            return;
        }
        self.run(app.id.clone(), "Removing", cx, move |_| match store::uninstall(&app.id)? {
            Some(i) if i.managed => Ok(format!("{} uninstalled", app.name)),
            Some(i) => Ok(format!("Stopped tracking {}; {} was left in place", app.name, i.path.display())),
            None => Ok(format!("{} was not installed", app.name)),
        });
    }

    /// Track a copy of `app` the user already has ("Locate…" for a tracked copy that moved).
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
            this.update(cx, |view, cx| view.adopt_path(app, path, cx)).ok();
        })
        .detach();
    }

    /// "Add an exe…": pick any exe; which tool it is comes from its file name, else the tool
    /// selected under More tools.
    fn add_exe(&mut self, cx: &mut Context<Self>) {
        let fallback = self
            .selected_index()
            .filter(|&i| matches!(self.states[i], State::NotInstalled))
            .map(|i| self.apps()[i].clone());
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Track a winvski tool you already have".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update(cx, |view, cx| match match_exe(view.apps(), &path).cloned().or(fallback) {
                Some(app) => view.adopt_path(app, path, cx),
                None => {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    view.flash(
                        format!("Couldn't tell which tool {name} is. Select it under More tools and try again."),
                        Tone::Danger,
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }

    fn adopt_path(&mut self, app: AppEntry, path: PathBuf, cx: &mut Context<Self>) {
        self.selected = Some(app.id.clone());
        self.run(app.id.clone(), "Adding", cx, move |_| {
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
    }

    fn save_as(&mut self, app: AppEntry, cx: &mut Context<Self>) {
        let downloads = std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads")).unwrap_or_default();
        let rx = cx.prompt_for_new_path(&downloads, Some(&app.exe_name()));
        let source = self.source.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = rx.await else { return };
            this.update(cx, |view, cx| {
                view.run(app.id.clone(), "Downloading", cx, move |p| {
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
                this.update(cx, |view, cx| view.flash(e, Tone::Danger, cx)).ok();
            }
        })
        .detach();
    }

    /// Double-click or Enter: start the tool if there is a copy to start.
    fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(State::Installed { install, missing: false, .. }) = self.states.get(i) {
            let path = install.path.clone();
            self.launch(path, cx);
        }
    }

    // -----------------------------------------------------------------------
    // View
    // -----------------------------------------------------------------------

    fn heading(label: &'static str) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .h(px(28.))
            .child(div().flex_1().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(label))
    }

    fn left(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let installed = self.installed();
        let more = self.not_installed();
        let updates = installed.iter().filter(|&&i| has_update(&self.states[i])).count();

        let header = Self::heading("Installed")
            .when(updates > 0, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui::color(ui::WARN))
                        .child(format!("{updates} update{}", if updates == 1 { "" } else { "s" })),
                )
                .child(
                    ui::button("update-all", "Update all", Kind::Primary, Size::Small)
                        .on_click(cx.listener(|v, _, _, cx| v.update_all(cx))),
                )
            })
            .child(
                ui::icon_button("refresh", ui::glyph::REFRESH, "Check the catalog again (F5)")
                    .when(self.checking, |d| d.opacity(0.35))
                    .on_click(cx.listener(|v, _, _, cx| v.refresh(cx))),
            );

        let mut rows: Vec<AnyElement> = Vec::new();
        for chunk in installed.chunks(GRID_COLUMNS) {
            let mut row = div().flex().gap(px(8.));
            for &i in chunk {
                row = row.child(self.tile(i, cx));
            }
            for _ in chunk.len()..GRID_COLUMNS {
                row = row.child(div().flex_1());
            }
            rows.push(row.into_any_element());
        }

        let installed_section = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(12.))
            .child(header)
            .child(div().flex().flex_col().gap(px(8.)).children(rows))
            .when(installed.is_empty(), |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ui::color(ui::MUTED))
                        .child("Nothing installed yet. Install a tool below, or add an exe you already have."),
                )
            });

        let more_section = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(4.))
            .child(
                Self::heading("More tools").mb(px(8.)).child(
                    ui::link("add-exe", "Add an exe…")
                        .tooltip(ui::tip("Track a copy you downloaded yourself"))
                        .on_click(cx.listener(|v, _, _, cx| v.add_exe(cx))),
                ),
            )
            .children(more.iter().map(|&i| self.more_row(i, cx).into_any_element()))
            .when(more.is_empty(), |d| {
                d.child(div().text_size(px(12.)).text_color(ui::color(ui::MUTED)).child("Every tool is installed."))
            });

        div()
            .id("left")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap(px(28.))
            .px(px(20.))
            .py(px(24.))
            .overflow_y_scroll()
            .child(installed_section)
            .child(more_section)
    }

    fn tile(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let app = &self.apps()[i];
        let state = &self.states[i];
        let selected = self.selected.as_ref() == Some(&app.id);
        let latest = &app.latest.version;
        let mono = |text: String, hex: u32| {
            div()
                .font_family(ui::MONO)
                .text_size(px(11.))
                .text_color(ui::color(hex))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(text)
        };

        let status: AnyElement = if let Some(b) = self.busy.get(&app.id) {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(mono(b.text(), ui::DIM))
                .child(tool_progress(&app.id, b.progress.fraction()))
                .into_any_element()
        } else {
            match state {
                State::Running { .. } if self.restart.is_some() => {
                    mono("Restart to update".into(), ui::WARN).into_any_element()
                }
                State::Running { version, update: true } => {
                    mono(format!("{version} → {latest}"), ui::WARN).into_any_element()
                }
                State::Running { version, .. } => div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(mono(version.clone(), ui::DIM))
                    .child(ui::chip("Running", Some(ui::OK)))
                    .into_any_element(),
                State::Installed { missing: true, .. } => {
                    div().flex().child(ui::chip("Missing", Some(ui::DANGER))).into_any_element()
                }
                State::Installed { version, update: true, .. } => {
                    mono(format!("{version} → {latest}"), ui::WARN).into_any_element()
                }
                State::Installed { version, .. } => mono(version.clone(), ui::DIM).into_any_element(),
                State::NotInstalled => mono(latest.clone(), ui::DIM).into_any_element(),
            }
        };

        let id = app.id.clone();
        div()
            .id(eid(format!("tile-{}", app.id)))
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(14.))
            .p(px(16.))
            .rounded(px(12.))
            .cursor_pointer()
            .when(selected, |d| d.bg(ui::color(ui::RAISED)))
            .hover(|s| s.bg(ui::color(ui::RAISED)))
            .on_click(cx.listener(move |v, e: &ClickEvent, _, cx| {
                v.select(id.clone(), cx);
                if e.click_count() >= 2 {
                    v.open(i, cx);
                }
            }))
            .child(tool_tile(app, 44., selected))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .gap(px(3.))
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(app.name.clone()),
                    )
                    .child(status),
            )
    }

    fn more_row(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let app = &self.apps()[i];
        let selected = self.selected.as_ref() == Some(&app.id);
        let action: AnyElement = match self.busy.get(&app.id) {
            Some(b) => div()
                .flex()
                .flex_col()
                .flex_none()
                .w(px(110.))
                .gap(px(6.))
                .child(div().font_family(ui::MONO).text_size(px(11.)).text_color(ui::color(ui::DIM)).child(b.text()))
                .child(tool_progress(&app.id, b.progress.fraction()))
                .into_any_element(),
            None => {
                let a = app.clone();
                ui::button(eid(format!("install-{}", app.id)), "Install", Kind::Secondary, Size::Small)
                    .on_click(cx.listener(move |v, _, _, cx| {
                        cx.stop_propagation();
                        v.install(a.clone(), cx)
                    }))
                    .into_any_element()
            }
        };
        let id = app.id.clone();
        div()
            .id(eid(format!("more-{}", app.id)))
            .flex()
            .items_center()
            .gap(px(14.))
            .mx(px(-10.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(12.))
            .cursor_pointer()
            .when(selected, |d| d.bg(ui::color(ui::RAISED)))
            .hover(|s| s.bg(ui::color(ui::RAISED)))
            .on_click(cx.listener(move |v, _, _, cx| v.select(id.clone(), cx)))
            .child(tool_tile(app, 44., selected))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(app.name.clone()))
                    .when(!app.tagline.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(ui::color(ui::MUTED))
                                .truncate()
                                .child(app.tagline.clone()),
                        )
                    }),
            )
            .child(action)
    }

    fn detail(&self, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let app = &self.apps()[i];
        let state = &self.states[i];
        let latest = app.latest.version.clone();
        let busy = self.busy.get(&app.id);

        // The one main action.
        let primary: Option<AnyElement> = if let Some(b) = busy {
            Some(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .gap(px(10.))
                    .child(ui::button("primary", b.text(), Kind::Disabled, Size::Regular).w_full())
                    .child(tool_progress(&app.id, b.progress.fraction()))
                    .into_any_element(),
            )
        } else {
            let a = app.clone();
            let primary = |label: &'static str| ui::button("primary", label, Kind::Primary, Size::Regular).w_full();
            match state {
                State::NotInstalled => Some(
                    primary("Install")
                        .on_click(cx.listener(move |v, _, _, cx| v.install(a.clone(), cx)))
                        .into_any_element(),
                ),
                State::Running { update, .. } => match &self.restart {
                    Some(me) => {
                        let me = me.clone();
                        Some(
                            primary("Restart")
                                .on_click(cx.listener(move |v, _, _, cx| match sys::launch(&me) {
                                    Ok(()) => cx.quit(),
                                    Err(e) => v.flash(e, Tone::Danger, cx),
                                }))
                                .into_any_element(),
                        )
                    }
                    None if *update => Some(
                        primary("Update")
                            .on_click(cx.listener(move |v, _, _, cx| v.update(a.clone(), cx)))
                            .into_any_element(),
                    ),
                    None => None,
                },
                State::Installed { install, missing: true, .. } if !install.managed => Some(
                    primary("Locate…")
                        .on_click(cx.listener(move |v, _, _, cx| v.adopt(a.clone(), cx)))
                        .into_any_element(),
                ),
                State::Installed { missing: true, .. } => Some(
                    primary("Reinstall")
                        .on_click(cx.listener(move |v, _, _, cx| v.update(a.clone(), cx)))
                        .into_any_element(),
                ),
                State::Installed { update: true, .. } => Some(
                    primary("Update")
                        .on_click(cx.listener(move |v, _, _, cx| v.update(a.clone(), cx)))
                        .into_any_element(),
                ),
                State::Installed { install, .. } => {
                    let path = install.path.clone();
                    Some(
                        primary("Open")
                            .on_click(cx.listener(move |v, _, _, cx| v.launch(path.clone(), cx)))
                            .into_any_element(),
                    )
                }
            }
        };

        // Version status, quietly, in mono.
        let mut facts: Vec<(String, u32)> = Vec::new();
        match state {
            State::NotInstalled => facts.push((format!("{latest} · not installed"), ui::DIM)),
            State::Running { version, update } => {
                if *update {
                    facts.push((format!("{version} → {latest}"), ui::WARN));
                } else {
                    facts.push((format!("{version} · up to date"), ui::DIM));
                }
                facts.push(("This manager".into(), ui::DIM));
            }
            State::Installed { install, version, update, missing } => {
                if *missing {
                    facts.push(("Missing".into(), ui::DANGER));
                } else if *update {
                    facts.push((format!("{version} → {latest}"), ui::WARN));
                } else {
                    facts.push((format!("{version} · up to date"), ui::DIM));
                }
                if !install.managed || *missing {
                    if !install.managed {
                        facts.push(("Tracked in place".into(), ui::DIM));
                    }
                    facts.push((install.path.display().to_string(), ui::DIM));
                }
            }
        }
        if app.admin {
            facts.push(("Needs admin".into(), ui::DIM));
        }

        // Quiet actions at the bottom.
        let mut links: Vec<AnyElement> = Vec::new();
        let reveal_path = match state {
            State::Installed { install, missing: false, .. } => Some(install.path.clone()),
            State::Running { .. } => std::env::current_exe().ok(),
            _ => None,
        };
        if let Some(path) = reveal_path {
            links.push(
                ui::link("reveal", "Show in Explorer")
                    .on_click(move |_, _, _| winvski_sys::explorer::reveal(&path.display().to_string()))
                    .into_any_element(),
            );
        }
        let a = app.clone();
        links.push(
            ui::link("save", "Save a copy…")
                .tooltip(ui::tip("Download and verify the latest release, without installing it"))
                .on_click(cx.listener(move |v, _, _, cx| v.save_as(a.clone(), cx)))
                .into_any_element(),
        );
        if let State::Installed { install, .. } = state
            && busy.is_none()
        {
            let a = app.clone();
            let (label, armed_label) = if install.managed {
                ("Uninstall", "Click again to uninstall")
            } else {
                ("Stop tracking", "Click again to stop tracking")
            };
            let el = if self.arm.is(&app.id) {
                ui::pulse(
                    ui::button("uninstall", armed_label, Kind::Armed, Size::Small)
                        .on_click(cx.listener(move |v, _, _, cx| v.uninstall_clicked(a.clone(), cx))),
                    true,
                )
            } else {
                ui::link("uninstall", label)
                    .when(!install.managed, |d| d.tooltip(ui::tip("Forget this copy; the file stays where it is")))
                    .on_click(cx.listener(move |v, _, _, cx| v.uninstall_clicked(a.clone(), cx)))
                    .into_any_element()
            };
            links.push(div().flex().child(el).into_any_element());
        }

        div()
            .flex()
            .flex_col()
            .size_full()
            .gap(px(20.))
            .child(
                div().flex().flex_col().flex_none().gap(px(12.)).child(tool_tile(app, 52., false)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).child(app.name.clone()))
                        .when(!app.tagline.is_empty(), |d| {
                            d.child(
                                div().text_size(px(12.)).text_color(ui::color(ui::MUTED)).child(app.tagline.clone()),
                            )
                        }),
                ),
            )
            .children(primary)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_none()
                    .font_family(ui::MONO)
                    .text_size(px(11.))
                    .line_height(px(17.6))
                    .children(facts.into_iter().map(|(text, hex)| div().text_color(ui::color(hex)).child(text))),
            )
            .child(div().flex_1())
            .child(div().flex().flex_col().flex_none().gap(px(12.)).children(links))
    }

    fn status(&self) -> (String, Tone) {
        if let Some((text, tone)) = self.flash.get() {
            return (text.to_string(), tone);
        }
        if self.checking {
            return ("Checking the catalog…".into(), Tone::Dim);
        }
        if let Catalog::Failed(e) = &self.catalog {
            return (e.clone(), Tone::Danger);
        }
        let checked = self.checked_at.map(|t| ago(t.elapsed())).unwrap_or_default();
        if self.source != manifest::DEFAULT_SOURCE {
            return (format!("Catalog {} · checked {checked}", self.source), Tone::Warn);
        }
        (format!("Catalog checked {checked}"), Tone::Dim)
    }
}

impl Render for Manager {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = match &self.catalog {
            Catalog::Loading => ui::empty_state("Checking the catalog…", "").into_any_element(),
            Catalog::Failed(e) => ui::empty_state("Catalog unavailable", e.clone())
                .px(px(40.))
                .child(div().text_size(px(12.)).text_color(ui::color(ui::DIM)).child("Press F5 to try again"))
                .into_any_element(),
            Catalog::Ready(_) => div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(self.left(cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .w(px(DETAIL_W))
                        .border_l_1()
                        .border_color(ui::color(ui::LINE))
                        .px(px(20.))
                        .py(px(24.))
                        .children(self.selected_index().map(|i| self.detail(i, cx))),
                )
                .into_any_element(),
        };
        let (text, tone) = self.status();
        div()
            .id("root")
            .key_context("Manager")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .font_family(ui::font())
            .bg(ui::color(ui::BG))
            .text_color(ui::color(ui::TEXT))
            .child(ui::title_bar(Tool::Winvski, env!("CARGO_PKG_VERSION"), true, None))
            .child(body)
            .child(ui::status_bar(text, tone))
    }
}

fn main() {
    if cli::wanted() {
        std::process::exit(cli::run());
    }

    Application::new().run(|cx: &mut App| {
        ui::init(cx);
        let bounds = Bounds::centered(None, size(px(WINDOW_W), px(WINDOW_H)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // The app draws its own title bar (winvski-ui).
                titlebar: Some(TitlebarOptions {
                    title: Some("winvski".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_min_size: Some(size(px(720.), px(480.))),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> AppEntry {
        serde_json::from_value(serde_json::json!({
            "id": id, "name": id,
            "latest": { "version": "0.1.0", "url": "x.exe", "sha256": "00" }
        }))
        .unwrap()
    }

    #[test]
    fn matches_exe_names() {
        let apps = [entry("port"), entry("portkilla"), entry("rustree")];
        let id = |p: &str| match_exe(&apps, Path::new(p)).map(|a| a.id.as_str());
        assert_eq!(id(r"C:\d\portkilla.exe"), Some("portkilla"));
        assert_eq!(id(r"C:\d\PortKilla-0.2.0.exe"), Some("portkilla"));
        assert_eq!(id(r"C:\d\rustree (1).exe"), Some("rustree"));
        assert_eq!(id(r"C:\d\rustreex.exe"), None);
        assert_eq!(id(r"C:\d\other.exe"), None);
    }

    #[test]
    fn ago_reads_naturally() {
        assert_eq!(ago(Duration::from_secs(5)), "just now");
        assert_eq!(ago(Duration::from_secs(130)), "2 min ago");
        assert_eq!(ago(Duration::from_secs(7300)), "2 h ago");
    }
}
