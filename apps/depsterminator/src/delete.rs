//! Permanent, parallel deletion of a folder tree.
//!
//! - Never follows junctions or symlinks: a link inside the tree is removed as
//!   a link (opened with `FILE_FLAG_OPEN_REPARSE_POINT`), its target untouched.
//! - Long paths: every path is in `\\?\` form, so the 260-character limit
//!   doesn't apply.
//! - Read-only files: deleted with POSIX semantics and
//!   `FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE`, so read-only files and
//!   files another process has open with delete sharing go away at once. File
//!   systems without that (FAT) fall back to clearing the read-only bit and a
//!   classic delete.
//! - Stops a folder at its first error (a file in use, say) and reports it;
//!   nothing is retried. [`verify`] re-checks each folder just before.

use crate::inuse;
use crate::rules;
use crate::settings::Settings;
use rayon::prelude::*;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};

/// Live counters shared between the deleting threads and the UI.
#[derive(Default)]
pub struct Progress {
    /// Index (in the batch) of the folder being deleted.
    pub current: AtomicUsize,
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }
}

/// Final checks on a dependency folder right before it is deleted. The scan may
/// be minutes old: the folder must still lie inside the scanned folder, not be
/// excluded, have no junction or symlink on the way to it, still match a
/// detection rule on disk, and have no running program loaded from it.
pub fn verify(path: &str, scan_root: &str, settings: &Settings, running: &inuse::Snapshot) -> Result<(), String> {
    let root = scan_root.trim_end_matches('\\');
    let inside = path.len() > root.len() + 1
        && path.is_char_boundary(root.len())
        && path[..root.len()].eq_ignore_ascii_case(root)
        && path[root.len()..].starts_with('\\');
    if !inside {
        return Err(format!("not inside the scanned folder {scan_root}; left alone"));
    }
    if settings.is_excluded(path) {
        return Err("excluded in settings; left alone".into());
    }

    // No link anywhere between the scan root and the folder itself.
    let mut walk = root.to_string();
    for part in path[root.len()..].split('\\').filter(|p| !p.is_empty()) {
        walk.push('\\');
        walk.push_str(part);
        let meta = fs::symlink_metadata(verbatim(&walk)).map_err(|e| format!("{walk}: {}", friendly(&e)))?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(format!("{walk} is not a plain folder any more; left alone"));
        }
    }

    // The detection rule still holds, judged by what is on disk now.
    let (parent, name) = path.rsplit_once('\\').ok_or("bad path")?;
    let parent = if parent.len() == 2 { format!("{parent}\\") } else { parent.to_string() };
    let names = |dir: &Path| -> Vec<String> {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect()
    };
    let beside = names(&verbatim(&parent));
    let inside = names(&verbatim(path));
    let has = |list: &[String], pattern: &str| list.iter().any(|n| rules::matches(pattern, n));
    if rules::classify(name, |p| has(&beside, p), |p| has(&inside, p)).is_none() {
        return Err("no longer looks like a dependency folder (project file gone?); left alone".into());
    }

    if let Some(who) = running.user_of(path) {
        return Err(format!("in use by {who}; left alone"));
    }
    Ok(())
}

/// Delete the folder `path` and everything in it. Stops at the first entry
/// that can't be deleted and reports it; nothing is retried.
pub fn delete_tree(path: &str, progress: &Progress) -> Result<(), String> {
    let root = verbatim(path);
    let meta = match fs::symlink_metadata(&root) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()), // already gone
        Err(e) => return Err(e.to_string()),
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err("not a plain folder any more; left alone".into());
    }

    let failure = Failure::default();
    remove_dir_tree(&root, &root, progress, &failure);
    if let Some(first) = failure.first.into_inner().unwrap() {
        return Err(format!("stopped at the first error: {first}"));
    }
    if progress.cancelled() {
        return Err("cancelled".into());
    }
    Ok(())
}

/// The first error in a tree; once set, the rest of the tree is left alone.
#[derive(Default)]
struct Failure {
    stopped: AtomicBool,
    first: Mutex<Option<String>>,
}

impl Failure {
    fn add(&self, path: &Path, e: io::Error) {
        if !self.stopped.swap(true, Relaxed) {
            let shown = path.display().to_string();
            let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown);
            *self.first.lock().unwrap() = Some(format!("{shown}: {}", friendly(&e)));
        }
    }

    fn stopped(&self) -> bool {
        self.stopped.load(Relaxed)
    }
}

fn friendly(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(32) => "in use by another program".into(),
        Some(5) => "access denied".into(),
        Some(145) => "folder not empty".into(),
        _ => e.to_string(),
    }
}

fn remove_dir_tree(dir: &Path, root: &Path, progress: &Progress, failure: &Failure) {
    if progress.cancelled() || failure.stopped() {
        return;
    }
    // Paths are only ever built by joining names read from inside `root`;
    // refuse anything else outright.
    if !dir.starts_with(root) {
        return failure.add(dir, io::Error::other("outside the folder being deleted"));
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return failure.add(dir, e),
    };

    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => return failure.add(dir, e),
        };
        let path = entry.path();
        // DirEntry metadata does not follow links.
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(e) => return failure.add(&path, e),
        };
        if meta.file_type().is_symlink() {
            // Junction or symlink: delete the link itself, never what it points to.
            files.push((path, 0));
        } else if meta.is_dir() {
            subdirs.push(path);
        } else {
            files.push((path, meta.len()));
        }
    }

    files.par_iter().for_each(|(path, len)| {
        if progress.cancelled() || failure.stopped() {
            return;
        }
        match delete_entry(path) {
            Ok(()) => {
                progress.files.fetch_add(1, Relaxed);
                progress.bytes.fetch_add(*len, Relaxed);
            }
            Err(e) => failure.add(path, e),
        }
    });
    subdirs.par_iter().for_each(|sub| remove_dir_tree(sub, root, progress, failure));

    if !progress.cancelled()
        && !failure.stopped()
        && let Err(e) = delete_entry(dir)
    {
        failure.add(dir, e);
    }
}

/// `C:\a\b` → `\\?\C:\a\b`, `\\server\share` → `\\?\UNC\server\share`.
pub fn verbatim(path: &str) -> PathBuf {
    if path.starts_with(r"\\?\") {
        PathBuf::from(path)
    } else if let Some(unc) = path.strip_prefix(r"\\") {
        PathBuf::from(format!(r"\\?\UNC\{unc}"))
    } else {
        PathBuf::from(format!(r"\\?\{path}"))
    }
}

/// Delete one file, empty folder, or link (the link itself).
#[cfg(windows)]
fn delete_entry(path: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Storage::FileSystem::*;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let handle: HANDLE = unsafe {
        CreateFileW(
            PCWSTR(wide.as_ptr()),
            (DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            None,
            OPEN_EXISTING,
            // Backup semantics opens folders; OPEN_REPARSE_POINT opens a link, not its target.
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
    }
    .map_err(win_err)?;

    let result = (|| {
        let posix = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_INFO_EX_FLAGS(
                FILE_DISPOSITION_FLAG_DELETE.0
                    | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS.0
                    | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE.0,
            ),
        };
        let ok = unsafe {
            SetFileInformationByHandle(
                handle,
                FileDispositionInfoEx,
                &posix as *const _ as *const _,
                size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
            )
        };
        let Err(e) = ok else { return Ok(()) };
        // ERROR_INVALID_PARAMETER / ERROR_NOT_SUPPORTED: no POSIX deletes here (FAT, old Windows).
        if !matches!(e.code().0 as u32 & 0xFFFF, 87 | 50) {
            return Err(win_err(e));
        }

        // Clear read-only (times left as they are), then a classic delete.
        let mut basic = FILE_BASIC_INFO::default();
        unsafe {
            GetFileInformationByHandleEx(
                handle,
                FileBasicInfo,
                &mut basic as *mut _ as *mut _,
                size_of::<FILE_BASIC_INFO>() as u32,
            )
        }
        .map_err(win_err)?;
        if basic.FileAttributes & FILE_ATTRIBUTE_READONLY.0 != 0 {
            let attrs = basic.FileAttributes & !FILE_ATTRIBUTE_READONLY.0;
            let basic = FILE_BASIC_INFO {
                FileAttributes: if attrs == 0 { FILE_ATTRIBUTE_NORMAL.0 } else { attrs },
                ..FILE_BASIC_INFO::default()
            };
            unsafe {
                SetFileInformationByHandle(
                    handle,
                    FileBasicInfo,
                    &basic as *const _ as *const _,
                    size_of::<FILE_BASIC_INFO>() as u32,
                )
            }
            .map_err(win_err)?;
        }
        let classic = FILE_DISPOSITION_INFO { DeleteFile: true };
        unsafe {
            SetFileInformationByHandle(
                handle,
                FileDispositionInfo,
                &classic as *const _ as *const _,
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        }
        .map_err(win_err)
    })();

    unsafe {
        let _ = CloseHandle(handle);
    }
    result
}

#[cfg(windows)]
fn win_err(e: windows::core::Error) -> io::Error {
    // HRESULT_FROM_WIN32 → the Win32 code, so `friendly` and `ErrorKind` work.
    let code = e.code().0 as u32;
    if code & 0xFFFF_0000 == 0x8007_0000 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(e)
    }
}

#[cfg(not(windows))]
fn delete_entry(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() { fs::remove_dir(path) } else { fs::remove_file(path) }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("depsterminator-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn deletes_readonly_and_long_paths() {
        let root = scratch("long");
        let target = root.join("node_modules");
        // Nest well past 260 characters.
        let mut deep = verbatim(target.to_str().unwrap());
        for i in 0..30 {
            deep.push(format!("level-{i:02}-padding"));
        }
        fs::create_dir_all(&deep).unwrap();
        let file = deep.join("locked.txt");
        fs::write(&file, b"x").unwrap();
        let mut perms = fs::metadata(&file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&file, perms).unwrap();
        assert!(deep.as_os_str().len() > 300);

        let progress = Progress::default();
        delete_tree(target.to_str().unwrap(), &progress).unwrap();
        assert!(!target.exists());
        assert_eq!(progress.files.load(Relaxed), 1);
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn never_follows_junctions() {
        let root = scratch("junction");
        let outside = root.join("precious");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep.txt"), b"keep").unwrap();
        let target = root.join("node_modules");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("a.js"), b"1").unwrap();
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(target.join("link"))
            .arg(&outside)
            .output()
            .unwrap();
        assert!(status.status.success(), "mklink failed");
        assert!(target.join("link").join("keep.txt").exists());

        delete_tree(target.to_str().unwrap(), &Progress::default()).unwrap();
        assert!(!target.exists());
        assert!(outside.join("keep.txt").exists(), "junction target must survive");
        fs::remove_dir_all(&root).unwrap();
    }

    fn no_settings() -> Settings {
        Settings { recent_days: 14, excludes: Vec::new(), file: None }
    }

    #[test]
    fn verify_rechecks_rule_root_and_excludes() {
        let root = scratch("verify");
        let project = root.join("app");
        fs::create_dir_all(project.join("node_modules")).unwrap();
        fs::write(project.join("package.json"), b"{}").unwrap();
        let (root_s, hit) = (root.to_str().unwrap(), project.join("node_modules"));
        let hit = hit.to_str().unwrap();
        let nobody = inuse::snapshot();

        assert_eq!(verify(hit, root_s, &no_settings(), &nobody), Ok(()));
        assert!(verify(hit, r"C:\somewhere\else", &no_settings(), &nobody).is_err());
        let excluded = Settings { excludes: vec![project.to_str().unwrap().into()], ..no_settings() };
        assert!(verify(hit, root_s, &excluded, &nobody).unwrap_err().contains("excluded"));
        fs::remove_file(project.join("package.json")).unwrap();
        assert!(verify(hit, root_s, &no_settings(), &nobody).unwrap_err().contains("no longer"));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stops_at_the_first_error() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = scratch("locked");
        let target = root.join("node_modules");
        fs::create_dir_all(target.join("pkg")).unwrap();
        fs::write(target.join("pkg").join("held.js"), b"x").unwrap();
        // Held open with no sharing at all, as an editor or a running tool might.
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(target.join("pkg").join("held.js")).unwrap();

        let err = delete_tree(target.to_str().unwrap(), &Progress::default()).unwrap_err();
        assert!(err.starts_with("stopped at the first error"), "{err}");
        assert!(target.join("pkg").join("held.js").exists());
        drop(held);
        fs::remove_dir_all(&root).unwrap();
    }
}
