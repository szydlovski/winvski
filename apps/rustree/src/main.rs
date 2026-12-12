#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod colors;
mod drives;
mod format;
mod scan;
mod tree;
mod treemap;

use gpui::{App, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use winvski_ui as ui;

fn main() {
    // `rustree <folder>` scans that folder (with the folder walk) right away.
    let folder = std::env::args().nth(1).filter(|a| std::path::Path::new(a).is_dir());

    Application::new().run(move |cx: &mut App| {
        ui::init(cx);
        let bounds = Bounds::centered(None, size(px(1360.), px(860.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                // The app draws its own title bar.
                titlebar: Some(TitlebarOptions {
                    title: Some("rustree".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_min_size: Some(size(px(900.), px(560.))),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| app::Rustree::new(folder, window, cx)),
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
