//! What counts as a dependency or build-output folder. Edit the table, not the
//! scanner: every rule is "a folder named X, when Y holds".
//!
//! Names and patterns are matched case-insensitively. A pattern is an exact
//! name, `*suffix` or `prefix*`.

pub struct Rule {
    /// Folder names (or patterns) this rule matches.
    pub dirs: &'static [&'static str],
    /// Shown in the Kind column.
    pub kind: &'static str,
    pub when: When,
}

pub enum When {
    /// The name alone is enough.
    Always,
    /// The folder's parent (the project) holds a file or folder matching one of these.
    Beside(&'static [&'static str]),
    /// The folder itself holds a file or folder matching one of these.
    Contains(&'static [&'static str]),
}

use When::*;

const GRADLE: &[&str] = &["build.gradle", "build.gradle.kts", "settings.gradle", "settings.gradle.kts"];
const DOTNET: &[&str] = &["*.csproj", "*.fsproj", "*.vbproj"];

#[rustfmt::skip]
pub const RULES: &[Rule] = &[
    // JavaScript / TypeScript
    Rule { dirs: &["node_modules"],                       kind: "Node",          when: Beside(&["package.json"]) },
    Rule { dirs: &["bower_components"],                   kind: "Bower",         when: Beside(&["bower.json"]) },
    Rule { dirs: &[".next"],                              kind: "Next.js",       when: Beside(&["package.json"]) },
    Rule { dirs: &[".nuxt", ".output"],                   kind: "Nuxt",          when: Beside(&["nuxt.config.*"]) },
    Rule { dirs: &[".svelte-kit"],                        kind: "SvelteKit",     when: Beside(&["package.json"]) },
    Rule { dirs: &[".angular"],                           kind: "Angular",       when: Beside(&["angular.json"]) },
    Rule { dirs: &[".turbo"],                             kind: "Turborepo",     when: Beside(&["package.json"]) },
    Rule { dirs: &[".parcel-cache"],                      kind: "Parcel",        when: Beside(&["package.json"]) },
    Rule { dirs: &[".expo"],                              kind: "Expo",          when: Beside(&["package.json"]) },
    // Rust, JVM
    Rule { dirs: &["target"],                             kind: "Rust",          when: Beside(&["Cargo.toml"]) },
    Rule { dirs: &["target"],                             kind: "Maven",         when: Beside(&["pom.xml"]) },
    Rule { dirs: &[".gradle", "build"],                   kind: "Gradle",        when: Beside(GRADLE) },
    // .NET
    Rule { dirs: &["bin", "obj"],                         kind: ".NET",          when: Beside(DOTNET) },
    // Python
    Rule { dirs: &["__pycache__"],                        kind: "Python cache",  when: Always },
    Rule { dirs: &[".pytest_cache", ".mypy_cache", ".ruff_cache"], kind: "Python cache", when: Always },
    Rule { dirs: &[".tox", ".nox"],                       kind: "Python tox",    when: Beside(&["tox.ini", "noxfile.py"]) },
    Rule { dirs: &[".venv", "venv", "env", ".env"],       kind: "Python venv",   when: Contains(&["pyvenv.cfg"]) },
    // Others
    Rule { dirs: &[".dart_tool", "build"],                kind: "Dart",          when: Beside(&["pubspec.yaml"]) },
    Rule { dirs: &["vendor"],                             kind: "PHP",           when: Beside(&["composer.json"]) },
    Rule { dirs: &[".terraform"],                         kind: "Terraform",     when: Beside(&["*.tf"]) },
    Rule { dirs: &[".zig-cache", "zig-cache", "zig-out"], kind: "Zig",           when: Beside(&["build.zig"]) },
    Rule { dirs: &["_build", "deps"],                     kind: "Elixir",        when: Beside(&["mix.exs"]) },
    Rule { dirs: &[".stack-work"],                        kind: "Haskell",       when: Always },
    Rule { dirs: &["elm-stuff"],                          kind: "Elm",           when: Beside(&["elm.json"]) },
    Rule { dirs: &["cmake-build-*", "build", "out"],      kind: "CMake",         when: Contains(&["CMakeCache.txt"]) },
];

/// Folders never searched, because what lives there belongs to installed
/// software (deleting a VS Code extension's `node_modules` breaks it), or holds
/// no projects at all.
#[rustfmt::skip]
const PROTECTED_AT_ROOT: &[&str] = &[
    "Windows", "Program Files", "Program Files (x86)", "ProgramData", "$Recycle.Bin",
    "System Volume Information", "Recovery", "PerfLogs", "$WinREAgent",
];
#[rustfmt::skip]
const PROTECTED_ANYWHERE: &[&str] = &[
    "AppData", ".git", ".vscode", ".vscode-insiders", ".cursor", ".windsurf", ".rustup", ".cargo",
    ".nuget", ".m2", ".npm", ".pnpm-store", ".bun", ".deno", "scoop",
];

/// The kind of dependency folder `name` is, if any. `beside(p)` asks whether
/// the parent holds an entry matching `p`; `contains(p)` asks the folder itself.
/// Both are only called for folders whose name matches a rule.
pub fn classify(name: &str, beside: impl Fn(&str) -> bool, contains: impl Fn(&str) -> bool) -> Option<&'static str> {
    RULES.iter().filter(|r| r.dirs.iter().any(|p| matches(p, name))).find_map(|r| {
        let ok = match r.when {
            Always => true,
            Beside(pats) => pats.iter().any(|p| beside(p)),
            Contains(pats) => pats.iter().any(|p| contains(p)),
        };
        ok.then_some(r.kind)
    })
}

/// Whether the scanner should stay out of folder `name`.
pub fn is_protected(name: &str, at_root: bool) -> bool {
    let eq = |p: &&str| p.eq_ignore_ascii_case(name);
    PROTECTED_ANYWHERE.iter().any(eq) || (at_root && PROTECTED_AT_ROOT.iter().any(eq))
}

/// Whether a file name could ever answer a `Beside`/`Contains` question. The
/// MFT scanner keeps only these file names, which saves a lot of memory.
pub fn is_marker(name: &str) -> bool {
    RULES.iter().any(|r| match r.when {
        Always => false,
        Beside(pats) | Contains(pats) => pats.iter().any(|p| matches(p, name)),
    })
}

/// Whether a folder name appears in any rule (cheap pre-check).
pub fn is_candidate(name: &str) -> bool {
    RULES.iter().any(|r| r.dirs.iter().any(|p| matches(p, name)))
}

/// Case-insensitive match of `name` against an exact name, `*suffix` or `prefix*`.
pub fn matches(pattern: &str, name: &str) -> bool {
    if let Some(suffix) = pattern.strip_prefix('*') {
        name.len() > suffix.len()
            && name.is_char_boundary(name.len() - suffix.len())
            && name[name.len() - suffix.len()..].eq_ignore_ascii_case(suffix)
    } else if let Some(prefix) = pattern.strip_suffix('*') {
        name.len() > prefix.len()
            && name.is_char_boundary(prefix.len())
            && name[..prefix.len()].eq_ignore_ascii_case(prefix)
    } else {
        pattern.eq_ignore_ascii_case(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(name: &str, siblings: &[&str], inside: &[&str]) -> Option<&'static str> {
        classify(name, |p| siblings.iter().any(|s| matches(p, s)), |p| inside.iter().any(|s| matches(p, s)))
    }

    #[test]
    fn patterns() {
        assert!(matches("*.csproj", "App.CSPROJ"));
        assert!(!matches("*.csproj", ".csproj"));
        assert!(matches("cmake-build-*", "cmake-build-debug"));
        assert!(matches("nuxt.config.*", "nuxt.config.ts"));
        assert!(matches("node_modules", "Node_Modules"));
        assert!(!matches("target", "targets"));
    }

    #[test]
    fn classifies_by_context() {
        assert_eq!(kind("node_modules", &["package.json"], &[]), Some("Node"));
        assert_eq!(kind("node_modules", &["node.exe"], &[]), None);
        assert_eq!(kind("target", &["Cargo.toml"], &[]), Some("Rust"));
        assert_eq!(kind("target", &["pom.xml"], &[]), Some("Maven"));
        assert_eq!(kind("target", &["README.md"], &[]), None);
        assert_eq!(kind("obj", &["Web.csproj"], &[]), Some(".NET"));
        assert_eq!(kind("bin", &[], &[]), None);
        assert_eq!(kind(".venv", &[], &["pyvenv.cfg"]), Some("Python venv"));
        assert_eq!(kind("venv", &[], &["notes.txt"]), None);
        assert_eq!(kind("__pycache__", &[], &[]), Some("Python cache"));
        assert_eq!(kind("build", &["build.gradle.kts"], &[]), Some("Gradle"));
        assert_eq!(kind("build", &[], &["CMakeCache.txt"]), Some("CMake"));
        assert_eq!(kind("build", &["package.json"], &[]), None);
    }

    #[test]
    fn markers_and_protection() {
        assert!(is_marker("package.json") && is_marker("x.tf") && is_marker("pyvenv.cfg"));
        assert!(!is_marker("index.js"));
        assert!(is_protected("appdata", false));
        assert!(is_protected("Windows", true) && !is_protected("windows", false));
    }
}
