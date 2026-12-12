//! Application state, actions and the top-level layout.
//!
//! The scan yields one [`Hit`] per dependency folder, and deletion stays per folder. The list
//! groups them by project for display: one [`Row`] per project, and selecting a row selects its
//! folders.

mod header;
mod table;

use crate::delete;
use crate::drives::{self, Drive};
use crate::format;
use crate::inuse;
use crate::scan::{self, Hit, Method, Progress, Protection};
use crate::settings::Settings;
use gpui::{Context, FocusHandle, KeyDownEvent, Render, Window, div, prelude::*};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use winvski_sys::explorer;
use winvski_ui::{self as ui, Tone};

/// UI refresh rate while a scan or a delete is running.
const PROGRESS_TICK: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    /// Largest first.
    Size,
    /// Oldest first.
    Age,
}

/// The kind bar's filter: one folder name, or everything outside the named segments.
#[derive(Clone, PartialEq, Eq)]
pub enum KindFilter {
    Name(String),
    Other,
}

/// One project in the list: the folder holding one or more dependency folders.
pub struct Row {
    pub project: String,
    /// The project folder's own name.
    pub name: String,
    /// Indices into `hits` that pass the filters, largest first.
    pub hits: Vec<usize>,
    pub size: u64,
    /// Unix seconds; the same for every folder of a project.
    pub touched: i64,
}

pub struct Depsterminator {
    focus: FocusHandle,
    elevated: bool,
    drives: Vec<Drive>,
    selected_drive: usize,
    picker_open: bool,
    scanning: Option<Scanning>,
    result: Option<ScanResult>,
    hits: Vec<Hit>,
    /// Folder names (lowercase) by total size, largest first; feeds the kind bar.
    kinds: Vec<(String, u64)>,
    /// Projects that pass the filters, in display order.
    rows: Vec<Row>,
    sort: SortKey,
    filter: String,
    kind_filter: Option<KindFilter>,
    /// The highlighted "Untouched for" segment, in days; None is "Any".
    age_pick: Option<i64>,
    /// Row (index into `rows`) under the mouse.
    hover: Option<usize>,
    /// Last row clicked, for shift+click ranges (index into `rows`).
    anchor: Option<usize>,
    arm: ui::Arm<()>,
    deleting: Option<Deleting>,
    flash: ui::Flash,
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
    /// "on C:" or "in my-folder", for the header.
    place: String,
}

struct Deleting {
    progress: Arc<delete::Progress>,
    /// (hit id, display path) of each folder in the batch.
    batch: Vec<(u32, String)>,
    total_bytes: u64,
}

/// What a row may do, from its folders' protections.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Free,
    /// Every folder is in use by a running program: nothing to select.
    Locked,
    /// Touched recently: left out of bulk selection.
    Recent,
}

impl Depsterminator {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut drives = drives::list();
        let folders: Vec<Drive> = std::env::args().skip(1).filter_map(|a| drives::folder(&a)).collect();
        let from_args = !folders.is_empty();
        let selected_drive =
            if folders.is_empty() { drives.iter().position(|d| d.title == "C:").unwrap_or(0) } else { drives.len() };
        drives.extend(folders);

        let focus = cx.focus_handle();
        window.focus(&focus);
        let mut app = Self {
            focus,
            elevated: winvski_sys::is_elevated(),
            drives,
            selected_drive,
            picker_open: false,
            scanning: None,
            result: None,
            hits: Vec::new(),
            kinds: Vec::new(),
            rows: Vec::new(),
            sort: SortKey::Size,
            filter: String::new(),
            kind_filter: None,
            age_pick: None,
            hover: None,
            anchor: None,
            arm: ui::Arm::default(),
            deleting: None,
            flash: ui::Flash::default(),
            now: unix_now(),
            settings: Settings::load(),
            checking_use: false,
        };
        // A folder named on the command line is an explicit request: scan it straight away.
        if from_args {
            app.start_scan(cx);
        }
        app
    }

    fn busy(&self) -> bool {
        self.scanning.is_some() || self.deleting.is_some()
    }

    fn arm_field(app: &mut Self) -> &mut ui::Arm<()> {
        &mut app.arm
    }

    fn flash_field(app: &mut Self) -> &mut ui::Flash {
        &mut app.flash
    }

    fn show(&mut self, text: impl Into<gpui::SharedString>, tone: Tone, cx: &mut Context<Self>) {
        ui::Flash::show(self, cx, Self::flash_field, text, tone);
    }

    /// "on C:" for a drive, "in name" for a folder.
    fn place(drive: &Drive) -> String {
        if drive.root.len() <= 3 { format!("on {}", drive.title) } else { format!("in {}", drive.title) }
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
        self.kind_filter = None;
        self.age_pick = None;
        self.refresh_view();
        self.hover = None;
        self.arm.disarm();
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
            this.update(cx, |app, cx| app.finish_scan(&progress, hits, method, &drive, cx)).ok();
        })
        .detach();
        self.tick_while(cx, |app| app.scanning.is_some());
    }

    fn finish_scan(
        &mut self,
        progress: &Arc<Progress>,
        hits: Vec<Hit>,
        method: Method,
        drive: &Drive,
        cx: &mut Context<Self>,
    ) {
        // Ignore results of a scan that was cancelled or superseded.
        if !self.scanning.as_ref().is_some_and(|s| Arc::ptr_eq(&s.progress, progress)) {
            return;
        }
        let Some(scanning) = self.scanning.take() else { return };
        self.result = Some(ScanResult {
            method,
            elapsed: scanning.started.elapsed(),
            root: drive.root.clone(),
            place: Self::place(drive),
        });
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

    fn toggle_picker(&mut self, cx: &mut Context<Self>) {
        self.picker_open = !self.picker_open && !self.busy();
        cx.notify();
    }

    fn close_picker(&mut self, cx: &mut Context<Self>) {
        if self.picker_open {
            self.picker_open = false;
            cx.notify();
        }
    }

    /// Pick a drive or folder from the menu and scan it.
    fn select_drive(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.picker_open = false;
        if !self.busy() && ix < self.drives.len() {
            self.selected_drive = ix;
            self.start_scan(cx);
        }
        cx.notify();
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

    // -- Grouping, sorting, filtering --------------------------------------

    /// Rebuild the kind totals and the project rows from `hits` and the filters.
    fn refresh_view(&mut self) {
        let mut totals: HashMap<String, u64> = HashMap::new();
        for h in &self.hits {
            *totals.entry(kind_key(h)).or_default() += h.size;
        }
        let mut kinds: Vec<(String, u64)> = totals.into_iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        self.kinds = kinds;
        // A filter whose kind is gone (all deleted, or no longer named in the bar) is dropped.
        if let Some(f) = &self.kind_filter
            && !self.segments().iter().any(|(_, _, sf)| sf == f)
        {
            self.kind_filter = None;
        }

        let needle = self.filter.to_lowercase();
        let named = self.named_kinds();
        let mut index: HashMap<&str, usize> = HashMap::new();
        let mut rows: Vec<Row> = Vec::new();
        for (i, h) in self.hits.iter().enumerate() {
            let kind_ok = match &self.kind_filter {
                None => true,
                Some(KindFilter::Name(name)) => kind_key(h) == *name,
                Some(KindFilter::Other) => !named.contains(&kind_key(h)),
            };
            let text_ok = needle.is_empty()
                || h.path().to_lowercase().contains(&needle)
                || h.kind.to_lowercase().contains(&needle);
            if !kind_ok || !text_ok {
                continue;
            }
            let at = *index.entry(h.project.as_str()).or_insert_with(|| {
                rows.push(Row {
                    project: h.project.clone(),
                    name: project_name(&h.project),
                    hits: Vec::new(),
                    size: 0,
                    touched: h.touched,
                });
                rows.len() - 1
            });
            let row = &mut rows[at];
            row.hits.push(i);
            row.size += h.size;
            row.touched = row.touched.max(h.touched);
        }
        let hits = &self.hits;
        for row in &mut rows {
            row.hits.sort_by(|&a, &b| hits[b].size.cmp(&hits[a].size));
        }
        rows.sort_by(|a, b| match self.sort {
            SortKey::Size => b.size.cmp(&a.size),
            SortKey::Age => a.touched.cmp(&b.touched).then_with(|| b.size.cmp(&a.size)),
        });
        self.rows = rows;
        self.anchor = None;
        self.hover = None;
    }

    /// The kind bar: `(label, bytes, filter)`. Every kind when there are at most three, otherwise
    /// the two largest plus "Other".
    pub fn segments(&self) -> Vec<(String, u64, KindFilter)> {
        if self.kinds.len() <= 3 {
            return self.kinds.iter().map(|(k, b)| (k.clone(), *b, KindFilter::Name(k.clone()))).collect();
        }
        let mut out: Vec<_> =
            self.kinds[..2].iter().map(|(k, b)| (k.clone(), *b, KindFilter::Name(k.clone()))).collect();
        out.push(("Other".into(), self.kinds[2..].iter().map(|(_, b)| b).sum(), KindFilter::Other));
        out
    }

    /// Kinds shown by name in the bar (everything else is "Other").
    fn named_kinds(&self) -> Vec<String> {
        let n = if self.kinds.len() <= 3 { self.kinds.len() } else { 2 };
        self.kinds[..n].iter().map(|(k, _)| k.clone()).collect()
    }

    fn toggle_kind(&mut self, filter: KindFilter, cx: &mut Context<Self>) {
        self.kind_filter = if self.kind_filter.as_ref() == Some(&filter) { None } else { Some(filter) };
        self.refresh_view();
        cx.notify();
    }

    fn toggle_sort(&mut self, cx: &mut Context<Self>) {
        self.sort = match self.sort {
            SortKey::Size => SortKey::Age,
            SortKey::Age => SortKey::Size,
        };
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

    // -- Selection -----------------------------------------------------------

    pub fn row_state(&self, row: &Row) -> RowState {
        let hits = row.hits.iter().map(|&i| &self.hits[i]);
        if hits.clone().all(|h| matches!(h.protection, Some(Protection::InUse(_)))) {
            RowState::Locked
        } else if hits.clone().any(|h| h.protection == Some(Protection::Recent)) {
            RowState::Recent
        } else {
            RowState::Free
        }
    }

    /// Folders of `row` a click may select: everything not in use.
    fn clickable<'a>(&'a self, row: &'a Row) -> impl Iterator<Item = usize> + 'a {
        row.hits.iter().copied().filter(|&i| !matches!(self.hits[i].protection, Some(Protection::InUse(_))))
    }

    pub fn row_check(&self, row: &Row) -> ui::Check {
        let (n, sel) = self.clickable(row).fold((0, 0), |(n, s), i| (n + 1, s + self.hits[i].selected as usize));
        match sel {
            0 => ui::Check::Off,
            s if s == n => ui::Check::On,
            _ => ui::Check::Some,
        }
    }

    /// A selection change by hand: disarm and forget the age pick.
    fn selection_changed(&mut self, cx: &mut Context<Self>) {
        self.arm.disarm();
        self.age_pick = None;
        cx.notify();
    }

    /// Click on row `pos`; shift extends from the last click.
    fn click_row(&mut self, pos: usize, shift: bool, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let Some(row) = self.rows.get(pos) else { return };
        if self.row_state(row) == RowState::Locked {
            let who = self.in_use_by(row).unwrap_or_default();
            self.show(format!("In use by {who}. Close it and rescan to delete this project."), Tone::Warn, cx);
            return;
        }
        match self.anchor.filter(|_| shift) {
            Some(anchor) => {
                // Ranges are bulk selection: protected folders are left out.
                let value = self.rows.get(anchor).is_some_and(|r| self.row_check(r) != ui::Check::Off);
                let (lo, hi) = (anchor.min(pos), anchor.max(pos));
                let ids: Vec<usize> = self.rows[lo..=hi].iter().flat_map(|r| r.hits.iter().copied()).collect();
                for i in ids {
                    let h = &mut self.hits[i];
                    if !value {
                        h.selected = false;
                    } else if h.protection.is_none() {
                        h.selected = true;
                    }
                }
            }
            None => {
                let value = self.row_check(row) != ui::Check::On;
                let ids: Vec<usize> = self.clickable(row).collect();
                for i in ids {
                    self.hits[i].selected = value;
                }
                self.anchor = Some(pos);
            }
        }
        self.selection_changed(cx);
    }

    fn in_use_by(&self, row: &Row) -> Option<String> {
        row.hits.iter().find_map(|&i| match &self.hits[i].protection {
            Some(Protection::InUse(who)) => Some(who.split(" (").next().unwrap_or(who).to_string()),
            _ => None,
        })
    }

    fn visible_bulk(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows.iter().flat_map(|r| r.hits.iter().copied()).filter(|&i| self.hits[i].protection.is_none())
    }

    /// Select every visible unprotected folder, or clear the visible selection.
    fn toggle_all(&mut self, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let all = {
            let mut bulk = self.visible_bulk().peekable();
            bulk.peek().is_some() && bulk.all(|i| self.hits[i].selected)
        };
        let ids: Vec<usize> = self.rows.iter().flat_map(|r| r.hits.iter().copied()).collect();
        for i in ids {
            let h = &mut self.hits[i];
            h.selected = !all && h.protection.is_none();
        }
        self.selection_changed(cx);
    }

    /// "Untouched for": select exactly the visible unprotected projects older than `days`; `None`
    /// ("Any") clears the selection.
    fn pick_age(&mut self, days: Option<i64>, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        self.hits.iter_mut().for_each(|h| h.selected = false);
        if let Some(days) = days {
            let cutoff = unix_now() - days * 86_400;
            let ids: Vec<usize> = self.visible_bulk().collect();
            for i in ids {
                let h = &mut self.hits[i];
                h.selected = h.touched > 0 && h.touched < cutoff;
            }
        }
        self.arm.disarm();
        self.age_pick = days;
        if days.is_some() && !self.hits.iter().any(|h| h.selected) {
            self.show("No unprotected projects are that old", Tone::Muted, cx);
        }
        cx.notify();
    }

    /// (folders, bytes, projects) selected.
    pub fn selection(&self) -> (usize, u64, usize) {
        let mut projects = HashSet::new();
        let (n, bytes) = self.hits.iter().filter(|h| h.selected).fold((0, 0), |(n, b), h| {
            projects.insert(h.project.as_str());
            (n + 1, b + h.size)
        });
        (n, bytes, projects.len())
    }

    // -- Deleting (arm, then confirm) --------------------------------------

    fn delete_clicked(&mut self, cx: &mut Context<Self>) {
        if self.busy() || self.selection().0 == 0 {
            return;
        }
        if ui::Arm::click(self, cx, Self::arm_field, ()) {
            self.start_delete(cx);
        }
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
        self.flash.clear();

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
        let mut removed = HashSet::new();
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
        self.age_pick = None;
        self.refresh_view();

        let freed = format::bytes(freed);
        let folders = |n: usize| if n == 1 { "1 folder".to_string() } else { format!("{n} folders") };
        let (text, tone) = match (failed, cancelled) {
            (0, false) => (format!("Deleted {} · {freed} freed", folders(gone)), Tone::Ok),
            (_, true) => (format!("Stopped. Deleted {} · {freed} freed", folders(gone)), Tone::Warn),
            (n, _) => (
                format!(
                    "Deleted {} · {freed} freed. {n} left alone or stopped early: hover the ⚠ rows for why",
                    folders(gone)
                ),
                Tone::Warn,
            ),
        };
        self.show(text, tone, cx);
    }

    // -- Misc ---------------------------------------------------------------

    /// Add the project of row `pos` to the excludes and drop its folders.
    fn exclude_project(&mut self, pos: usize, cx: &mut Context<Self>) {
        if self.deleting.is_some() {
            return;
        }
        let Some(project) = self.rows.get(pos).map(|r| r.project.clone()) else { return };
        match self.settings.add_exclude(&project) {
            Ok(()) => {
                let settings = &self.settings;
                self.hits.retain(|h| !settings.is_excluded(&h.path()));
                self.arm.disarm();
                self.refresh_view();
                self.show(format!("Excluded {project}. Remove it from the settings file to undo."), Tone::Ok, cx);
            }
            Err(e) => self.show(format!("Could not save the exclude: {e}"), Tone::Danger, cx),
        }
    }

    /// Open the settings file in Notepad; changes apply on the next scan.
    fn edit_settings(&mut self, cx: &mut Context<Self>) {
        match Settings::load().file {
            Some(file) => {
                explorer::edit(&file.to_string_lossy());
                self.show("Editing settings in Notepad. Changes apply on the next scan.", Tone::Muted, cx);
            }
            None => self.show("No settings file: APPDATA is not set.", Tone::Danger, cx),
        }
    }

    fn reveal(&self, pos: usize) {
        if let Some(row) = self.rows.get(pos) {
            explorer::open(&row.project);
        }
    }

    fn restart_as_admin(&mut self, cx: &mut Context<Self>) {
        match winvski_sys::relaunch_as_admin() {
            Ok(()) => cx.quit(),
            Err(e) => self.show(e, Tone::Danger, cx),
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
                if self.arm.any() {
                    self.arm.disarm();
                    cx.notify();
                } else if self.picker_open {
                    self.close_picker(cx);
                } else if !self.filter.is_empty() {
                    self.set_filter(String::new(), cx);
                } else if self.kind_filter.is_some() {
                    self.kind_filter = None;
                    self.refresh_view();
                    cx.notify();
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.now = unix_now();
        let listed = self.result.is_some() && !self.hits.is_empty();
        let body = if listed { self.list(cx).into_any_element() } else { self.empty(cx).into_any_element() };
        let extra = (!self.elevated).then(|| {
            ui::not_admin(false)
                .on_click(cx.listener(|app, _: &gpui::ClickEvent, _, cx| app.restart_as_admin(cx)))
                .into_any_element()
        });

        div()
            .id("root")
            .key_context("Depsterminator")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .flex_col()
            .bg(ui::color(ui::BG))
            .font_family(ui::font())
            .text_color(ui::color(ui::TEXT))
            .child(ui::title_bar(ui::Tool::Depsterminator, env!("CARGO_PKG_VERSION"), true, extra))
            .child(self.header(window, cx))
            .when(listed, |d| d.child(self.controls(window, cx)))
            .child(body)
            .child(self.bottom(cx))
    }
}

/// The kind a folder counts under in the bar and the row: its name, lowercased.
fn kind_key(h: &Hit) -> String {
    h.folder.to_lowercase()
}

/// `C:\dev\app` → `app`.
fn project_name(project: &str) -> String {
    project.trim_end_matches('\\').rsplit('\\').next().filter(|s| !s.is_empty()).unwrap_or(project).to_string()
}

pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
