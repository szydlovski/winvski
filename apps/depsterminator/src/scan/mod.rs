//! Finding dependency folders. Both scanners (the raw NTFS MFT reader, and a
//! parallel folder walk as the fallback) produce the same flat list of
//! records; [`find_hits`] then applies the rules in [`crate::rules`].

mod mft;
mod walk;

use crate::rules;
use crate::settings::{self, Settings};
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
    /// MFT records processed / total. Zero total means the walk is running.
    pub records_done: AtomicU64,
    pub records_total: AtomicU64,
    pub cancel: AtomicBool,
}

impl Progress {
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }

    /// Fraction done for the MFT reader; `None` while walking (no total known).
    pub fn fraction(&self) -> Option<f32> {
        let total = self.records_total.load(Relaxed);
        (total > 0).then(|| self.records_done.load(Relaxed) as f32 / total as f32)
    }

    pub fn method(&self) -> Method {
        if self.records_total.load(Relaxed) > 0 { Method::Mft } else { Method::Walk }
    }

    fn reset(&self) {
        for counter in [&self.files, &self.dirs, &self.records_done, &self.records_total] {
            counter.store(0, Relaxed);
        }
    }
}

/// One file or folder, as either scanner reports it. `parent` indexes the
/// same list.
#[derive(Default)]
pub struct Rec {
    /// Kept for folders and for files that rules ask about (`package.json`, …).
    pub name: Option<Box<str>>,
    pub parent: u32,
    /// Logical size of a file; 0 for folders.
    pub size: u64,
    /// Last write time as a Windows FILETIME (100 ns ticks since 1601).
    pub mtime: u64,
    pub is_dir: bool,
    /// Junction, symlink or other reparse point: never followed.
    pub is_link: bool,
    /// The record has a valid parent (MFT: in use and named).
    pub linked: bool,
    // MFT bookkeeping.
    namespace: u8,
    has_size: bool,
}

/// A dependency folder found on disk.
pub struct Hit {
    /// Stable across sorting and filtering.
    pub id: u32,
    /// The folder holding the dependency folder, e.g. `C:\dev\app`.
    pub project: String,
    /// The dependency folder's own name, e.g. `node_modules`.
    pub folder: String,
    pub kind: &'static str,
    pub size: u64,
    pub files: u64,
    /// Newest file in the project outside its dependency folders (Unix seconds).
    pub touched: i64,
    pub selected: bool,
    pub error: Option<String>,
    /// Why this folder should not be deleted right now, if anything.
    pub protection: Option<Protection>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Protection {
    /// A running process has its program or a loaded DLL in here. Never deletable.
    InUse(String),
    /// The project was touched within the recent-days setting. Left out of bulk selection.
    Recent,
}

impl Hit {
    pub fn path(&self) -> String {
        join(&self.project, &self.folder)
    }
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('\\') { format!("{dir}{name}") } else { format!("{dir}\\{name}") }
}

/// Scan `root`: a drive (`C:\`, MFT first, walk as the fallback) or any
/// folder (walk only).
pub fn scan(root: &str, settings: &Settings, progress: &Progress) -> (Vec<Hit>, Method) {
    let is_drive = root.len() == 3 && root.ends_with(":\\");
    if is_drive && let Ok(recs) = mft::scan(root, progress) {
        return (find_hits(&recs, mft::ROOT_RECORD, root, settings), Method::Mft);
    }
    progress.reset();
    let recs = walk::scan(root, settings, progress);
    if progress.cancelled() {
        return (Vec::new(), Method::Walk);
    }
    (find_hits(&recs, 0, root, settings), Method::Walk)
}

/// Apply the rules to a scanned volume or folder whose top record is `root`.
pub fn find_hits(recs: &[Rec], root: usize, root_path: &str, settings: &Settings) -> Vec<Hit> {
    let n = recs.len();
    let has_parent = |i: usize, r: &Rec| i != root && r.linked && (r.parent as usize) < n;

    // Child lists in CSR form: children of `p` are kids[start[p]..start[p + 1]].
    let mut start = vec![0u32; n + 1];
    for (i, r) in recs.iter().enumerate() {
        if has_parent(i, r) {
            start[r.parent as usize + 1] += 1;
        }
    }
    for i in 0..n {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut kids = vec![0u32; start[n] as usize];
    for (i, r) in recs.iter().enumerate() {
        if has_parent(i, r) {
            let slot = &mut fill[r.parent as usize];
            kids[*slot as usize] = i as u32;
            *slot += 1;
        }
    }
    drop(fill);
    let children = |p: usize| kids[start[p] as usize..start[p + 1] as usize].iter().map(|&c| c as usize);
    let name = |i: usize| recs[i].name.as_deref().unwrap_or("");
    let any_child = |p: usize, pattern: &str| children(p).any(|c| rules::matches(pattern, name(c)));

    // Excluded folders, found by following each pattern down from the root.
    let mut excluded = vec![false; n];
    let root_comps = settings::components(root_path);
    for pattern in &settings.excludes {
        let pat = settings::components(pattern);
        let shared = pat.len().min(root_comps.len());
        if !pat[..shared].iter().zip(&root_comps).all(|(p, c)| settings::component_matches(p, c)) {
            continue; // elsewhere
        }
        if pat.len() <= root_comps.len() {
            return Vec::new(); // the whole scan root is excluded
        }
        let mut frontier = vec![root];
        for p in &pat[root_comps.len()..] {
            frontier = frontier
                .into_iter()
                .flat_map(|d| {
                    children(d)
                        .filter(|&c| recs[c].is_dir && settings::component_matches(p, name(c)))
                        .collect::<Vec<_>>()
                })
                .collect();
        }
        for f in frontier {
            excluded[f] = true;
        }
    }

    // Search the folders breadth-first, never entering links, protected or
    // excluded folders, or the hits themselves.
    let mut order = vec![root];
    let mut walked = vec![false; n];
    walked[root] = true;
    let mut found: Vec<(usize, &'static str)> = Vec::new();
    let mut i = 0;
    while i < order.len() {
        let d = order[i];
        i += 1;
        for c in children(d) {
            let r = &recs[c];
            if !r.is_dir || r.is_link || walked[c] || excluded[c] {
                continue;
            }
            let dir_name = name(c);
            if rules::is_candidate(dir_name)
                && let Some(kind) = rules::classify(dir_name, |p| any_child(d, p), |p| any_child(c, p))
            {
                found.push((c, kind));
            } else if !rules::is_protected(dir_name, d == root) {
                walked[c] = true;
                order.push(c);
            }
        }
    }

    // Newest file per searched folder, children before parents. Hits are not
    // searched, so their contents never count.
    let mut newest = vec![0u64; n];
    for &d in order.iter().rev() {
        let mut t = 0;
        for c in children(d) {
            let r = &recs[c];
            if !r.is_dir {
                t = t.max(r.mtime);
            } else if walked[c] {
                t = t.max(newest[c]);
            }
        }
        newest[d] = t;
    }

    let path = |mut i: usize| {
        let mut parts = Vec::new();
        while i != root {
            parts.push(name(i));
            i = recs[i].parent as usize;
        }
        parts.reverse();
        parts.iter().fold(root_path.to_string(), |acc, p| join(&acc, p))
    };

    found
        .into_iter()
        .enumerate()
        .map(|(id, (h, kind))| {
            // Size of the hit's subtree, links not followed.
            let (mut size, mut files) = (0, 0);
            let mut stack = vec![h];
            while let Some(d) = stack.pop() {
                for c in children(d) {
                    let r = &recs[c];
                    if !r.is_dir {
                        size += r.size;
                        files += 1;
                    } else if !r.is_link {
                        stack.push(c);
                    }
                }
            }
            let project = recs[h].parent as usize;
            let touched = if newest[project] > 0 { newest[project] } else { recs[project].mtime };
            Hit {
                id: id as u32,
                project: path(project),
                folder: name(h).to_string(),
                kind,
                size,
                files,
                touched: filetime_to_unix(touched),
                selected: false,
                error: None,
                protection: None,
            }
        })
        // Belt and braces: the same check the deleter makes.
        .filter(|h| !settings.is_excluded(&h.path()))
        .collect()
}

pub fn filetime_to_unix(ft: u64) -> i64 {
    const EPOCH_DIFF: i64 = 11_644_473_600;
    if ft == 0 { 0 } else { (ft / 10_000_000) as i64 - EPOCH_DIFF }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Settings {
        Settings { recent_days: 14, excludes: Vec::new(), file: None }
    }

    fn rec(name: &str, parent: u32, is_dir: bool, size: u64, mtime: u64) -> Rec {
        Rec { name: Some(name.into()), parent, is_dir, size, mtime, linked: true, ..Rec::default() }
    }

    #[test]
    fn finds_hits_with_sizes_and_project_age() {
        let day = 864_000_000_000u64;
        let v = vec![
            rec("C:\\", 0, true, 0, 0),                 // 0
            rec("dev", 0, true, 0, 0),                  // 1
            rec("app", 1, true, 0, 0),                  // 2
            rec("package.json", 2, false, 10, 5 * day), // 3
            rec("node_modules", 2, true, 0, 0),         // 4
            rec("big.js", 4, false, 1000, 99 * day),    // 5 (newer, but inside the hit)
            rec("node_modules", 4, true, 0, 0),         // 6 (nested: part of 4)
            rec("x.js", 6, false, 500, 0),              // 7
            rec("lib", 2, true, 0, 0),                  // 8
            rec("__pycache__", 8, true, 0, 0),          // 9
            rec("a.pyc", 9, false, 7, 0),               // 10
            rec("target", 1, true, 0, 0),               // 11 (no Cargo.toml beside it)
            rec("AppData", 0, true, 0, 0),              // 12
            rec("node_modules", 12, true, 0, 0),        // 13 (protected)
            rec("package.json", 12, false, 1, 0),       // 14
        ];
        let hits = find_hits(&v, 0, "C:\\", &none());
        let got: Vec<_> = hits.iter().map(|h| (h.path(), h.kind, h.size, h.files)).collect();
        assert_eq!(
            got,
            vec![
                ("C:\\dev\\app\\node_modules".to_string(), "Node", 1500, 2),
                ("C:\\dev\\app\\lib\\__pycache__".to_string(), "Python cache", 7, 1),
            ]
        );
        assert_eq!(hits[0].touched, filetime_to_unix(5 * day));
    }

    #[test]
    fn excludes_prune_subtrees() {
        let v = vec![
            rec("C:\\", 0, true, 0, 0),
            rec("dev", 0, true, 0, 0),
            rec("package.json", 1, false, 1, 0),
            rec("node_modules", 1, true, 0, 0),
            rec("keep", 0, true, 0, 0),
            rec("__pycache__", 4, true, 0, 0),
        ];
        let settings = Settings { excludes: vec!["c:\\KEEP".into()], ..none() };
        let hits = find_hits(&v, 0, "C:\\", &settings);
        assert_eq!(hits.iter().map(|h| h.path()).collect::<Vec<_>>(), vec!["C:\\dev\\node_modules"]);
        let everything = Settings { excludes: vec!["C:".into()], ..none() };
        assert!(find_hits(&v, 0, "C:\\", &everything).is_empty());
    }

    #[test]
    fn links_are_not_followed() {
        let mut v = vec![
            rec("D:\\", 0, true, 0, 0),
            rec("package.json", 0, false, 1, 0),
            rec("node_modules", 0, true, 0, 0),
            rec("linked", 2, true, 0, 0),
            rec("huge.bin", 3, false, 1 << 40, 0),
        ];
        v[3].is_link = true;
        let hits = find_hits(&v, 0, "D:\\", &none());
        assert_eq!((hits.len(), hits[0].size), (1, 0));
    }
}
