//! `winvski <command>`: the same operations without the window, for scripts and for testing.

use std::path::Path;

use crate::manifest::{self, AppEntry, Manifest};
use crate::store::{self, Installs, State, VersionSource};
use crate::sys;

pub const COMMANDS: &[&str] = &["list", "install", "update", "uninstall", "adopt", "save", "launch", "help", "--help"];

const HELP: &str = "\
winvski: installs, updates and launches the winvski tools

USAGE:
    winvski                         open the window
    winvski list                    catalog with install state
    winvski install <id>            download, verify and install a tool
    winvski update <id>|--all       update tracked tools (\"winvski\" updates the manager)
    winvski uninstall <id>          remove a managed install, or stop tracking an adopted one
    winvski adopt <id> <exe>        track a copy you downloaded yourself
    winvski save <id> <path>        download and verify only, track nothing
    winvski launch <id>             start an installed tool

OPTIONS:
    --manifest <url-or-path>        catalog to use (also WINVSKI_MANIFEST)
";

/// Positional arguments, without `--manifest <value>`.
fn positional() -> Vec<String> {
    let mut out = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--manifest" {
            args.next();
        } else if !a.starts_with("--manifest=") {
            out.push(a);
        }
    }
    out
}

pub fn wanted() -> bool {
    positional().first().is_some_and(|a| COMMANDS.contains(&a.as_str()))
}

pub fn run() -> i32 {
    sys::attach_parent_console();
    let args = positional();
    match exec(&args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn load() -> Result<(Manifest, String), String> {
    let source = manifest::source_from_env();
    let m = manifest::load(&source)?;
    store::accept_manifest(&m.generated)?;
    Ok((m, source))
}

fn find<'a>(m: &'a Manifest, id: Option<&String>) -> Result<&'a AppEntry, String> {
    let id = id.ok_or("which tool? give its id")?;
    m.apps.iter().find(|a| &a.id == id).ok_or_else(|| format!("no tool {id:?} in the catalog"))
}

fn exec(args: &[String]) -> Result<(), String> {
    let cmd = args.first().map(String::as_str).unwrap_or("help");
    if matches!(cmd, "help" | "--help") {
        print!("{HELP}");
        return Ok(());
    }
    store::sweep_old();
    let (m, source) = load()?;
    match cmd {
        "list" => {
            let installs = Installs::load();
            println!("catalog {} ({}), signature ok", source, m.generated);
            for app in &m.apps {
                let state = match store::state_of(app, &installs) {
                    State::NotInstalled => "not installed".to_string(),
                    State::Running { version, update } => {
                        format!("this manager {version}{}", if update { ", update available" } else { "" })
                    }
                    State::Installed { install, version, update, missing } => format!(
                        "{} {version} at {}{}{}",
                        if install.managed { "installed" } else { "tracked" },
                        install.path.display(),
                        if missing { ", MISSING" } else { "" },
                        if update { ", update available" } else { "" },
                    ),
                };
                println!("{:<16} {:<10} {}", app.id, app.latest.version, state);
            }
        }
        "install" => {
            let app = find(&m, args.get(1))?;
            let i = store::install(app, &source, None)?;
            println!("installed {} {} to {}", app.id, i.version, i.path.display());
            if let Some(l) = i.shortcut {
                println!("shortcut {}", l.display());
            }
        }
        "update" => {
            let installs = Installs::load();
            let ids: Vec<String> = if args.get(1).map(String::as_str) == Some("--all") {
                m.apps
                    .iter()
                    .filter(|a| match store::state_of(a, &installs) {
                        State::Installed { update, .. } | State::Running { update, .. } => update,
                        State::NotInstalled => false,
                    })
                    .map(|a| a.id.clone())
                    .collect()
            } else {
                vec![find(&m, args.get(1))?.id.clone()]
            };
            if ids.is_empty() {
                println!("everything is up to date");
            }
            for id in ids {
                let app = find(&m, Some(&id))?;
                if id == store::SELF_ID {
                    let path = store::self_update(app, &source, None)?;
                    println!("updated winvski to {} at {}", app.latest.version, path.display());
                } else {
                    let i = store::update(app, &source, None)?;
                    println!("updated {} to {} at {}", id, i.version, i.path.display());
                }
            }
        }
        "uninstall" => {
            let app = find(&m, args.get(1))?;
            match store::uninstall(&app.id)? {
                Some(i) if i.managed => println!("uninstalled {} (deleted {})", app.id, i.path.display()),
                Some(i) => println!("stopped tracking {} (left {} in place)", app.id, i.path.display()),
                None => println!("{} was not installed", app.id),
            }
        }
        "adopt" => {
            let app = find(&m, args.get(1))?;
            let path = args.get(2).ok_or("which exe? usage: winvski adopt <id> <exe>")?;
            let (i, how) = store::adopt(app, Path::new(path))?;
            let how = match how {
                VersionSource::Resource => "from its version resource",
                VersionSource::MatchesLatest => "no version resource, but it matches the latest release byte for byte",
                VersionSource::Unknown => "no version resource and not the latest release; an update is offered",
            };
            println!("tracking {} {} at {} ({how})", app.id, i.version, i.path.display());
        }
        "save" => {
            let app = find(&m, args.get(1))?;
            let dest = args.get(2).ok_or("where to? usage: winvski save <id> <path>")?;
            store::save_as(app, &source, Path::new(dest), None)?;
            println!("saved {} {} to {dest} (sha256 verified)", app.id, app.latest.version);
        }
        "launch" => {
            let app = find(&m, args.get(1))?;
            let installs = Installs::load();
            let i = installs.get(&app.id).ok_or_else(|| format!("{} is not installed", app.id))?;
            sys::launch(&i.path)?;
            println!("started {}", i.path.display());
        }
        other => return Err(format!("unknown command {other:?}")),
    }
    Ok(())
}
