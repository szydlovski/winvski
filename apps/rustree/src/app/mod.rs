//! Application state, actions and the top-level layout.

mod browser;
mod header;
mod treemap_view;

use crate::drives::{self, Drive};
use crate::scan::{self, Method, Progress};
use crate::tree::{ROOT, Tree};
use gpui::{
    ClickEvent, Context, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent, Render, Window, div, prelude::*,
};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use treemap_view::CellCache;
use winvski_sys::explorer;
use winvski_ui::{self as ui, Flash, Tone, Tool};

/// UI refresh rate while a scan is running.
const PROGRESS_TICK: Duration = Duration::from_millis(50);

pub struct Rustree {
    focus: FocusHandle,
    elevated: bool,
    drives: Vec<Drive>,
    selected_drive: usize,
    /// A folder given on the command line; scanned instead of the selected drive until a drive
    /// tab is clicked.
    folder: Option<String>,
    scanning: Option<Scanning>,
    result: Option<ScanResult>,
    /// Folder currently shown in the list and treemap.
    current: u32,
    /// Node under the mouse, in either the list or the treemap.
    hover: Option<u32>,
    cells: CellCache,
    flash: Flash,
}

struct Scanning {
    progress: Arc<Progress>,
    started: Instant,
    /// Used bytes on the drive; the walk's progress yardstick (0 for a folder: unknown).
    used: u64,
    /// A whole drive, as opposed to one folder.
    drive: bool,
}

struct ScanResult {
    tree: Arc<Tree>,
    method: Method,
    elapsed: Duration,
    dirs: u64,
    drive: bool,
}

impl Rustree {
    pub fn new(folder: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        let drives = drives::list();
        let mut app = Self {
            focus,
            elevated: winvski_sys::is_elevated(),
            selected_drive: drives.iter().position(|d| d.letter == 'C').unwrap_or(0),
            drives,
            folder: folder.map(|f| normalize_folder(&f)),
            scanning: None,
            result: None,
            current: ROOT,
            hover: None,
            cells: CellCache::default(),
            flash: Flash::default(),
        };
        if app.folder.is_some() {
            app.start_scan(cx);
        }
        app
    }

    fn tree(&self) -> Option<&Arc<Tree>> {
        self.result.as_ref().map(|r| &r.tree)
    }

    fn start_scan(&mut self, cx: &mut Context<Self>) {
        let (root, used, drive) = match &self.folder {
            Some(folder) => (folder.clone(), 0, false),
            None => {
                let Some(d) = self.drives.get(self.selected_drive) else { return };
                (d.root.clone(), d.used(), true)
            }
        };
        self.cancel_scan(cx);
        self.result = None;
        self.current = ROOT;
        self.hover = None;

        let progress = Arc::new(Progress::default());
        self.scanning = Some(Scanning { progress: progress.clone(), started: Instant::now(), used, drive });

        let scan = cx.background_spawn({
            let progress = progress.clone();
            async move { if drive { scan::scan(&root, &progress) } else { scan::scan_folder(&root, &progress) } }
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
            drive: scanning.drive,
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
            self.folder = None;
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

    fn restart_as_admin(&mut self, cx: &mut Context<Self>) {
        match winvski_sys::relaunch_as_admin() {
            Ok(()) => cx.quit(),
            Err(e) => Flash::show(self, cx, |a| &mut a.flash, e, Tone::Danger),
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "f5" => self.start_scan(cx),
            "backspace" => self.go_up(cx),
            "escape" if self.scanning.is_some() => {
                self.cancel_scan(cx);
                Flash::show(self, cx, |a| &mut a.flash, "Scan cancelled", Tone::Muted);
            }
            _ => {}
        }
    }

    /// The bottom bar: a flash message, else the item under the mouse.
    fn status(&self) -> (String, Tone) {
        if let Some((text, tone)) = self.flash.get() {
            return (text.to_string(), tone);
        }
        match (self.tree(), self.hover) {
            (Some(tree), Some(ix)) => {
                let node = tree.node(ix);
                let mut text = format!("{} · {}", tree.full_path(ix), crate::format::bytes(node.size));
                if node.is_dir {
                    text += &format!(" · {} files", crate::format::count(node.items));
                }
                (text, Tone::Muted)
            }
            _ => (String::new(), Tone::Muted),
        }
    }
}

/// `C:\Users\me\` → `C:\Users\me`, but `C:\` stays as is.
fn normalize_folder(folder: &str) -> String {
    let path = std::fs::canonicalize(folder).map(|p| p.to_string_lossy().into_owned()).unwrap_or(folder.into());
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let trimmed = path.trim_end_matches('\\');
    if trimmed.len() == 2 && trimmed.ends_with(':') { format!("{trimmed}\\") } else { trimmed.to_string() }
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
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .gap(gpui::px(8.))
                        .pr(gpui::px(8.))
                        .pb(gpui::px(8.))
                        .child(self.file_list(&tree, cx))
                        .child(self.treemap(&tree, cx)),
                )
                .on_mouse_down(MouseButton::Right, cx.listener(|app, _: &MouseDownEvent, _, cx| app.go_up(cx)))
                .into_any_element(),
            None => self.empty_state().into_any_element(),
        };

        let not_admin = (!self.elevated).then(|| {
            ui::not_admin(false)
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| app.restart_as_admin(cx)))
                .into_any_element()
        });
        let (status, tone) = self.status();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ui::color(ui::BG))
            .font_family(ui::font())
            .text_color(ui::color(ui::TEXT))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _: &MouseDownEvent, window, _| window.focus(&app.focus)),
            )
            .child(ui::title_bar(Tool::Rustree, env!("CARGO_PKG_VERSION"), true, not_admin))
            .child(self.header(cx))
            .child(body)
            .child(ui::status_bar(status, tone))
    }
}
