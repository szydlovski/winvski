//! Windows helpers shared by every winvski app.
//!
//! - [`is_elevated`] / [`relaunch_as_admin`]: the admin state every elevated app shows in its title
//!   bar, and the "Restart as admin" action behind it.
//! - [`explorer`]: open a folder, or reveal a file, in Explorer.
//! - [`data_dir`]: `%APPDATA%\winvski\<tool>\`, the one place a tool may keep state.

use std::path::PathBuf;

/// Is this process running with an elevated (admin) token?
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

/// Start a new, elevated copy of this exe with the same arguments (UAC "runas"). On success the
/// caller should quit. Fails when the user cancels the UAC prompt.
#[cfg(windows)]
pub fn relaunch_as_admin() -> Result<(), String> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, PCWSTR, w};

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let args: Vec<String> = std::env::args().skip(1).map(|a| format!("\"{}\"", a.replace('"', "\\\""))).collect();
    let exe = HSTRING::from(exe.as_os_str());
    let params = HSTRING::from(args.join(" "));
    let params = if args.is_empty() { PCWSTR::null() } else { PCWSTR(params.as_ptr()) };
    let result = unsafe { ShellExecuteW(None, w!("runas"), &exe, params, PCWSTR::null(), SW_SHOWNORMAL) };
    // ShellExecute returns a value > 32 on success.
    if result.0 as isize > 32 { Ok(()) } else { Err("Elevation was cancelled.".into()) }
}

#[cfg(not(windows))]
pub fn relaunch_as_admin() -> Result<(), String> {
    Err("Not supported on this platform.".into())
}

/// `%APPDATA%\winvski\<tool>\`, the only folder a winvski tool writes its own state to. Not created
/// here; create it when you first write. `None` when `%APPDATA%` is not set.
pub fn data_dir(tool: &str) -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(appdata).join("winvski").join(tool))
}

/// Hand paths to Windows Explorer and friends.
pub mod explorer {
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
}
