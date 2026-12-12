# winvski

Small tools for Windows. One exe each, nothing to install. Written in Rust with [GPUI](https://gpui.rs).

**Website and downloads:** <https://szydlovski.github.io/winvski/>

| Tool | What it does |
| --- | --- |
| [rustree](apps/rustree) | Disk space treemap. Reads the NTFS file table directly, so a full drive takes seconds. |
| [portkilla](apps/portkilla) | Type a port, see which process holds it, kill it. |
| [depsterminator](apps/depsterminator) | Finds `node_modules`, `target`, `.venv` and other build folders across a drive and deletes the ones you pick. |
| [winvski](apps/winvski) | The manager, optional: installs the tools, keeps them up to date and opens them. |

Every tool works on its own: download the `.exe` from its release and run it. The manager only verifies and installs
the same files, from a catalog signed with ed25519 (see [`tools/winvski-sign`](tools/winvski-sign)).

Windows 11, x64. The disk tools and portkilla ask for admin at launch; the manager never does.

## Build

```
git clone https://github.com/szydlovski/winvski
cd winvski
cargo build --release            # every tool, into target/release
cargo build --release -p rustree # or one
```

## Layout

```
apps/      one crate per tool, each builds one .exe
crates/    winvski-ui (the shared design system), winvski-sys, winvski-build (manifest, icon, version resource)
site/      the website, deployed to GitHub Pages; site/manifest.json is the manager's signed catalog
tools/     make_icons.py, site_marks.py, release.py, winvski-sign
```

[`PLAN.md`](PLAN.md) has the design notes and what comes next. Releasing: [`tools/release.py`](tools/release.py).

## License

MIT, see [LICENSE](LICENSE).
