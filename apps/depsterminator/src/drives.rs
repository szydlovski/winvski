//! Enumerate mounted drives with capacity info, plus folders given on the
//! command line (scanned with the folder walk).

#[derive(Clone, Debug)]
pub struct Drive {
    /// e.g. "C:\", or a folder path
    pub root: String,
    /// e.g. "C:", or the folder's name
    pub title: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

impl Drive {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }
}

#[cfg(windows)]
pub fn list() -> Vec<Drive> {
    use windows::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    use windows::core::PCWSTR;

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    const DRIVE_REMOTE: u32 = 4;
    const DRIVE_RAMDISK: u32 = 6;

    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
        let p = PCWSTR(wide.as_ptr());

        let kind = unsafe { GetDriveTypeW(p) };
        if !matches!(kind, DRIVE_FIXED | DRIVE_REMOVABLE | DRIVE_REMOTE | DRIVE_RAMDISK) {
            continue;
        }

        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if unsafe { GetDiskFreeSpaceExW(p, Some(&mut avail), Some(&mut total), Some(&mut free)) }.is_err() {
            continue; // no media
        }

        let mut label_buf = [0u16; 261];
        let label = unsafe { GetVolumeInformationW(p, Some(&mut label_buf), None, None, None, None) }
            .ok()
            .map(|_| {
                let n = label_buf.iter().position(|&c| c == 0).unwrap_or(0);
                String::from_utf16_lossy(&label_buf[..n])
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                match kind {
                    DRIVE_REMOVABLE => "Removable",
                    DRIVE_REMOTE => "Network",
                    _ => "Local Disk",
                }
                .to_string()
            });

        out.push(Drive { root, title: format!("{letter}:"), label, total, free });
    }
    out
}

#[cfg(not(windows))]
pub fn list() -> Vec<Drive> {
    vec![Drive { root: "/".into(), title: "/".into(), label: "Root".into(), total: 0, free: 0 }]
}

/// A folder to scan instead of a whole drive. Capacity is that of its volume.
pub fn folder(path: &str) -> Option<Drive> {
    let full = std::fs::canonicalize(path).ok()?;
    let full = full.to_string_lossy();
    // canonicalize returns `\\?\C:\…`; show and scan the familiar form.
    let root = full.strip_prefix(r"\\?\").unwrap_or(&full).trim_end_matches('\\').to_string();
    if root.len() <= 2 {
        return None; // a bare drive: use its card
    }
    let title = root.rsplit('\\').next().unwrap_or(&root).to_string();
    let (total, free) = space(&root);
    Some(Drive { label: "Folder".into(), root, title, total, free })
}

#[cfg(windows)]
fn space(path: &str) -> (u64, u64) {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    let ok = unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut avail), Some(&mut total), Some(&mut free)) };
    if ok.is_ok() { (total, free) } else { (0, 0) }
}

#[cfg(not(windows))]
fn space(_path: &str) -> (u64, u64) {
    (0, 0)
}
