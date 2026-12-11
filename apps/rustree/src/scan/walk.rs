//! Fallback scanner: a parallel directory walk (rayon, one task per directory).
//! On Windows `DirEntry::metadata` comes straight from the FindNextFile data,
//! so files cost no extra syscall.

use super::Progress;
use crate::tree::{Child, Tree};
use rayon::prelude::*;
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

struct Dir {
    name: Box<str>,
    size: u64,
    items: u64,
    files: Vec<(Box<str>, u64)>,
    dirs: Vec<Dir>,
}

pub fn scan(root: &str, progress: &Progress) -> Tree {
    let mut root = scan_dir(Path::new(root), root.into(), progress);
    let top = Child { name: std::mem::take(&mut root.name), size: root.size, items: root.items, dir: Some(root) };
    Tree::build(top, |dir, out| {
        out.extend(dir.dirs.into_iter().map(|mut d| Child {
            name: std::mem::take(&mut d.name),
            size: d.size,
            items: d.items,
            dir: Some(d),
        }));
        out.extend(dir.files.into_iter().map(|(name, size)| Child { name, size, items: 1, dir: None }));
    })
}

fn scan_dir(path: &Path, name: Box<str>, progress: &Progress) -> Dir {
    let mut files = Vec::new();
    let mut subdirs = Vec::new();

    let entries = if progress.cancelled() { None } else { fs::read_dir(path).ok() };
    for entry in entries.into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let name: Box<str> = entry.file_name().to_string_lossy().into();
        if !meta.is_dir() {
            files.push((name, meta.len()));
        } else if !is_link(&meta) {
            // Junctions and symlinked dirs are skipped: no loops, no double counting.
            subdirs.push(name);
        }
    }

    let bytes: u64 = files.iter().map(|f| f.1).sum();
    progress.files.fetch_add(files.len() as u64, Relaxed);
    progress.dirs.fetch_add(1, Relaxed);
    progress.bytes.fetch_add(bytes, Relaxed);

    let dirs: Vec<Dir> = subdirs.into_par_iter().map(|n| scan_dir(&path.join(&*n), n, progress)).collect();

    Dir {
        name,
        size: bytes + dirs.iter().map(|d| d.size).sum::<u64>(),
        items: files.len() as u64 + dirs.iter().map(|d| d.items).sum::<u64>(),
        files,
        dirs,
    }
}

#[cfg(windows)]
fn is_link(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
fn is_link(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}
