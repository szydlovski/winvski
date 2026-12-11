//! Application state, actions and the top-level layout.

mod browser;
mod header;
mod treemap_view;

use crate::drives::{self, Drive};
use crate::explorer;
use crate::scan::{self, Method, Progress};
use crate::theme::{self, BG, TEXT, color};
use crate::tree::{ROOT, Tree};
use gpui::{Context, Render, SharedString, Window, div, prelude::*};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use treemap_view::CellCache;

/// UI refresh rate while a scan is running.
const PROGRESS_TICK: Duration = Duration::from_millis(50);

pub struct Rustree {
    ui_font: SharedString,
    drives: Vec<Drive>,
    selected_drive: usize,
    scanning: Option<Scanning>,
    result: Option<ScanResult>,
    /// Folder currently shown in the list and treemap.
    current: u32,
    /// Node under the mouse, in either the list or the treemap.
    hover: Option<u32>,
    cells: CellCache,
}

struct Scanning {
    progress: Arc<Progress>,
    started: Instant,
    /// Used bytes on the drive; the walk's progress yardstick.
    used: u64,
}

struct ScanResult {
    tree: Arc<Tree>,
    method: Method,
    elapsed: Duration,
    dirs: u64,
}

impl Rustree {
    pub fn new(window: &mut Window, _cx: &mut Context<Self>) -> Self {
        let drives = drives::list();
        Self {
            ui_font: theme::ui_font(&window.text_system().all_font_names()).into(),
            selected_drive: drives.iter().position(|d| d.letter == 'C').unwrap_or(0),
            drives,
            scanning: None,
            result: None,
            current: ROOT,
            hover: None,
            cells: CellCache::default(),
        }
    }

    fn tree(&self) -> Option<&Arc<Tree>> {
        self.result.as_ref().map(|r| &r.tree)
    }

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        let Some(drive) = self.drives.get(self.selected_drive).cloned() else { return };
        self.cancel_scan(cx);
        self.result = None;
        self.current = ROOT;
        self.hover = None;

        let progress = Arc::new(Progress::default());
        self.scanning = Some(Scanning { progress: progress.clone(), started: Instant::now(), used: drive.used() });

        let scan = cx.background_spawn({
            let progress = progress.clone();
            async move { scan::scan(&drive.root, &progress) }
        });

        cx.spawn(async move |this, cx| {
            let (tree, method) = scan.await;
            this.update(cx, |app, cx| app.finish_scan(&progress, tree, method, cx)).ok();
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(PROGRESS_TICK).await;
                let running = this.update(cx, |app, cx| {
                    cx.notify();
                    app.scanning.is_some()
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn finish_scan(&mut self, progress: &Arc<Progress>, tree: Tree, method: Method, cx: &mut Context<Self>) {
        // Ignore results of a scan that was cancelled or superseded.
        if !self.scanning.as_ref().is_some_and(|s| Arc::ptr_eq(&s.progress, progress)) {
            return;
        }
        let Some(scanning) = self.scanning.take() else { return };
        self.result = Some(ScanResult {
            tree: Arc::new(tree),
            method,
            elapsed: scanning.started.elapsed(),
            dirs: progress.dirs.load(Relaxed),
        });
        self.cells.invalidate();
        cx.notify();
    }

    fn cancel_scan(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.scanning.take() {
            s.progress.cancel.store(true, Relaxed);
            cx.notify();
        }
    }

    fn select_drive(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.scanning.is_none() {
            self.selected_drive = ix;
            cx.notify();
        }
    }

    /// Show folder `ix`. Files resolve to their parent folder.
    fn open(&mut self, ix: u32, cx: &mut Context<Self>) {
        let Some(tree) = self.tree() else { return };
        let node = tree.node(ix);
        let target = if node.is_dir { ix } else { node.parent };
        if target != self.current {
            self.current = target;
            self.hover = None;
            cx.notify();
        }
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        if let Some(parent) = self.tree().map(|t| t.node(self.current).parent) {
            self.open(parent, cx);
        }
    }

    /// Show `ix` selected in its parent folder in Explorer.
    fn reveal_in_explorer(&self, ix: u32) {
        if let Some(tree) = self.tree() {
            explorer::reveal(&tree.full_path(ix));
        }
    }

    /// Open the folder currently on screen in Explorer.
    fn open_in_explorer(&self) {
        if let Some(tree) = self.tree() {
            explorer::open(&tree.full_path(self.current));
        }
    }

    fn set_hover(&mut self, hover: Option<u32>, cx: &mut Context<Self>) {
        if self.hover != hover {
            self.hover = hover;
            cx.notify();
        }
    }
}

impl Render for Rustree {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.tree().cloned() {
            Some(tree) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.breadcrumb(&tree, cx))
                .child(div().flex().flex_1().min_h_0().child(self.file_list(&tree, cx)).child(self.treemap(&tree, cx)))
                .into_any_element(),
            None => self.empty_state().into_any_element(),
        };

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(color(BG))
            .font_family(self.ui_font.clone())
            .text_color(color(TEXT))
            .child(self.title_bar())
            .child(self.toolbar(cx))
            .child(self.stats())
            .child(body)
            .child(self.status_bar())
    }
}
