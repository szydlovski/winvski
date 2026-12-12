//! Fetching bytes: WinHTTP for `http(s)://`, the file system for everything else.
//!
//! WinHTTP ships with every Windows version, so HTTPS costs no TLS stack, certificate store or
//! async runtime in the exe: the OS does TLS (with its own certificate store and proxy settings).
//! Integrity does not depend on the transport anyway: the manifest is checked against an ed25519
//! signature and every download against the sha256 in the signed manifest.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Bytes received so far and the expected total (0 while unknown), for progress display.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        (total > 0).then(|| (self.done.load(Ordering::Relaxed) as f32 / total as f32).min(1.))
    }
}

/// Refuse to buffer anything absurd: the tools are a few MiB each.
const MAX_BYTES: u64 = 256 * 1024 * 1024;

pub fn is_remote(location: &str) -> bool {
    let lower = location.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Turns `location` into something [`fetch`] understands, relative to `base` (the manifest's own
/// location) when it is neither a URL nor an absolute path. Lets a local test manifest say
/// `"url": "rustree.exe"`.
pub fn resolve(base: &str, location: &str) -> String {
    if is_remote(location) {
        return location.to_string();
    }
    if let Some(path) = file_url_path(location) {
        return path.display().to_string();
    }
    if PathBuf::from(location).is_absolute() {
        return location.to_string();
    }
    if is_remote(base) {
        let cut = base.find(['?', '#']).unwrap_or(base.len());
        let base = &base[..cut];
        let dir = &base[..base.rfind('/').map_or(base.len(), |i| i + 1)];
        return format!("{dir}{location}");
    }
    let base = file_url_path(base).unwrap_or_else(|| PathBuf::from(base));
    base.parent().map(|d| d.join(location)).unwrap_or_else(|| PathBuf::from(location)).display().to_string()
}

fn file_url_path(location: &str) -> Option<PathBuf> {
    let rest = location.strip_prefix("file:///").or_else(|| location.strip_prefix("file://"))?;
    Some(PathBuf::from(rest.replace("%20", " ").replace('/', "\\")))
}

pub fn fetch(location: &str, progress: Option<&Arc<Progress>>) -> Result<Vec<u8>, String> {
    if is_remote(location) {
        return http_get(location, progress);
    }
    let path = file_url_path(location).unwrap_or_else(|| PathBuf::from(location));
    let bytes = std::fs::read(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if let Some(p) = progress {
        p.total.store(bytes.len() as u64, Ordering::Relaxed);
        p.done.store(bytes.len() as u64, Ordering::Relaxed);
    }
    Ok(bytes)
}

#[cfg(windows)]
fn http_get(url: &str, progress: Option<&Arc<Progress>>) -> Result<Vec<u8>, String> {
    use std::ffi::c_void;
    use windows::Win32::Networking::WinHttp::*;
    use windows::core::{PCWSTR, w};

    /// Closes a WinHTTP handle on every exit path.
    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    let _ = WinHttpCloseHandle(self.0);
                }
            }
        }
    }
    let check = |h: *mut c_void, what: &str| -> Result<Handle, String> {
        if h.is_null() {
            Err(format!("{what} failed: {}", windows::core::Error::from_win32().message()))
        } else {
            Ok(Handle(h))
        }
    };
    let err = |what: &str, e: windows::core::Error| format!("{what}: {}", e.message().trim());

    let wide: Vec<u16> = url.encode_utf16().collect();
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwSchemeLength: u32::MAX,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwExtraInfoLength: u32::MAX,
        ..Default::default()
    };
    unsafe { WinHttpCrackUrl(&wide, 0, &mut parts) }.map_err(|e| err("Bad URL", e))?;
    let slice = |p: windows::core::PWSTR, len: u32| -> Vec<u16> {
        if p.is_null() {
            vec![0]
        } else {
            unsafe { std::slice::from_raw_parts(p.0, len as usize) }.iter().copied().chain([0]).collect()
        }
    };
    let host = slice(parts.lpszHostName, parts.dwHostNameLength);
    let mut path = slice(parts.lpszUrlPath, parts.dwUrlPathLength);
    path.pop();
    path.extend(slice(parts.lpszExtraInfo, parts.dwExtraInfoLength));
    if path.len() == 1 {
        path.insert(0, '/' as u16);
    }
    let secure = parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;

    unsafe {
        let agent = format!("winvski/{}\0", env!("CARGO_PKG_VERSION")).encode_utf16().collect::<Vec<u16>>();
        let session = check(
            WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0),
            "WinHttpOpen",
        )?;
        let _ = WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 60_000);
        let connect = check(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), parts.nPort, 0), "Connecting")?;
        let request = check(
            WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                PCWSTR(path.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) },
            ),
            "Opening the request",
        )?;
        // Redirects (GitHub release assets go through one) are followed by default; WinHTTP
        // refuses an https -> http downgrade on its own.
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(|e| err("Could not reach the server", e))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| err("No response", e))?;

        let mut status = 0u32;
        let mut len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut u32 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .map_err(|e| err("Bad response", e))?;
        if status != 200 {
            return Err(format!("The server answered HTTP {status} for {url}"));
        }

        let mut total = 0u64;
        let mut len = size_of::<u64>() as u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            PCWSTR::null(),
            Some(&mut total as *mut u64 as *mut c_void),
            &mut len,
            std::ptr::null_mut(),
        )
        .is_err()
        {
            total = 0;
        }
        if total > MAX_BYTES {
            return Err(format!("{url} is too large ({total} bytes)."));
        }
        if let Some(p) = progress {
            p.total.store(total, Ordering::Relaxed);
            p.done.store(0, Ordering::Relaxed);
        }

        let mut body = Vec::with_capacity(total as usize);
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(request.0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut read)
                .map_err(|e| err("Download interrupted", e))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&buf[..read as usize]);
            if body.len() as u64 > MAX_BYTES {
                return Err(format!("{url} is too large."));
            }
            if let Some(p) = progress {
                p.done.store(body.len() as u64, Ordering::Relaxed);
            }
        }
        Ok(body)
    }
}

#[cfg(not(windows))]
fn http_get(_url: &str, _progress: Option<&Arc<Progress>>) -> Result<Vec<u8>, String> {
    Err("HTTP is only implemented on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::resolve;

    #[test]
    fn resolves_relative_locations() {
        assert_eq!(resolve("https://x.io/w/manifest.json", "a.exe"), "https://x.io/w/a.exe");
        assert_eq!(resolve("https://x.io/w/manifest.json", "https://y.io/b.exe"), "https://y.io/b.exe");
        assert_eq!(resolve(r"C:\srv\manifest.json", "a.exe"), r"C:\srv\a.exe");
        assert_eq!(resolve(r"C:\srv\manifest.json", r"D:\b.exe"), r"D:\b.exe");
    }
}
