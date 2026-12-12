//! Application state, actions and the top-level layout.

mod header;
mod table;

use crate::delete;
use crate::drives::{self, Drive};
use crate::explorer;
use crate::format;
use crate::inuse;
use crate::scan::{self, Hit, Method, Progress, Protection};
use crate::settings::Settings;
use crate::theme::{self, BG, TEXT, color};
use gpui::{Context, FocusHandle, KeyDownEvent, Render, SharedString, Window, div, prelude::*};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// UI refresh rate while a scan or a delete is running.
const PROGRESS_TICK: Duration = Duration::from_millis(50);
/// How long the armed Delete button waits for the confirming click.
const ARM_TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Size,
    Age,
    Project,
    Kind,
}

pub struct Depsterminator {
    ui_font: SharedString,
    focus: FocusHandle,
    drives: Vec<Drive>,
    selected_drive: usize,
    scanning: Option<Scanning>,
    result: Option<ScanResult>,
    hits: Vec<Hit>,
    /// Indices into `hits` that pass the filter, in display order.
    view: Vec<usize>,
    sort: SortKey,
    descending: bool,
    filter: String,
    /// Row (index into `hits`) under the mouse.
    hover: Option<usize>,
    /// Last row clicked, for shift+click ranges (index into `view`).
    anchor: Option<usize>,
    /// The Delete button was clicked once and waits for the confirming click.
    armed: bool,
    arm_generation: u64,
    deleting: Option<Deleting>,
    /// Transient message (text, is_error).
    status: Option<(SharedString, bool)>,
    status_generation: u64,
    /// Unix seconds, refreshed per render, for the age column.
    now: i64,
    /// Excludes and the recent-days threshold; re-read before every scan.
    settings: Settings,
    /// Looking for running programs that use the hits.
    checking_use: bool,
}

struct Scanning {
    progress: Arc<Progress>,
    started: Instant,
}

struct ScanResult {
    method: Method,
    elapsed: Duration,
    root: String,
}

struct Deleting {
    progress: Arc<delete::Progress>,
    /// (hit id, display path) of each folder in the batch.
    batch: Vec<(u32, String)>,
    total_bytes: u64,
}

impl Depsterminator {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut drives = drives::list();
        let folders: Vec<Drive> = std::env::args().skip(1).filter_map(|a| drives::folder(&a)).collect();
        let selected_drive =
            if folders.is_empty() { drives.iter().position(|d| d.title == "C:").unwrap_or(0) } else { drives.len() };
        drives.extend(folders);

        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            ui_font: theme::ui_font(&window.text_system().all_font_names()).into(),
            focus,
            drives,
            selected_drive,
            scanning: None,
            result: None,
            hits: Vec::new(),
            view: Vec::new(),
            sort: SortKey::Size,
            descending: true,
            filter: String::new(),
            hover: None,
            anchor: None,
            armed: false,
            arm_generation: 0,
            deleting: None,
            status: None,
            status_generation: 0,
            now: unix_now(),
            settings: Settings::load(),
            checking_use: false,
        }
    }

    fn busy(&self) -> bool {
        self.scanning.is_some() || self.deleting.is_some()
    }

    // -- Scanning ----------------------------------------------------------

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let Some(drive) = self.drives.get(self.selected_drive).cloned() else { return };
        self.cancel_scan(cx);
        self.result = None;
        self.hits.clear();
        self.view.clear();
        self.hover = None;
        self.anchor = None;
        self.armed = false;
        self.settings = Settings::load();

        let progress = Arc::new(Progress::default());
        self.scanning = Some(Scanning { progress: progress.clone(), started: Instant::now() });

        let root = drive.root.clone();
        let settings = self.settings.clone();
        let scan = cx.background_spawn({
            let progress = progress.clone();
            async move { scan::scan(&root, &settings, &progress) }
        });
        cx.spawn(async move |this, cx| {
            let (hits, method) = scan.await;
            this.update(cx, |app, cx| app.finish_scan(&progress, hits, method, drive.root, cx)).ok();
        })
        .detach();
        self.tick_while(cx, |app| app.scanning.is_some());
    }

    fn finish_scan(
        &mut self,
        progress: &Arc<Progress>,
        hits: Vec<Hit>,
        method: Method,
        root: String,
        cx: &mut Context<Self>,
    ) {
        // Ignore results of a scan that was cancelled or superseded.
        if !self.scanning.as_ref().is_some_and(|s| Arc::ptr_eq(&s.progress, progress)) {
            return;
        }
        let Some(scanning) = self.scanning.take() else { return };
        self.result = Some(ScanResult { method, elapsed: scanning.started.elapsed(), root });
        self.hits = hits;
        let recent = unix_now() - self.settings.recent_days * 86_400;
        for h in &mut self.hits {
            if h.touched >= recent {
                h.protection = Some(Protection::Recent);
            }
        }
        self.refresh_view();
        self.check_in_use(cx);
        cx.notify();
    }

    /// Mark hits that a running program has its executable or a DLL in.
    fn check_in_use(&mut self, cx: &mut Context<Self>) {
        if self.hits.is_empty() {
            return;
        }
        self.checking_use = true;
        let paths: Vec<(u32, String)> = self.hits.iter().map(|h| (h.id, h.path())).collect();
        let work = cx.background_spawn(async move {
            let running = inuse::snapshot();
            paths.into_iter().filter_map(|(id, path)| running.user_of(&path).map(|who| (id, who))).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let found = work.await;
            this.update(cx, |app, cx| {
                app.checking_use = false;
                for (id, who) in found {
                    if let Some(h) = app.hits.iter_mut().find(|h| h.id == id) {
                        h.protection = Some(Protection::InUse(who));
                        h.selected = false;
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn cancel_scan(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.scanning.take() {
            s.progress.cancel.store(true, Relaxed);
            cx.notify();
        }
    }

    fn select_drive(&mut self, ix: usize, cx: &mut Context<Self>) {
        if !self.busy() {
            self.selected_drive = ix;
            cx.notify();
        }
    }

    /// Repaint every tick while `running` holds.
    fn tick_while(&self, cx: &mut Context<Self>, running: fn(&Self) -> bool) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let go = this.update(cx, |app, cx| {
                    cx.notify();
                    running(app)
                });
                if !matches!(go, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    // -- Sorting, filtering, selection -------------------------------------

    fn refresh_view(&mut self) {
        let needle = self.filter.to_lowercase();
        let hits = &self.hits;
        let mut view: Vec<usize> = (0..hits.len())
            .filter(|&i| {
                needle.is_empty() || {
                    let h = &hits[i];
                    h.path().to_lowercase().contains(&needle) || h.kind.to_lowercase().contains(&needle)
                }
            })
            .collect();
        view.sort_by(|&a, &b| {
            let (a, b) = (&hits[a], &hits[b]);
            let ord = match self.sort {
                SortKey::Size => a.size.cmp(&b.size),
                // "Descending" age means oldest first.
                SortKey::Age => b.touched.cmp(&a.touched),
                SortKey::Project => b.project.to_lowercase().cmp(&a.project.to_lowercase()),
                SortKey::Kind => b.kind.cmp(a.kind),
            };
            let ord = ord.then_with(|| a.size.cmp(&b.size));
            if self.descending { ord.reverse() } else { ord }
        });
        self.view = view;
        self.anchor = None;
    }

    fn set_sort(&mut self, key: SortKey, cx: &mut Context<Self>) {
        if self.sort == key {
            self.descending = !self.descending;
        } else {
            self.sort = key;
            self.descending = true;
        }
        self.refresh_view();
        cx.notify();
    }

    fn set_filter(&mut self, filter: String, cx: &mut Context<Self>) {
        if filter != self.filter {
            self.filter = filter;
            self.refresh_view();
            cx.notify();
        }
    }

    /// Click on row `pos` (index into `view`); shift extends from the last click.
    fn click_row(&mut self, pos: usize, shift: bool, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let Some(&ix) = self.view.get(pos) else { return };
        if let Some(Protection::InUse(who)) = &self.hits[ix].protection {
            let text = format!("In use by {who}. Close it and rescan to delete this folder.");
            self.flash(text, true, cx);
            return;
        }
        match self.anchor.filter(|_| shift) {
            Some(anchor) => {
                // Ranges are bulk selection: protected rows are left out.
                let value = self.hits[self.view[anchor]].selected;
                let (lo, hi) = (anchor.min(pos), anchor.max(pos));
                for &i in &self.view[lo..=hi] {
                    if self.hits[i].protection.is_none() || !value {
                        self.hits[i].selected = value;
                    }
                }
            }
            None => {
                self.hits[ix].selected = !self.hits[ix].selected;
                self.anchor = Some(pos);
            }
        }
        self.disarm();
        cx.notify();
    }

    /// Every visible row that bulk selection may pick is selected.
    fn all_visible_selected(&self) -> bool {
        let mut bulk = self.view.iter().map(|&i| &self.hits[i]).filter(|h| h.protection.is_none()).peekable();
        bulk.peek().is_some() && bulk.all(|h| h.selected)
    }

    /// Select every visible unprotected row, or clear the visible selection.
    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let value = !self.all_visible_selected();
        for &i in &self.view {
            let h = &mut self.hits[i];
            h.selected = value && h.protection.is_none();
        }
        self.disarm();
        cx.notify();
    }

    /// Select exactly the visible rows whose project is older than `days`.
    fn select_older_than(&mut self, days: i64, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let cutoff = unix_now() - days * 86_400;
        for h in &mut self.hits {
            h.selected = false;
        }
        for &i in &self.view {
            let h = &mut self.hits[i];
            h.selected = h.protection.is_none() && h.touched > 0 && h.touched < cutoff;
        }
        self.disarm();
        let n = self.view.iter().filter(|&&i| self.hits[i].selected).count();
        self.flash(format!("Selected {n} folders in projects untouched for {days}+ days"), false, cx);
    }

    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        if self.deleting.is_none() {
            self.hits.iter_mut().for_each(|h| h.selected = false);
            self.disarm();
            cx.notify();
        }
    }

    fn selection(&self) -> (usize, u64) {
        self.hits.iter().filter(|h| h.selected).fold((0, 0), |(n, b), h| (n + 1, b + h.size))
    }

    // -- Deleting (arm, then confirm) --------------------------------------

    fn delete_clicked(&mut self, cx: &mut Context<Self>) {
        if self.busy() || self.selection().0 == 0 {
            return;
        }
        if !self.armed {
            // First click arms; it disarms itself after a moment.
            self.armed = true;
            self.arm_generation += 1;
            let generation = self.arm_generation;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(ARM_TIMEOUT).await;
                this.update(cx, |app, cx| {
                    if app.armed && app.arm_generation == generation {
                        app.armed = false;
                        cx.notify();
                    }
                })
                .ok();
            })
            .detach();
            cx.notify();
            return;
        }
        self.armed = false;
        self.start_delete(cx);
    }

    fn disarm(&mut self) {
        self.armed = false;
    }

    fn start_delete(&mut self, cx: &mut Context<Self>) {
        let batch: Vec<(u32, String)> = self
            .hits
            .iter()
            .filter(|h| h.selected && !matches!(h.protection, Some(Protection::InUse(_))))
            .map(|h| (h.id, h.path()))
            .collect();
        let Some(scan_root) = self.result.as_ref().map(|r| r.root.clone()) else { return };
        if batch.is_empty() {
            return;
        }
        let settings = self.settings.clone();
        let total_bytes = self.selection().1;
        let progress = Arc::new(delete::Progress::default());
        self.deleting = Some(Deleting { progress: progress.clone(), batch: batch.clone(), total_bytes });
        self.status = None;

        let work = cx.background_spawn({
            let progress = progress.clone();
            async move {
                // What is running now, not when the scan finished.
                let running = inuse::snapshot();
                let mut results = Vec::with_capacity(batch.len());
                for (i, (id, path)) in batch.into_iter().enumerate() {
                    if progress.cancel.load(Relaxed) {
                        break;
                    }
                    progress.current.store(i, Relaxed);
                    // Re-check right before deleting; a failed folder is reported and skipped.
                    let result = delete::verify(&path, &scan_root, &settings, &running)
                        .and_then(|()| delete::delete_tree(&path, &progress));
                    results.push((id, result));
                }
                results
            }
        });
        cx.spawn(async move |this, cx| {
            let results = work.await;
            this.update(cx, |app, cx| app.finish_delete(results, cx)).ok();
        })
        .detach();
        self.tick_while(cx, |app| app.deleting.is_some());
        cx.notify();
    }

    fn cancel_delete(&mut self, cx: &mut Context<Self>) {
        if let Some(d) = &self.deleting {
            d.progress.cancel.store(true, Relaxed);
            cx.notify();
        }
    }

    fn finish_delete(&mut self, results: Vec<(u32, Result<(), String>)>, cx: &mut Context<Self>) {
        let Some(deleting) = self.deleting.take() else { return };
        let cancelled = deleting.progress.cancel.load(Relaxed);
        let freed = deleting.progress.bytes.load(Relaxed);

        let mut gone = 0;
        let mut failed = 0;
        let mut removed = std::collections::HashSet::new();
        for (id, result) in results {
            let Some(hit) = self.hits.iter_mut().find(|h| h.id == id) else { continue };
            match result {
                Ok(()) => {
                    removed.insert(id);
                    gone += 1;
                }
                Err(e) => {
                    failed += 1;
                    hit.error = Some(e);
                    hit.selected = false;
                }
            }
        }
        self.hits.retain(|h| !removed.contains(&h.id));
        self.refresh_view();
        self.hover = None;

        let freed = format::bytes(freed);
        let (text, is_error) = match (failed, cancelled) {
            (0, false) => (format!("Deleted {gone} folders, freed {freed}"), false),
            (_, true) => (format!("Stopped. Deleted {gone} folders, freed {freed}"), true),
            (n, _) => (
                format!("Deleted {gone}, freed {freed}. {n} left alone or stopped early: hover the ⚠ rows for why"),
                true,
            ),
        };
        self.flash(text, is_error, cx);
    }

    // -- Misc ---------------------------------------------------------------

    fn flash(&mut self, text: impl Into<SharedString>, is_error: bool, cx: &mut Context<Self>) {
        self.status = Some((text.into(), is_error));
        self.status_generation += 1;
        let generation = self.status_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(if is_error { 12 } else { 5 })).await;
            this.update(cx, |app, cx| {
                if app.status_generation == generation {
                    app.status = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Add the project of row `ix` to the excludes and drop its rows.
    fn exclude_project(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let Some(project) = self.hits.get(ix).map(|h| h.project.clone()) else { return };
        match self.settings.add_exclude(&project) {
            Ok(()) => {
                let settings = &self.settings;
                self.hits.retain(|h| !settings.is_excluded(&h.path()));
                self.hover = None;
                self.refresh_view();
                self.flash(format!("Excluded {project}. Remove it from the settings file to undo."), false, cx);
            }
            Err(e) => self.flash(format!("Could not save the exclude: {e}"), true, cx),
        }
    }

    /// Open the settings file in Notepad; changes apply on the next scan.
    fn edit_settings(&mut self, cx: &mut Context<Self>) {
        let file = Settings::load().file;
        match file {
            Some(file) => {
                explorer::edit(&file.to_string_lossy());
                self.flash("Editing settings in Notepad. Changes apply on the next scan.", false, cx);
            }
            None => self.flash("No settings file: APPDATA is not set.", true, cx),
        }
    }

    fn reveal(&self, ix: usize) {
        if let Some(hit) = self.hits.get(ix) {
            explorer::reveal(&hit.path());
        }
    }

    fn set_hover(&mut self, hover: Option<usize>, cx: &mut Context<Self>) {
        if self.hover != hover {
            self.hover = hover;
            cx.notify();
        }
    }

    /// Typing goes to the filter; a few keys are shortcuts.
    fn on_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        let ctrl = ks.modifiers.control || ks.modifiers.platform;
        match ks.key.as_str() {
            "backspace" => {
                let mut next = self.filter.clone();
                if ctrl {
                    next.clear();
                } else {
                    next.pop();
                }
                self.set_filter(next, cx);
            }
            "escape" => {
                if self.armed {
                    self.armed = false;
                    cx.notify();
                } else {
                    self.set_filter(String::new(), cx);
                }
            }
            "a" if ctrl => self.toggle_all(cx),
            "f5" => self.start_scan(cx),
            "v" if ctrl => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let line = text.lines().next().unwrap_or("").to_string();
                    self.set_filter(format!("{}{line}", self.filter), cx);
                }
            }
            _ if !ctrl && !ks.modifiers.alt => {
                let Some(ch) = ks.key_char.as_deref().filter(|c| c.chars().all(|ch| !ch.is_control())) else {
                    return;
                };
                self.set_filter(format!("{}{ch}", self.filter), cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Depsterminator {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.now = unix_now();
        let body = if self.result.is_some() && !self.hits.is_empty() {
            self.table(cx).into_any_element()
        } else {
            self.empty_state().into_any_element()
        };

        div()
            .id("root")
            .key_context("Depsterminator")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_col()
            .bg(color(BG))
            .font_family(self.ui_font.clone())
            .text_color(color(TEXT))
            .child(self.title_bar())
            .child(self.toolbar(cx))
            .child(self.stats())
            .when(self.result.is_some() && !self.hits.is_empty(), |d| d.child(self.controls(cx)))
            .child(body)
            .when(self.result.is_some() && !self.hits.is_empty() || self.deleting.is_some(), |d| {
                d.child(self.action_bar(cx))
            })
            .child(self.status_bar())
    }
}

pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
