//! User settings: folders to exclude and how recent a project must be to count
//! as in use. Kept in one small text file,
//! `%APPDATA%\winvski\depsterminator\settings.txt`, written with defaults on
//! first run and re-read before every scan.

use crate::rules;
use std::fs;
use std::path::PathBuf;

const FILE_NAME: &str = "settings.txt";
const DEFAULT_RECENT_DAYS: i64 = 14;

const DEFAULT_FILE: &str = r"# depsterminator settings. Re-read on every scan. Lines starting with # are ignored.

# Projects touched (any file outside their dependency folders) within this many
# days are marked 'recent': left out of Select all and the age quick-selects.
recent_days = 14

# Folders never scanned, listed or deleted, with everything inside them.
# One per line. %VARIABLES% are expanded; a * inside a name matches anything
# (C:\Program Files* covers both Program Files folders).
exclude = %SystemRoot%
exclude = C:\Program Files*
exclude = %ProgramData%
exclude = %APPDATA%
exclude = %LOCALAPPDATA%
";

#[derive(Clone)]
pub struct Settings {
    pub recent_days: i64,
    /// Expanded exclude patterns, e.g. `C:\Users\me\AppData\Roaming`.
    pub excludes: Vec<String>,
    /// Where the settings live (None when %APPDATA% is unknown).
    pub file: Option<PathBuf>,
}

impl Settings {
    /// Read the settings file, creating it with defaults when missing.
    pub fn load() -> Settings {
        let file = settings_path();
        let text = file.as_ref().and_then(|path| match fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(_) => {
                // First run: write the defaults so there is a file to edit.
                let _ = path.parent().map(fs::create_dir_all);
                let _ = fs::write(path, DEFAULT_FILE);
                Some(DEFAULT_FILE.to_string())
            }
        });
        let mut settings = parse(text.as_deref().unwrap_or(DEFAULT_FILE));
        settings.file = file;
        settings
    }

    /// Whether `path` is an excluded folder or lies inside one.
    pub fn is_excluded(&self, path: &str) -> bool {
        let comps = components(path);
        self.excludes.iter().any(|pattern| {
            let pat = components(pattern);
            !pat.is_empty() && pat.len() <= comps.len() && pat.iter().zip(&comps).all(|(p, c)| component_matches(p, c))
        })
    }

    /// Append `folder` to the excludes, in memory and in the file.
    pub fn add_exclude(&mut self, folder: &str) -> Result<(), String> {
        let path = self.file.as_ref().ok_or("no settings file (APPDATA is not set)")?;
        let mut text = fs::read_to_string(path).unwrap_or_else(|_| DEFAULT_FILE.to_string());
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("exclude = {folder}\n"));
        fs::write(path, text).map_err(|e| e.to_string())?;
        self.excludes.push(folder.to_string());
        Ok(())
    }
}

fn settings_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("winvski").join("depsterminator").join(FILE_NAME))
}

fn parse(text: &str) -> Settings {
    let mut settings = Settings { recent_days: DEFAULT_RECENT_DAYS, excludes: Vec::new(), file: None };
    // Notepad may have saved a byte order mark.
    for line in
        text.trim_start_matches('\u{feff}').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "recent_days" => {
                if let Ok(days) = value.parse::<i64>() {
                    settings.recent_days = days.max(0);
                }
            }
            "exclude" => {
                let expanded = expand_env(value);
                // An unknown %VARIABLE% would leave a pattern that matches nothing useful.
                if !expanded.is_empty() && !expanded.contains('%') {
                    settings.excludes.push(expanded.trim_end_matches('\\').to_string());
                }
            }
            _ => {}
        }
    }
    settings
}

/// `%APPDATA%\x` → `C:\Users\me\AppData\Roaming\x`. Unknown variables stay as they are.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        let Some(len) = rest[start + 1..].find('%') else { break };
        let name = &rest[start + 1..start + 1 + len];
        out.push_str(&rest[..start]);
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => out.push_str(&value),
            _ => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

/// One path component against one exclude component. Like the rules' patterns,
/// except that `*` may also match nothing (`Program Files*` covers `Program Files`).
pub fn component_matches(pattern: &str, name: &str) -> bool {
    rules::matches(pattern, name)
        || pattern.strip_suffix('*').or(pattern.strip_prefix('*')).is_some_and(|p| p.eq_ignore_ascii_case(name))
}

/// `C:\a\b\` → `["C:", "a", "b"]`.
pub fn components(path: &str) -> Vec<&str> {
    path.split(['\\', '/']).filter(|c| !c.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_matches_excludes() {
        let s =
            parse("recent_days = 30\nexclude = C:\\Program Files*\nexclude = D:\\work\\keep\\\n# exclude = C:\\x\n");
        assert_eq!(s.recent_days, 30);
        assert!(s.is_excluded(r"C:\Program Files (x86)\nodejs\node_modules"));
        assert!(s.is_excluded(r"c:\program files"));
        assert!(s.is_excluded(r"D:\work\keep\app\node_modules"));
        assert!(!s.is_excluded(r"D:\work\keeper\node_modules"));
        assert!(!s.is_excluded(r"C:\x\node_modules"));
    }

    #[test]
    fn defaults_expand() {
        let s = parse(DEFAULT_FILE);
        assert_eq!(s.recent_days, DEFAULT_RECENT_DAYS);
        if let Ok(appdata) = std::env::var("APPDATA") {
            assert!(s.is_excluded(&format!(r"{appdata}\npm\node_modules")));
        }
    }
}
