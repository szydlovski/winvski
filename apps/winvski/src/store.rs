//! Tracked installs (`%APPDATA%\winvski\installs.json`) and everything that changes files:
//! install, update, uninstall, adopt and download-only. All of it is blocking; the UI runs it on
//! a background thread.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::manifest::{self, AppEntry};
use crate::net::{self, Progress};
use crate::sys;

pub const SELF_ID: &str = "winvski";

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Install {
    pub id: String,
    pub path: PathBuf,
    pub version: String,
    /// `true`: installed by the manager into its own folder, with a shortcut.
    /// `false`: adopted, i.e. a copy the user put somewhere themselves; tracked in place.
    pub managed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<PathBuf>,
}

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct Installs {
    pub installs: Vec<Install>,
    /// `generated` of the newest signed manifest accepted so far. An older one is refused, so a
    /// replayed old (validly signed) catalog can't roll tools back to versions with known bugs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newest_manifest: Option<String>,
}

/// Serializes every read-modify-write of installs.json across background tasks.
static LOCK: Mutex<()> = Mutex::new(());

fn installs_path() -> PathBuf {
    sys::data_dir().join("installs.json")
}

impl Installs {
    pub fn load() -> Installs {
        std::fs::read(installs_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&self) -> Result<(), String> {
        let path = installs_path();
        let json = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&path, &json)
    }

    pub fn get(&self, id: &str) -> Option<&Install> {
        self.installs.iter().find(|i| i.id == id)
    }

    /// Load, change and save installs.json as one step.
    pub fn modify<T>(f: impl FnOnce(&mut Installs) -> T) -> Result<T, String> {
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = Installs::load();
        let out = f(&mut all);
        all.save()?;
        Ok(out)
    }
}

fn record(install: Install) -> Result<(), String> {
    Installs::modify(|all| {
        all.installs.retain(|i| i.id != install.id);
        all.installs.push(install);
        all.installs.sort_by(|a, b| a.id.cmp(&b.id));
    })
}

/// Accepts a freshly verified manifest unless it is older than one seen before.
pub fn accept_manifest(generated: &str) -> Result<(), String> {
    Installs::modify(|all| match &all.newest_manifest {
        // RFC 3339 UTC timestamps compare correctly as strings.
        Some(newest) if generated < newest.as_str() => Err(format!(
            "This catalog (from {generated}) is older than one already seen ({newest}). Refusing a possible rollback."
        )),
        _ => {
            all.newest_manifest = Some(generated.to_string());
            Ok(())
        }
    })?
}

// ---------------------------------------------------------------------------
// Files
// ---------------------------------------------------------------------------

pub fn sha256_hex(bytes: &[u8]) -> String {
    manifest::to_hex(&Sha256::digest(bytes))
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    }
    let tmp = with_suffix(path, ".tmp");
    std::fs::write(&tmp, bytes).map_err(|e| format!("Could not write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Could not write {}: {e}", path.display())
    })
}

/// Puts `bytes` at `target`, even while `target` is running: Windows won't let you overwrite or
/// delete a running exe, but it does let you rename it. So the new file is written next to it,
/// the old one is renamed to `<name>.old`, and the new one takes its place. The `.old` file is
/// deleted right away when possible and otherwise on the manager's next start ([`sweep_old`]).
pub fn place_exe(target: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    }
    let fresh = with_suffix(target, ".new");
    std::fs::write(&fresh, bytes).map_err(|e| format!("Could not write {}: {e}", fresh.display()))?;
    if !target.exists() {
        return std::fs::rename(&fresh, target).map_err(|e| {
            let _ = std::fs::remove_file(&fresh);
            format!("Could not create {}: {e}", target.display())
        });
    }

    let mut old = with_suffix(target, ".old");
    if old.exists() && std::fs::remove_file(&old).is_err() {
        // A previous .old is itself still running. Pick another name.
        old = (1..100).map(|n| with_suffix(target, &format!(".old{n}"))).find(|p| !p.exists()).unwrap_or(old);
    }
    if let Err(e) = std::fs::rename(target, &old) {
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("Could not move {} aside: {e}", target.display()));
    }
    if let Err(e) = std::fs::rename(&fresh, target) {
        let _ = std::fs::rename(&old, target);
        let _ = std::fs::remove_file(&fresh);
        return Err(format!("Could not replace {}: {e}", target.display()));
    }
    let _ = std::fs::remove_file(&old);
    Ok(())
}

fn is_leftover(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(i) = lower.rfind(".exe.") else { return false };
    let tail = &lower[i + 5..];
    tail.starts_with("old") && tail[3..].bytes().all(|b| b.is_ascii_digit()) || tail == "new"
}

/// Deletes `.old`/`.new` leftovers of earlier updates next to every exe the manager knows about,
/// including itself. Files that are still running stay until next time.
pub fn sweep_old() {
    let mut dirs = vec![sys::install_dir()];
    if let Ok(me) = std::env::current_exe()
        && let Some(d) = me.parent()
    {
        dirs.push(d.to_path_buf());
    }
    for i in Installs::load().installs {
        if let Some(d) = i.path.parent() {
            dirs.push(d.to_path_buf());
        }
    }
    dirs.sort();
    dirs.dedup();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            if e.file_name().to_str().is_some_and(is_leftover) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------

/// Downloads a tool's latest release and checks it against the signed manifest. Nothing is
/// written anywhere before this passes.
pub fn download_verified(app: &AppEntry, source: &str, progress: Option<&Arc<Progress>>) -> Result<Vec<u8>, String> {
    let url = net::resolve(source, &app.latest.url);
    let bytes = net::fetch(&url, progress)?;
    if let Some(size) = app.latest.size
        && size != bytes.len() as u64
    {
        return Err(format!(
            "Download of {} has the wrong size ({} bytes, expected {size}). Nothing was installed.",
            app.name,
            bytes.len()
        ));
    }
    let actual = sha256_hex(&bytes);
    if !actual.eq_ignore_ascii_case(app.latest.sha256.trim()) {
        return Err(format!(
            "Download of {} failed the sha256 check (got {}…, expected {}…). Nothing was installed.",
            app.name,
            &actual[..12],
            &app.latest.sha256.get(..12).unwrap_or(&app.latest.sha256)
        ));
    }
    Ok(bytes)
}

pub fn install(app: &AppEntry, source: &str, progress: Option<&Arc<Progress>>) -> Result<Install, String> {
    let bytes = download_verified(app, source, progress)?;
    let target = sys::install_dir().join(app.exe_name());
    place_exe(&target, &bytes)?;
    let shortcut = sys::create_shortcut(&app.name, &target, &app.tagline).ok();
    let install =
        Install { id: app.id.clone(), path: target, version: app.latest.version.clone(), managed: true, shortcut };
    record(install.clone())?;
    Ok(install)
}

/// Replaces a tracked copy (managed or adopted) in place with the latest release.
pub fn update(app: &AppEntry, source: &str, progress: Option<&Arc<Progress>>) -> Result<Install, String> {
    let current = Installs::load().get(&app.id).cloned().ok_or_else(|| format!("{} is not installed.", app.name))?;
    let bytes = download_verified(app, source, progress)?;
    place_exe(&current.path, &bytes)?;
    let mut install = current;
    install.version = app.latest.version.clone();
    if install.managed {
        install.shortcut = sys::create_shortcut(&app.name, &install.path, &app.tagline).ok().or(install.shortcut);
    }
    record(install.clone())?;
    Ok(install)
}

/// Managed installs are deleted with their shortcut. Adopted copies belong to the user: they are
/// only forgotten, never deleted.
pub fn uninstall(id: &str) -> Result<Option<Install>, String> {
    let Some(install) = Installs::load().get(id).cloned() else { return Ok(None) };
    if install.managed && install.path.exists() && std::fs::remove_file(&install.path).is_err() {
        // Still running: move it out of the way; sweep_old deletes it later.
        let old = with_suffix(&install.path, ".old");
        let _ = std::fs::remove_file(&old);
        std::fs::rename(&install.path, &old)
            .map_err(|e| format!("Could not remove {}: {e}", install.path.display()))?;
        let _ = std::fs::remove_file(&old);
    }
    if install.managed
        && let Some(lnk) = &install.shortcut
    {
        let _ = std::fs::remove_file(lnk);
    }
    Installs::modify(|all| all.installs.retain(|i| i.id != id))?;
    Ok(Some(install))
}

/// How [`adopt`] learned the version of a copy it didn't install.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionSource {
    /// The exe's VERSIONINFO resource.
    Resource,
    /// No version resource, but the file is byte-identical to the latest release.
    MatchesLatest,
    /// Neither: tracked as "unknown", which offers an update to the latest.
    Unknown,
}

pub fn adopt(app: &AppEntry, path: &Path) -> Result<(Install, VersionSource), String> {
    let path = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let path = PathBuf::from(path.display().to_string().trim_start_matches(r"\\?\"));
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return Err("Pick an .exe file.".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    if bytes.get(..2) != Some(b"MZ") {
        return Err(format!("{} is not a Windows executable.", path.display()));
    }
    let (version, source) = match sys::exe_version(&path) {
        Some(v) => (v, VersionSource::Resource),
        None if sha256_hex(&bytes).eq_ignore_ascii_case(app.latest.sha256.trim()) => {
            (app.latest.version.clone(), VersionSource::MatchesLatest)
        }
        None => ("unknown".to_string(), VersionSource::Unknown),
    };
    let install = Install { id: app.id.clone(), path, version, managed: false, shortcut: None };
    record(install.clone())?;
    Ok((install, source))
}

/// "Save as…": fetch and verify, write where the user asked, track nothing.
pub fn save_as(app: &AppEntry, source: &str, dest: &Path, progress: Option<&Arc<Progress>>) -> Result<(), String> {
    let bytes = download_verified(app, source, progress)?;
    write_atomic(dest, &bytes)
}

/// Updates the running manager in place, the same way as any tool.
pub fn self_update(app: &AppEntry, source: &str, progress: Option<&Arc<Progress>>) -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let bytes = download_verified(app, source, progress)?;
    place_exe(&me, &bytes)?;
    // If this copy is also tracked (installed through itself), keep the record in step.
    let _ = Installs::modify(|all| {
        for i in all.installs.iter_mut().filter(|i| i.id == SELF_ID) {
            i.version = app.latest.version.clone();
        }
    });
    Ok(me)
}

// ---------------------------------------------------------------------------
// What the catalog shows
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum State {
    NotInstalled,
    Installed {
        install: Install,
        version: String,
        update: bool,
        missing: bool,
    },
    /// The manager itself.
    Running {
        version: String,
        update: bool,
    },
}

pub fn state_of(app: &AppEntry, installs: &Installs) -> State {
    if app.id == SELF_ID {
        let version = env!("CARGO_PKG_VERSION").to_string();
        let update = manifest::is_newer(&app.latest.version, &version)
            && !std::env::current_exe()
                .and_then(std::fs::read)
                .is_ok_and(|b| sha256_hex(&b).eq_ignore_ascii_case(app.latest.sha256.trim()));
        return State::Running { version, update };
    }
    match installs.get(&app.id) {
        None => State::NotInstalled,
        Some(install) => {
            let missing = !install.path.exists();
            // A version resource beats the record: the user may have replaced the file.
            let version = (!missing)
                .then(|| sys::exe_version(&install.path))
                .flatten()
                .unwrap_or_else(|| install.version.clone());
            let mut update = !missing && (version == "unknown" || manifest::is_newer(&app.latest.version, &version));
            // Hashing only when an update looks due keeps refresh cheap: a copy that already is
            // the latest release byte for byte is current, whatever its version resource says.
            if update
                && std::fs::read(&install.path)
                    .is_ok_and(|b| sha256_hex(&b).eq_ignore_ascii_case(app.latest.sha256.trim()))
            {
                update = false;
            }
            State::Installed { install: install.clone(), version, update, missing }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leftovers() {
        assert!(is_leftover("rustree.exe.old"));
        assert!(is_leftover("rustree.exe.old3"));
        assert!(is_leftover("rustree.exe.new"));
        assert!(!is_leftover("rustree.exe"));
        assert!(!is_leftover("notes.exe.older.txt"));
    }

    #[test]
    fn replaces_an_exe() {
        let dir = std::env::temp_dir().join(format!("winvski-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("tool.exe");
        std::fs::write(&target, b"v1").unwrap();
        place_exe(&target, b"v2").unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"v2");
        assert!(!dir.join("tool.exe.old").exists());
        assert!(!dir.join("tool.exe.new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
