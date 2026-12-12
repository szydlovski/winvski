# winvski

The manager for the winvski tools, written in Rust with [GPUI](https://gpui.rs). It lists every tool from the
website's catalog, installs and updates them, and launches the ones you have. Like every winvski tool it is one
`.exe` with no installer. The tools never need it: each one is still a plain download that runs on its own.

It **never runs elevated** (`asInvoker` in every build). It installs into a per-user folder, so it doesn't need
admin rights, and tools that need admin ask for elevation themselves when you start them.

## Using it

The window has two columns. On the left, **Installed** shows a tile per tool you have (the manager included), with
its version, the version an update would bring (in amber), or the progress of whatever it is doing. **More tools**
lists the catalog tools you don't have yet, each with an **Install** button. On the right are the details of the
selected tool: its main action, its version status, whether it asks for admin rights when it starts, and a few quiet
actions at the bottom. The bottom bar says when the catalog was last checked, and shows messages and errors.

| Action | Does |
| --- | --- |
| **Install** | Downloads the latest release, checks its sha256, puts it in `%LOCALAPPDATA%\Programs\winvski\<id>.exe`, adds a Start menu shortcut and records it |
| **Update** / **Update all** | Replaces the installed or tracked copy with the latest release, even while it is running |
| **Open** (also double-click or Enter) | Starts the tool (admin tools show their UAC prompt) |
| **Add an exe…** | **Adopt** a copy you downloaded yourself: it stays where it is and the manager keeps it up to date. Which tool it is comes from the file name (`portkilla.exe`, `portkilla-0.2.0.exe`), or else the tool selected under More tools |
| **Locate…** | Points a tracked copy that has moved at its new place |
| **Save a copy…** | Downloads and verifies the exe to a place you choose, and tracks nothing |
| **Show in Explorer** | Shows the exe in Explorer |
| **Uninstall** / **Stop tracking** | Deletes a managed install and its shortcut, or forgets an adopted copy (which is never deleted). Click twice to confirm; Esc or 4 seconds disarms it |
| F5 (or the ↻ next to Installed) | Fetches the catalog again. It is also checked every time the manager starts. No background service |

The arrow keys move the selection. The manager has a tile of its own. **Update** there replaces the running manager,
then **Restart** switches to the new version.

### From the command line

The same operations work without the window, for scripts:

```powershell
winvski list
```

```powershell
winvski install portkilla
```

`update <id>|--all`, `uninstall <id>`, `adopt <id> <exe>`, `save <id> <path>` and `launch <id>` work the same way.
`winvski help` lists them.

### Pointing it at another catalog

By default the catalog is `https://szydlovski.github.io/winvski/manifest.json`. To use another one, for example a
local copy before anything is published, pass a URL or a file path:

```powershell
winvski --manifest C:\work\site\manifest.json
```

or set `WINVSKI_MANIFEST`. The bottom bar shows the catalog in use when it isn't the default. Download URLs in a manifest
can be relative to the manifest's own location.

`WINVSKI_ROOT=<dir>` moves everything the manager writes (installs, `installs.json` and the Start menu shortcuts) under
one folder. It is meant for testing, so a test run doesn't touch your real Start menu.

## Files

| Path | What |
| --- | --- |
| `%LOCALAPPDATA%\Programs\winvski\<id>.exe` | Managed installs. Per-user, so no admin needed to write |
| `%APPDATA%\Microsoft\Windows\Start Menu\Programs\<name>.lnk` | Shortcuts for managed installs |
| `%APPDATA%\winvski\installs.json` | What is tracked: `{ "installs": [ { "id", "path", "version", "managed", "shortcut" } ], "newest_manifest" }` |

## How it stays safe

The tools it installs run as admin, so a hacked website or CDN must not be able to push a malicious update.

1. **The catalog is signed.** `manifest.json` comes with `manifest.json.sig`: an ed25519 signature over the exact bytes
   of the manifest, in hex on one line. The public key is compiled into the manager
   ([`keys/manifest.pub`](keys/manifest.pub)), and the private key never leaves the release machine or CI secrets.
   A manifest with a missing or bad signature is rejected before anything in it is read.
2. **Every download is pinned.** The signed manifest holds each exe's sha256 and size. A download is checked against
   both before anything is written to disk, so a swapped release asset is refused.
3. **No rollbacks.** The manager remembers the `generated` time of the newest catalog it has accepted and refuses an
   older one. Otherwise an attacker could replay an old, validly signed catalog to push a version with a known bug.
   (Using `--manifest` with a test catalog dated in the future would also raise this mark, so test with
   `WINVSKI_ROOT`, which keeps its own `installs.json`.)
4. **Ids are file names.** A tool id must match `[a-z0-9-]+`, so a manifest can't point an install outside the
   winvski folder.

HTTPS still protects privacy, but integrity doesn't depend on it.

### Signing a manifest

The `winvski-sign` tool in [`tools/winvski-sign`](../../tools/winvski-sign) creates the key and signs manifests:

```powershell
cargo run --release --manifest-path tools/winvski-sign/Cargo.toml -- keygen
```

This writes the private seed to `%USERPROFILE%\.winvski\signing.key` (it refuses to overwrite an existing one) and
prints the public key, which goes into `apps/winvski/keys/manifest.pub`. Then:

```powershell
cargo run --release --manifest-path tools/winvski-sign/Cargo.toml -- sign site/manifest.json
```

writes `site/manifest.json.sig`. In CI, put the hex seed in the `WINVSKI_SIGNING_KEY` secret instead of using a key
file. `winvski-sign hash <exe>` prints the sha256 and size for a manifest entry, and `winvski-sign verify` checks a
signature against the committed public key. **Serve the manifest byte for byte as it was signed**, because any
re-encoding (line endings, minifying) breaks the signature.

[`examples/manifest.json`](examples/manifest.json) is a signed example, and
[`examples/manifest.schema.json`](examples/manifest.schema.json) describes the format.

## Updating a running exe

Windows won't let you overwrite or delete a running `.exe`, but it does let you rename one. So an update:

1. downloads and verifies the new exe, and writes it next to the old one as `<id>.exe.new`;
2. renames the running `<id>.exe` to `<id>.exe.old`;
3. renames the new file to `<id>.exe`. If that fails, the old one is put back.

The running copy keeps working, and the next start runs the new one. The `.old` file is deleted straight away if
nothing is using it. Otherwise the manager deletes it on its next start. The manager updates itself the same way.

## Versions of tools it didn't install

When adopting an exe, the manager reads the version from its VERSIONINFO resource (`ProductVersion`). The manager
embeds one itself (see `build.rs`). If an exe has none, and when this was written `rustree` and `portkilla` didn't,
the manager checks whether the file is byte-identical to the latest release and uses that version. If it isn't, the
version is recorded as `unknown`, which offers an update to the latest. A copy that matches the latest release's
sha256 always counts as current, whatever its version resource says.

## Why WinHTTP

Downloads use **WinHTTP**, the HTTP client built into Windows, through the `windows` crate the app already depends
on. The alternatives cost a lot more size:

- `reqwest` pulls in `hyper`, `tokio` and a TLS stack (`rustls` plus `ring`/`aws-lc`, or `native-tls`), which adds
  megabytes to the exe and a lot of compile time for one GET request every so often.
- `ureq` is lighter but still brings its own TLS (`rustls` + `ring`) and certificate roots.

WinHTTP adds nothing to the exe: TLS, certificate validation and the system proxy settings
(`WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY`) all come from Windows. Redirects are followed, which GitHub release assets
need, and an HTTPS→HTTP downgrade is refused. Because the manifest is signed and every download is hash-pinned, the
security model doesn't depend on which HTTP stack is used.

The other dependencies are small too: `ed25519-compact` (a verify-only ed25519 with no dependencies of its own), and
`sha2`, `serde` and `serde_json`, which GPUI already brings in. The release exe is about 5.6 MB, against 5.2 MB for
portkilla. Almost all of that is GPUI.

## Build

```powershell
cargo build --release -p winvski
```

```powershell
cargo test --release -p winvski
```

The icon is generated by `tools/make_icon.py` (needs Pillow) into `resources/app.ico`.
