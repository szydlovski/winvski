//! Disk scanning. Tries the raw NTFS MFT first (fast, needs admin) and falls
//! back to a parallel directory walk.

mod mft;
mod walk;

use crate::tree::Tree;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Mft,
    Walk,
}

/// Live counters shared between the scanner threads and the UI.
#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    pub bytes: AtomicU64,
    /// MFT records processed / total. Zero total means the walk is running.
    pub records_done: AtomicU64,
    pub records_total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }

    /// Fraction done, given the drive's used bytes as the walk's yardstick.
    pub fn fraction(&self, used: u64) -> f32 {
        let total = self.records_total.load(Relaxed);
        if total > 0 {
            self.records_done.load(Relaxed) as f32 / total as f32
        } else if used > 0 {
            // Logical sizes can overshoot the used space; never claim 100% early.
            (self.bytes.load(Relaxed) as f64 / used as f64).min(0.99) as f32
        } else {
            0.0
        }
    }

    pub fn method(&self) -> Method {
        if self.records_total.load(Relaxed) > 0 { Method::Mft } else { Method::Walk }
    }

    fn reset(&self) {
        for counter in [&self.files, &self.dirs, &self.bytes, &self.records_done, &self.records_total] {
            counter.store(0, Relaxed);
        }
    }
}

/// Scan the volume rooted at `root` (e.g. `C:\`).
pub fn scan(root: &str, progress: &Progress) -> (Tree, Method) {
    match mft::scan(root, progress) {
        Ok(tree) => (tree, Method::Mft),
        Err(_) => {
            progress.reset();
            (walk::scan(root, progress), Method::Walk)
        }
    }
}

/// Scan a single folder (not a whole volume) with the folder walk.
pub fn scan_folder(root: &str, progress: &Progress) -> (Tree, Method) {
    (walk::scan(root, progress), Method::Walk)
}
