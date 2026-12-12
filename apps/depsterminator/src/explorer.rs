//! Hand paths to Windows Explorer.

/// Open `folder` in a new Explorer window.
pub fn open(folder: &str) {
    if is_drive_root(folder) {
        // `"C:\"` would read as an escaped quote; a bare drive root has no spaces anyway.
        spawn(folder);
    } else {
        spawn(&format!("\"{folder}\""));
    }
}

/// Open the parent folder of `path` with `path` selected.
pub fn reveal(path: &str) {
    if is_drive_root(path) {
        open(path);
    } else {
        spawn(&format!("/select,\"{path}\""));
    }
}

/// Open a text file in Notepad.
pub fn edit(file: &str) {
    let _ = std::process::Command::new("notepad.exe").arg(file).spawn();
}

fn is_drive_root(path: &str) -> bool {
    path.len() <= 3 && path.ends_with(":\\")
}

#[cfg(windows)]
fn spawn(args: &str) {
    use std::os::windows::process::CommandExt;
    // Explorer wants `/select,"C:\a b\c"` verbatim, which std's own quoting would mangle.
    // Failure to launch Explorer is not worth surfacing; there is nothing to retry.
    let _ = std::process::Command::new("explorer.exe").raw_arg(args).spawn();
}

#[cfg(not(windows))]
fn spawn(_args: &str) {}
