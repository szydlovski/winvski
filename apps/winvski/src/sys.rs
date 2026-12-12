//! Win32 plumbing: known folders, version resources, Start menu shortcuts, launching, and the
//! window-drag workaround shared with portkilla.

use std::ffi::c_void;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, ReleaseCapture};
use windows::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_RoamingAppData, IShellLinkW, KF_FLAG_CREATE, SHGetKnownFolderPath,
    ShellExecuteW, ShellLink,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_SHOWNORMAL, WM_SYSCOMMAND};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, w};

fn known_folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_CREATE, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as *const c_void));
        path
    }
}

/// `WINVSKI_ROOT` relocates every folder the manager writes to (installs, its state and the
/// Start menu shortcuts) under one directory. Meant for testing; normal use never sets it.
fn test_root() -> Option<PathBuf> {
    std::env::var_os("WINVSKI_ROOT").filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// `%LOCALAPPDATA%\Programs\winvski`: per-user, no admin needed to write.
pub fn install_dir() -> PathBuf {
    match test_root() {
        Some(root) => root.join("Programs").join("winvski"),
        None => known_folder(&FOLDERID_LocalAppData)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()))
            .join("Programs")
            .join("winvski"),
    }
}

/// `%APPDATA%\winvski`: where installs.json lives.
pub fn data_dir() -> PathBuf {
    match test_root() {
        Some(root) => root.join("AppData").join("winvski"),
        None => known_folder(&FOLDERID_RoamingAppData)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()))
            .join("winvski"),
    }
}

/// The per-user Start menu `Programs` folder.
pub fn start_menu_dir() -> PathBuf {
    match test_root() {
        Some(root) => root.join("Start Menu").join("Programs"),
        None => known_folder(&FOLDERID_Programs).unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(r"Microsoft\Windows\Start Menu\Programs")
        }),
    }
}

/// The version an executable declares in its VERSIONINFO resource: the `ProductVersion` string
/// if there is one, else the fixed binary product version. `None` if it has no version resource.
pub fn exe_version(path: &Path) -> Option<String> {
    let file = HSTRING::from(path.as_os_str());
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr() as *mut c_void).ok()?;
        let block = data.as_ptr() as *const c_void;

        // Every declared language/codepage pair, then the common default.
        let mut pairs: Vec<(u16, u16)> = Vec::new();
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(block, w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len).as_bool() && !ptr.is_null() {
            let words = std::slice::from_raw_parts(ptr as *const u16, len as usize / 2);
            pairs.extend(words.chunks_exact(2).map(|c| (c[0], c[1])));
        }
        pairs.push((0x0409, 0x04B0));
        for (lang, cp) in pairs {
            let key = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{cp:04x}\\ProductVersion"));
            let mut ptr: *mut c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(block, &key, &mut ptr, &mut len).as_bool() && !ptr.is_null() && len > 0 {
                let chars = std::slice::from_raw_parts(ptr as *const u16, len as usize);
                let end = chars.iter().position(|&c| c == 0).unwrap_or(chars.len());
                let s = String::from_utf16_lossy(&chars[..end]).trim().replace(", ", ".").replace(',', ".");
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }

        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if VerQueryValueW(block, w!("\\"), &mut ptr, &mut len).as_bool() && !ptr.is_null() {
            let info = &*(ptr as *const VS_FIXEDFILEINFO);
            let (ms, ls) = (info.dwProductVersionMS, info.dwProductVersionLS);
            let parts = [ms >> 16, ms & 0xffff, ls >> 16, ls & 0xffff];
            if parts.iter().any(|&p| p != 0) {
                let v = if parts[3] == 0 {
                    format!("{}.{}.{}", parts[0], parts[1], parts[2])
                } else {
                    format!("{}.{}.{}.{}", parts[0], parts[1], parts[2], parts[3])
                };
                return Some(v);
            }
        }
        None
    }
}

/// Creates (or replaces) `<Start menu>\Programs\<name>.lnk` pointing at `target`.
pub fn create_shortcut(name: &str, target: &Path, description: &str) -> Result<PathBuf, String> {
    let dir = start_menu_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    let lnk = dir.join(format!("{name}.lnk"));
    unsafe {
        // Fine if COM is already up on this thread (S_FALSE / RPC_E_CHANGED_MODE).
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| format!("Shortcut: {}", e.message()))?;
        link.SetPath(&HSTRING::from(target.as_os_str())).map_err(|e| e.message().to_string())?;
        if let Some(dir) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str())).map_err(|e| e.message().to_string())?;
        }
        link.SetDescription(&HSTRING::from(description)).map_err(|e| e.message().to_string())?;
        let file: IPersistFile = link.cast().map_err(|e| e.message().to_string())?;
        file.Save(&HSTRING::from(lnk.as_os_str()), true).map_err(|e| format!("Shortcut: {}", e.message()))?;
    }
    Ok(lnk)
}

/// Starts an executable through the shell, so a tool whose manifest says
/// `requireAdministrator` gets its UAC prompt instead of failing with "elevation required".
pub fn launch(path: &Path) -> Result<(), String> {
    let exe = HSTRING::from(path.as_os_str());
    let dir = path.parent().map(|d| HSTRING::from(d.as_os_str())).unwrap_or_default();
    let result = unsafe { ShellExecuteW(None, w!("open"), &exe, PCWSTR::null(), &dir, SW_SHOWNORMAL) };
    if result.0 as isize > 32 {
        Ok(())
    } else if result.0 as isize == 5 {
        Err("Launch cancelled.".into())
    } else {
        Err(format!("Could not start {} (error {}).", path.display(), result.0 as isize))
    }
}

/// Opens Explorer with `path` selected.
pub fn reveal(path: &Path) {
    let args = HSTRING::from(format!("/select,\"{}\"", path.display()));
    unsafe {
        ShellExecuteW(None, w!("open"), w!("explorer.exe"), &args, PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Hand the active window to Windows' native move loop, exactly as if the user had grabbed a
/// real title bar. (gpui 0.2 has no `start_window_move` on Windows.)
pub fn begin_window_drag() {
    const SC_DRAGMOVE: usize = 0xF012; // SC_MOVE | HTCAPTION
    unsafe {
        let hwnd = GetActiveWindow();
        if hwnd.is_invalid() {
            return;
        }
        let _ = ReleaseCapture();
        let _ = PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(SC_DRAGMOVE), LPARAM(0));
    }
}

/// The release build is a GUI-subsystem exe; for command-line use, print into the console it
/// was started from (unless output is already redirected to a file or pipe).
pub fn attach_parent_console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
    unsafe {
        let redirected = GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|h| !h.is_invalid() && !h.0.is_null());
        if !redirected {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}
