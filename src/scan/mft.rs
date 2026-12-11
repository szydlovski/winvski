//! Direct NTFS Master File Table reader (the WizTree approach).
//!
//! Opens the raw volume (`\\.\C:`, needs admin), locates `$MFT` from the boot
//! sector and reads the whole table in parallel chunks. Every FILE record
//! yields a name, a parent reference and a size; the hierarchy is rebuilt from
//! the parent references afterwards. No per-directory syscalls at all.

use super::Progress;
use crate::tree::{Child, Tree};
use rayon::prelude::*;
use std::fs::File;
use std::io;
use std::sync::atomic::Ordering::Relaxed;

const ATTR_FILE_NAME: u32 = 0x30;
const ATTR_DATA: u32 = 0x80;
const ATTR_END: u32 = 0xFFFF_FFFF;
/// Record number of the volume's root directory.
const ROOT_RECORD: usize = 5;
/// File references are 48-bit record numbers plus a 16-bit sequence number.
const REF_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
/// `$FILE_NAME` namespace of 8.3 short names, the least useful one.
const NS_DOS: u8 = 2;
const FLAG_IN_USE: u16 = 0x1;
const FLAG_DIR: u16 = 0x2;
/// Read size per parallel job. Several in flight keep an NVMe queue busy.
const CHUNK_BYTES: usize = 4 << 20;

/// Scan an NTFS volume through its MFT. `root` looks like `C:\`. Fails when the
/// volume is not NTFS or the process is not elevated.
pub fn scan(root: &str, progress: &Progress) -> io::Result<Tree> {
    let volume = open_volume(root)?;

    let mut boot = [0u8; 512];
    read_at(&volume, &mut boot, 0)?;
    let geo = Geometry::from_boot_sector(&boot).ok_or_else(|| io::Error::other("not an NTFS volume"))?;

    // Record 0 is $MFT itself; its unnamed $DATA runs say where the table lives.
    let mut rec0 = vec![0u8; geo.record];
    read_at(&volume, &mut rec0, geo.mft_offset)?;
    if !rec0.starts_with(b"FILE") || !apply_fixups(&mut rec0) {
        return Err(io::Error::other("unreadable $MFT record"));
    }
    let (runs, mft_bytes) = attributes(&rec0)
        .find(|(ty, a)| *ty == ATTR_DATA && a[8] != 0 && a[9] == 0)
        .and_then(|(_, a)| Some((data_runs(a, geo.cluster)?, u64_at(a, 48)?)))
        .ok_or_else(|| io::Error::other("no $MFT data runs"))?;

    let records = (mft_bytes / geo.record as u64) as usize;
    progress.records_total.store(records as u64, Relaxed);
    let mut entries: Vec<Entry> = Vec::with_capacity(records);
    entries.resize_with(records, Entry::default);

    // Each job owns a disjoint slice of `entries`, so jobs run lock-free.
    // Extension records describe *another* record; they are merged afterwards.
    let extensions: Vec<Vec<(usize, Entry)>> = chunk_jobs(&runs, &mut entries, geo.record)
        .into_par_iter()
        .map(|(offset, slots)| read_chunk(&volume, offset, slots, geo.record, progress))
        .collect::<io::Result<_>>()?;
    if progress.cancelled() {
        return Err(io::Error::other("cancelled"));
    }
    for (base, ext) in extensions.into_iter().flatten() {
        if let Some(entry) = entries.get_mut(base) {
            entry.merge(ext);
        }
    }

    Ok(build_tree(entries, root, progress))
}

#[cfg(windows)]
fn open_volume(root: &str) -> io::Result<File> {
    File::open(format!(r"\\.\{}", root.trim_end_matches('\\')))
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    let mut done = 0;
    while done < buf.len() {
        let n = file.seek_read(&mut buf[done..], offset)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        done += n;
        offset += n as u64;
    }
    Ok(())
}

#[cfg(not(windows))]
fn open_volume(_root: &str) -> io::Result<File> {
    Err(io::Error::other("MFT scanning is Windows-only"))
}

#[cfg(not(windows))]
fn read_at(_file: &File, _buf: &mut [u8], _offset: u64) -> io::Result<()> {
    unreachable!()
}

struct Geometry {
    cluster: u64,
    record: usize,
    mft_offset: u64,
}

impl Geometry {
    fn from_boot_sector(boot: &[u8]) -> Option<Self> {
        if boot.get(3..11)? != b"NTFS    " {
            return None;
        }
        let cluster = u16_at(boot, 0x0B)? as u64 * *boot.get(0x0D)? as u64;
        let mft_lcn = u64_at(boot, 0x30)?;
        // Positive: clusters per record. Negative: record size is 2^-n bytes.
        let per_record = *boot.get(0x40)? as i8;
        let record =
            if per_record < 0 { 1usize << -(per_record as i32) } else { per_record as usize * cluster as usize };
        (cluster > 0 && (512..=65536).contains(&record)).then_some(Self {
            cluster,
            record,
            mft_offset: mft_lcn * cluster,
        })
    }
}

/// Split the MFT's extents into read jobs of at most `CHUNK_BYTES`, each paired
/// with the slice of `entries` its records land in.
fn chunk_jobs<'a>(runs: &[(u64, u64)], entries: &'a mut [Entry], record: usize) -> Vec<(u64, &'a mut [Entry])> {
    let per_chunk = (CHUNK_BYTES / record).max(1);
    let mut rest = entries;
    let mut jobs = Vec::new();
    for &(offset, len) in runs {
        let mut in_run = (len / record as u64) as usize;
        let mut pos = offset;
        while in_run > 0 && !rest.is_empty() {
            let n = per_chunk.min(in_run).min(rest.len());
            let (slots, tail) = std::mem::take(&mut rest).split_at_mut(n);
            jobs.push((pos, slots));
            rest = tail;
            in_run -= n;
            pos += (n * record) as u64;
        }
    }
    jobs
}

/// Read one chunk and parse its records into `slots`. Returns the extension
/// records found, keyed by the base record they belong to.
fn read_chunk(
    volume: &File,
    offset: u64,
    slots: &mut [Entry],
    record: usize,
    progress: &Progress,
) -> io::Result<Vec<(usize, Entry)>> {
    if progress.cancelled() {
        return Ok(Vec::new());
    }
    let mut buf = vec![0u8; slots.len() * record];
    read_at(volume, &mut buf, offset)?;

    let (mut files, mut dirs, mut bytes) = (0, 0, 0);
    let mut extensions = Vec::new();
    for (raw, slot) in buf.chunks_exact_mut(record).zip(slots.iter_mut()) {
        let Some((base, entry)) = parse_record(raw) else { continue };
        match base {
            Some(base) => extensions.push((base, entry)),
            None => {
                if entry.is_dir {
                    dirs += 1;
                } else {
                    files += 1;
                    bytes += entry.size;
                }
                *slot = entry;
            }
        }
    }
    progress.files.fetch_add(files, Relaxed);
    progress.dirs.fetch_add(dirs, Relaxed);
    progress.bytes.fetch_add(bytes, Relaxed);
    progress.records_done.fetch_add(slots.len() as u64, Relaxed);
    Ok(extensions)
}

#[derive(Default)]
struct Entry {
    name: Option<Box<str>>,
    namespace: u8,
    parent: u32,
    size: u64,
    has_size: bool,
    is_dir: bool,
    in_use: bool,
}

impl Entry {
    /// Win32/POSIX names beat DOS short names. Otherwise the first name wins,
    /// which also counts a hard-linked file only once.
    fn wants_name(&self, namespace: u8) -> bool {
        self.name.is_none() || (self.namespace == NS_DOS && namespace != NS_DOS)
    }

    /// Fold the attributes of an extension record into its base record.
    fn merge(&mut self, ext: Entry) {
        if ext.name.is_some() && self.wants_name(ext.namespace) {
            self.name = ext.name;
            self.namespace = ext.namespace;
            self.parent = ext.parent;
        }
        if ext.has_size {
            self.size = ext.size;
            self.has_size = true;
        }
    }
}

/// Validate and parse one raw FILE record. Returns the base record number for
/// extension records (`None` for base records) together with what was found.
fn parse_record(raw: &mut [u8]) -> Option<(Option<usize>, Entry)> {
    if !raw.starts_with(b"FILE") {
        return None;
    }
    let flags = u16_at(raw, 22)?;
    if flags & FLAG_IN_USE == 0 || !apply_fixups(raw) {
        return None;
    }
    let base = (u64_at(raw, 32)? & REF_MASK) as usize;

    let mut entry = Entry { in_use: true, is_dir: flags & FLAG_DIR != 0, ..Entry::default() };
    for (ty, attr) in attributes(raw) {
        let resident = attr[8] == 0;
        let unnamed = attr[9] == 0;
        match ty {
            ATTR_FILE_NAME if resident => {
                let Some(value) = resident_value(attr) else { continue };
                let (Some(parent), Some(&len), Some(&namespace)) = (u64_at(value, 0), value.get(64), value.get(65))
                else {
                    continue;
                };
                if !entry.wants_name(namespace) {
                    continue;
                }
                let Some(utf16) = value.get(66..66 + len as usize * 2) else { continue };
                let units: Vec<u16> = utf16.as_chunks::<2>().0.iter().map(|&c| u16::from_le_bytes(c)).collect();
                entry.name = Some(String::from_utf16_lossy(&units).into());
                entry.namespace = namespace;
                entry.parent = (parent & REF_MASK) as u32;
            }
            // Only the unnamed stream counts (alternate data streams are skipped).
            ATTR_DATA if unnamed => {
                let size = if resident {
                    u32_at(attr, 16).map(u64::from)
                } else if u64_at(attr, 16) == Some(0) {
                    // Only the first extent (lowest VCN 0) carries the stream size.
                    u64_at(attr, 48)
                } else {
                    None
                };
                if let Some(size) = size {
                    entry.size = size;
                    entry.has_size = true;
                }
            }
            _ => {}
        }
    }
    Some(((base != 0).then_some(base), entry))
}

/// Undo the update-sequence protection: the last two bytes of every sector were
/// swapped for a check value on disk. Returns false for a torn record.
fn apply_fixups(rec: &mut [u8]) -> bool {
    let (Some(usa), Some(count)) = (u16_at(rec, 4), u16_at(rec, 6)) else { return false };
    let (usa, count) = (usa as usize, count as usize);
    if count < 2 {
        return false;
    }
    let stride = rec.len() / (count - 1);
    let Some(check) = u16_at(rec, usa) else { return false };
    for i in 1..count {
        let end = i * stride;
        let Some(original) = rec.get(usa + 2 * i..usa + 2 * i + 2).map(|s| [s[0], s[1]]) else {
            return false;
        };
        if end < 2 || u16_at(rec, end - 2) != Some(check) {
            return false;
        }
        rec[end - 2..end].copy_from_slice(&original);
    }
    true
}

/// The attributes of a fixed-up record as `(type, bytes)`. Every yielded
/// attribute is at least 16 bytes long.
fn attributes(rec: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    let mut off = u16_at(rec, 20).unwrap_or(0) as usize;
    std::iter::from_fn(move || {
        let ty = u32_at(rec, off).filter(|&t| t != ATTR_END)?;
        let len = u32_at(rec, off + 4)? as usize;
        let attr = rec.get(off..off + len).filter(|_| len >= 16)?;
        off += len;
        Some((ty, attr))
    })
}

fn resident_value(attr: &[u8]) -> Option<&[u8]> {
    let len = u32_at(attr, 16)? as usize;
    let off = u16_at(attr, 20)? as usize;
    attr.get(off..off + len)
}

/// Decode a non-resident attribute's run list into `(byte offset, byte length)`.
fn data_runs(attr: &[u8], cluster: u64) -> Option<Vec<(u64, u64)>> {
    let mut p = u16_at(attr, 32)? as usize;
    let mut lcn: i64 = 0;
    let mut runs = Vec::new();
    loop {
        let header = *attr.get(p)?;
        if header == 0 {
            return Some(runs);
        }
        let (len_size, off_size) = ((header & 0x0F) as usize, (header >> 4) as usize);
        let len = le_uint(attr.get(p + 1..p + 1 + len_size)?);
        let delta = le_int(attr.get(p + 1 + len_size..p + 1 + len_size + off_size)?);
        p += 1 + len_size + off_size;
        if off_size == 0 {
            continue; // sparse run; never seen in $MFT
        }
        lcn += delta;
        runs.push((lcn as u64 * cluster, len * cluster));
    }
}

/// Little-endian unsigned integer of up to 8 bytes.
fn le_uint(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |acc, &b| (acc << 8) | b as u64)
}

/// Little-endian two's-complement integer of up to 8 bytes.
fn le_int(bytes: &[u8]) -> i64 {
    let shift = 64 - 8 * bytes.len() as u32;
    if shift == 64 { 0 } else { ((le_uint(bytes) << shift) as i64) >> shift }
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(o..o + 8)?.try_into().ok()?))
}

/// Rebuild the hierarchy from parent references. Anything not reachable from
/// the root (orphans, parent cycles) is dropped.
fn build_tree(mut entries: Vec<Entry>, root_name: &str, progress: &Progress) -> Tree {
    let n = entries.len();
    let has_parent = |i: usize, e: &Entry| i != ROOT_RECORD && e.in_use && e.name.is_some() && (e.parent as usize) < n;

    // Child lists in CSR form: children of `p` are kids[start[p]..start[p + 1]].
    let mut start = vec![0u32; n + 1];
    for (i, e) in entries.iter().enumerate() {
        if has_parent(i, e) {
            start[e.parent as usize + 1] += 1;
        }
    }
    for i in 0..n {
        start[i + 1] += start[i];
    }
    let mut fill = start.clone();
    let mut kids = vec![0u32; start[n] as usize];
    for (i, e) in entries.iter().enumerate() {
        if has_parent(i, e) {
            let slot = &mut fill[e.parent as usize];
            kids[*slot as usize] = i as u32;
            *slot += 1;
        }
    }
    let children = |p: usize| kids[start[p] as usize..start[p + 1] as usize].iter().map(|&c| c as usize);

    // Directories reachable from the root, parents before children.
    let mut reachable = vec![false; n];
    let mut order = vec![ROOT_RECORD];
    reachable[ROOT_RECORD] = true;
    let mut i = 0;
    while i < order.len() {
        for c in children(order[i]) {
            if entries[c].is_dir && !reachable[c] {
                reachable[c] = true;
                order.push(c);
            }
        }
        i += 1;
    }

    // Subtree totals, children before parents.
    let mut size = vec![0u64; n];
    let mut items = vec![0u64; n];
    for &d in order.iter().rev() {
        for c in children(d) {
            let e = &entries[c];
            if !e.is_dir {
                size[d] += e.size;
                items[d] += 1;
            } else if reachable[c] {
                size[d] += size[c];
                items[d] += items[c];
            }
        }
    }
    progress.dirs.store(order.len() as u64, Relaxed);

    let root =
        Child { name: root_name.into(), size: size[ROOT_RECORD], items: items[ROOT_RECORD], dir: Some(ROOT_RECORD) };
    Tree::build(root, |d, out| {
        for c in children(d) {
            let e = &mut entries[c];
            if e.is_dir && !reachable[c] {
                continue;
            }
            let name = e.name.take().unwrap_or_default();
            out.push(if e.is_dir {
                Child { name, size: size[c], items: items[c], dir: Some(c) }
            } else {
                Child { name, size: e.size, items: 1, dir: None }
            });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::ROOT;

    /// A 1024-byte FILE record in on-disk form (fixups applied the way NTFS writes them).
    fn record(flags: u16, base: u64, attrs: &[Vec<u8>]) -> Vec<u8> {
        let mut r = vec![0u8; 1024];
        r[0..4].copy_from_slice(b"FILE");
        r[4..6].copy_from_slice(&48u16.to_le_bytes()); // update sequence array offset
        r[6..8].copy_from_slice(&3u16.to_le_bytes()); // check value + 2 sectors
        r[20..22].copy_from_slice(&56u16.to_le_bytes()); // first attribute
        r[22..24].copy_from_slice(&flags.to_le_bytes());
        r[32..40].copy_from_slice(&base.to_le_bytes());
        let mut off = 56;
        for a in attrs {
            r[off..off + a.len()].copy_from_slice(a);
            off += a.len();
        }
        r[off..off + 4].copy_from_slice(&ATTR_END.to_le_bytes());
        let check = 0x0007u16;
        r[48..50].copy_from_slice(&check.to_le_bytes());
        for i in 1..3 {
            let end = i * 512;
            let tail = [r[end - 2], r[end - 1]];
            r[48 + i * 2..50 + i * 2].copy_from_slice(&tail);
            r[end - 2..end].copy_from_slice(&check.to_le_bytes());
        }
        r
    }

    fn resident(ty: u32, value: &[u8]) -> Vec<u8> {
        let len = (24 + value.len() + 7) & !7;
        let mut a = vec![0u8; len];
        a[0..4].copy_from_slice(&ty.to_le_bytes());
        a[4..8].copy_from_slice(&(len as u32).to_le_bytes());
        a[16..20].copy_from_slice(&(value.len() as u32).to_le_bytes());
        a[20..22].copy_from_slice(&24u16.to_le_bytes());
        a[24..24 + value.len()].copy_from_slice(value);
        a
    }

    fn file_name(parent: u64, name: &str, namespace: u8) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let mut v = vec![0u8; 66 + units.len() * 2];
        v[0..8].copy_from_slice(&(parent | (3u64 << 48)).to_le_bytes()); // sequence bits set
        v[64] = units.len() as u8;
        v[65] = namespace;
        for (i, u) in units.iter().enumerate() {
            v[66 + i * 2..68 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        resident(ATTR_FILE_NAME, &v)
    }

    fn non_resident_data(size: u64, lowest_vcn: u64) -> Vec<u8> {
        let mut a = vec![0u8; 72];
        a[0..4].copy_from_slice(&ATTR_DATA.to_le_bytes());
        a[4..8].copy_from_slice(&72u32.to_le_bytes());
        a[8] = 1;
        a[16..24].copy_from_slice(&lowest_vcn.to_le_bytes());
        a[32..34].copy_from_slice(&64u16.to_le_bytes());
        a[48..56].copy_from_slice(&size.to_le_bytes());
        a
    }

    #[test]
    fn fixups_restore_sector_tails_and_reject_torn_records() {
        let mut r = record(1, 0, &[resident(ATTR_DATA, &[0xAB; 600])]);
        assert!(apply_fixups(&mut r));
        assert_eq!(r[510..512], [0xAB, 0xAB]);
        let mut torn = record(1, 0, &[]);
        torn[1022] ^= 0xFF;
        assert!(!apply_fixups(&mut torn));
    }

    #[test]
    fn parses_names_and_sizes_preferring_long_names() {
        let mut r = record(
            FLAG_IN_USE,
            0,
            &[
                file_name(5, "PROGRA~1.TXT", NS_DOS),
                file_name(5, "Program notes.txt", 1),
                resident(ATTR_DATA, &[1; 300]),
            ],
        );
        let (base, e) = parse_record(&mut r).unwrap();
        assert_eq!(base, None);
        assert!(e.in_use && !e.is_dir);
        assert_eq!(e.name.as_deref(), Some("Program notes.txt"));
        assert_eq!((e.parent, e.size), (5, 300));
    }

    #[test]
    fn extension_records_merge_into_their_base() {
        let mut r = record(FLAG_IN_USE, 0, &[file_name(5, "big.bin", 3), non_resident_data(10_000_000_000, 0)]);
        let (_, mut e) = parse_record(&mut r).unwrap();
        assert_eq!(e.size, 10_000_000_000);

        // A later extent (lowest VCN != 0) carries no size.
        let mut ext = record(FLAG_IN_USE, 77, &[non_resident_data(5, 1000)]);
        let (base, x) = parse_record(&mut ext).unwrap();
        assert_eq!(base, Some(77));
        e.merge(x);
        assert_eq!(e.size, 10_000_000_000);
    }

    #[test]
    fn skips_unused_records() {
        let mut r = record(0, 0, &[file_name(5, "deleted.txt", 1)]);
        assert!(parse_record(&mut r).is_none());
    }

    #[test]
    fn decodes_data_runs_with_negative_offsets() {
        let mut a = vec![0u8; 64];
        a[32..34].copy_from_slice(&40u16.to_le_bytes());
        // 0x90 clusters at LCN 0x1000 (length byte has its top bit set),
        // then 0x20 clusters at LCN 0x1000 - 0x100.
        a[40..48].copy_from_slice(&[0x21, 0x90, 0x00, 0x10, 0x21, 0x20, 0x00, 0xFF]);
        let runs = data_runs(&a, 4096).unwrap();
        assert_eq!(runs, vec![(0x1000 * 4096, 0x90 * 4096), (0xF00 * 4096, 0x20 * 4096)]);
    }

    #[test]
    fn chunk_jobs_cover_every_record_once() {
        let mut entries: Vec<Entry> = (0..10_000).map(|_| Entry::default()).collect();
        let runs = [(0, 3_000 * 1024), (1 << 30, 8_000 * 1024)]; // second run longer than the table
        let jobs = chunk_jobs(&runs, &mut entries, 1024);
        assert_eq!(jobs.iter().map(|j| j.1.len()).sum::<usize>(), 10_000);
        assert_eq!(jobs.last().unwrap().0, (1 << 30) + 4_096 * 1024);
    }

    #[test]
    fn builds_tree_and_drops_orphans() {
        let entry = |name: &str, parent: u32, size: u64, is_dir: bool| Entry {
            name: Some(name.into()),
            namespace: 1,
            parent,
            size,
            has_size: true,
            is_dir,
            in_use: true,
        };
        let mut v: Vec<Entry> = (0..10).map(|_| Entry::default()).collect();
        v[5] = entry(".", 5, 0, true);
        v[6] = entry("Users", 5, 0, true);
        v[7] = entry("a.txt", 6, 100, false);
        v[8] = entry("b.iso", 5, 500, false);
        v[9] = entry("orphan", 999, 50, false);
        let t = build_tree(v, "C:\\", &Progress::default());
        assert_eq!((t.root().size, t.root().items), (600, 2));
        let kids: Vec<_> = t.children(ROOT).iter().map(|n| (&*n.name, n.size)).collect();
        assert_eq!(kids, vec![("b.iso", 500), ("Users", 100)]);
        assert_eq!(t.full_path(t.children(ROOT)[1].first_child), "C:\\Users\\a.txt");
    }
}
