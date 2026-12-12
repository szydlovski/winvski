//! Fallback scanner: a parallel directory walk (rayon, one task per directory),
//! flattened into the same records the MFT reader produces. On Windows
//! `DirEntry::metadata` comes straight from the FindNextFile data, so files
//! cost no extra syscall. Protected folders are not entered at all.

use super::{Progress, Rec};
use crate::rules;
use crate::settings::Settings;
use rayon::prelude::*;
use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

struct Dir {
    name: Box<str>,
    mtime: u64,
    is_link: bool,
    /// (name if the rules care about it, size, mtime)
    files: Vec<(Option<Box<str>>, u64, u64)>,
    dirs: Vec<Dir>,
}

pub fn scan(root: &str, settings: &Settings, progress: &Progress) -> Vec<Rec> {
    let mtime = fs::metadata(root).map(|m| last_write(&m)).unwrap_or(0);
    let top = scan_dir(Path::new(root), root.into(), mtime, true, settings, progress);

    // Flatten breadth-first; the root is record 0.
    let mut recs = vec![Rec { name: Some(top.name.clone()), is_dir: true, mtime, ..Rec::default() }];
    let mut queue = VecDeque::from([(0u32, top)]);
    while let Some((parent, dir)) = queue.pop_front() {
        for (name, size, mtime) in dir.files {
            recs.push(Rec { name, parent, size, mtime, linked: true, ..Rec::default() });
        }
        for sub in dir.dirs {
            let ix = recs.len() as u32;
            recs.push(Rec {
                name: Some(sub.name.clone()),
                parent,
                mtime: sub.mtime,
                is_dir: true,
                is_link: sub.is_link,
                linked: true,
                ..Rec::default()
            });
            queue.push_back((ix, sub));
        }
    }
    recs
}

fn scan_dir(path: &Path, name: Box<str>, mtime: u64, at_root: bool, settings: &Settings, progress: &Progress) -> Dir {
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    let mut links = Vec::new();

    let entries = if progress.cancelled() { None } else { fs::read_dir(path).ok() };
    for entry in entries.into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        let time = last_write(&meta);
        let (link, dir) = kind(&meta);
        if link && dir {
            // Junction or directory symlink: recorded, never entered.
            links.push(Dir { name: name.into(), mtime: time, is_link: true, files: Vec::new(), dirs: Vec::new() });
        } else if !dir {
            let keep = rules::is_marker(&name).then(|| name.into());
            files.push((keep, if link { 0 } else { meta.len() }, time));
        } else if !rules::is_protected(&name, at_root) && !settings.is_excluded(&path.join(&name).to_string_lossy()) {
            subdirs.push((name.into_boxed_str(), time));
        }
    }

    progress.files.fetch_add(files.len() as u64, Relaxed);
    progress.dirs.fetch_add(1, Relaxed);

    let mut dirs: Vec<Dir> =
        subdirs.into_par_iter().map(|(n, t)| scan_dir(&path.join(&*n), n, t, false, settings, progress)).collect();
    dirs.extend(links);
    Dir { name, mtime, is_link: false, files, dirs }
}

#[cfg(windows)]
fn last_write(meta: &fs::Metadata) -> u64 {
    use std::os::windows::fs::MetadataExt;
    meta.last_write_time()
}

#[cfg(not(windows))]
fn last_write(meta: &fs::Metadata) -> u64 {
    let unix = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    unix.map_or(0, |d| (d.as_secs() + 11_644_473_600) * 10_000_000)
}

/// (is a junction or symlink, is a folder), without following links. Other
/// reparse points (OneDrive placeholders, dedup) are ordinary files and folders.
#[cfg(windows)]
fn kind(meta: &fs::Metadata) -> (bool, bool) {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    (meta.file_type().is_symlink(), meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0)
}

#[cfg(not(windows))]
fn kind(meta: &fs::Metadata) -> (bool, bool) {
    (meta.file_type().is_symlink(), meta.is_dir())
}
