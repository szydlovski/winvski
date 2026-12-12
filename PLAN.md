# winvski: plan

**winvski** (Windows + Szydłowski) is a family of small Windows tools. Each one is a single `.exe` that does one job
well, starts instantly and needs no installer. Every tool is written in Rust with GPUI.

Tools:

| Tool             | What it does                                                    | Admin | State   |
| ---------------- | --------------------------------------------------------------- | ----- | ------- |
| `rustree`        | Disk space treemap, reads the NTFS MFT directly                 | yes   | built   |
| `portkilla`      | Shows which process holds a port and kills it                   | yes   | built   |
| `depsterminator` | Finds and deletes `node_modules`, `target` and other build junk | yes   | built   |
| `winvski`        | Manager: launches, installs and updates tools                   | no    | built   |
| `hostage`        | hosts file manager (name is a suggestion)                       | yes   | planned |

Ground rules for every tool:

1. **One executable.** No installer, no runtime and no DLLs next to it. Copy it anywhere and it runs.
2. **No hidden state where possible.** A tool's state should live in the thing it manages (the hosts file, the
   registry, the disk). If a tool must keep state, it uses one file in `%APPDATA%\winvski\<tool>\`. The one exception is
   the manager's `installs.json`, which sits in `%APPDATA%\winvski\` itself because it describes every tool.
3. **Works without the manager.** The manager is a convenience for updates, never a requirement.
4. **Ask for admin only when needed.** A tool that needs it embeds `requireAdministrator` in its manifest. The
   manager itself never runs elevated.

---

## 1. Monorepo layout

```
winvski/
├─ Cargo.toml              # [workspace], shared [profile.release], shared dependency versions
├─ rustfmt.toml            # one format for every crate (120 columns)
├─ apps/
│  ├─ rustree/
│  ├─ portkilla/
│  ├─ depsterminator/
│  └─ winvski/             # the manager
├─ crates/
│  ├─ ui/                  # winvski-ui: the design system (tokens, marks, chrome, controls, Flash, Arm)
│  ├─ sys/                 # winvski-sys: elevation, relaunch as admin, Explorer, %APPDATA%\winvski\<tool>
│  └─ build/               # winvski-build: build.rs helper, embeds manifest, icon and VERSIONINFO
├─ site/                   # the website, including the generated manifest.json
├─ tools/                  # make_icons.py (all app icons), winvski-sign (manifest signing)
└─ .github/workflows/
```

Why this layout:

- `rustree` and `portkilla` already repeat the same pieces: `build.rs` with `embed-resource`, the admin + DPI manifest,
  the `gpui` 0.2.2 dependency without default features, the release profile and portkilla's window-drag workaround.
  These move into `crates/` once and every new tool gets them for free.
- One workspace means one `target/` folder, so `gpui` compiles once for all apps instead of once per repository.
  That is the biggest time saver.
- Each app is still its own binary crate and its own `.exe`. Nothing about distribution changes.
- **Keep the git history** when moving the apps in: `git subtree add --prefix=apps/rustree ../rustree main`, or
  `git filter-repo --to-subdirectory-filter apps/rustree` and then merge. Both keep every old commit.

`VERSIONINFO` matters: the manager reads the version from an `.exe` it did not install. So every app embeds its
`CARGO_PKG_VERSION` into the Windows version resource through `crates/build`.

### UI conventions

The design pass (December 2026) settled one look for every app. `crates/ui` implements it; apps use it and keep no
copies of shared colours or components.

- **One system, distinct layouts.** Every app shares tokens and parts. What sets an app apart is its mark and
  gradient and a layout built for its job. A new app never copies another app's screen.
- **Marks.** rustree: treemap blocks, indigo → cyan. portkilla: bolt, cyan → pink. depsterminator: shrinking bars,
  orange → amber. winvski: a 2×2 grid with one tile per sibling. `tools/make_icons.py` draws the same shapes into
  each `.ico`.
- **Neutral UI.** Near-black, opaque windows, no blur or glows. The gradient appears only in the mark, progress and
  focus. Status colours (danger, warn, ok) carry meaning only.
- **Two lines per window:** under the title bar and above the bottom bar. Everything between is separated by space.
- **Chrome.** The shared title bar (mark, name, mono version) uses GPUI's native window control areas in every app.
  Apps that work better elevated show "Not admin · Restart as admin" in it when they aren't.
- **Bottom bar.** A 28px mono status bar for messages (an action bar in apps whose main action sits at the bottom).
  Messages last 4 s, errors 10 s. Shortcuts live in tooltips, not in the status bar.
- **Destructive actions arm first.** The button turns solid red and reads "Click again…". It disarms after 4 s, on
  Esc, or when the selection changes.
- **Keyboard.** Esc disarms, then clears input. F5 rescans or refreshes.
- **Copy.** Sentence case everywhere.

---

## 2. hostage: hosts file manager

Reads `C:\Windows\System32\drivers\etc\hosts` on launch and lets you add, edit, remove, enable and disable entries,
with every change saved straight away.

### The hosts file is the only state

The question was whether swapping entries needs state outside the file. It doesn't, if the file carries a little
structure in comments that Windows ignores anyway:

```hosts
# Ordinary comments are kept exactly as they are.
127.0.0.1   localhost

#> group: client-a staging
10.0.0.15   api.client-a.test
#10.0.0.16  cdn.client-a.test           <- disabled entry: a comment that parses as "IP host..."
#> end

127.0.0.1   myapp.test        # inline comments are kept too
#192.168.1.20 myapp.test                  <- same host, another IP: a "variant"
```

- **Disable = comment out.** A disabled entry is a commented line that parses as `IP host [host...]`. Any other comment
  is plain text and stays untouched.
- **Variants come from the file itself.** When two entries name the same host, enabling one disables the other, like
  radio buttons. Switching `myapp.test` between local and LAN is one click, and no profile file is needed.
- **Groups** are optional `#> group: name` / `#> end` markers. A group has one switch that turns all of its entries on
  or off. To another editor, the markers are plain comments.
- The parser has to **round-trip**: reading and writing a file that wasn't changed must produce the same bytes,
  including blank lines, spacing, line endings and any BOM. Only edited lines change. This is the most important
  test.

Profiles (named sets such as "work" and "home") could come later as a group of groups. Leave them out of v1.

### Details that matter

- **Write safely.** Write to `hosts.tmp` in the same folder, then use `ReplaceFileW`/`MoveFileExW`, so a crash can't
  leave a half-written file. Before the first change in each session, copy the original to `hosts.winvski.bak`.
- **Flush DNS after saving.** Call `DnsFlushResolverCache` from `dnsapi.dll`, or run `ipconfig /flushdns` as a
  fallback. Without this, people think the change didn't work.
- **Watch for outside changes** with `ReadDirectoryChangesW`. If another program (Docker Desktop, a VPN or an editor)
  changes the file, reload it and show a short notice. Docker Desktop also writes its own `# Added by Docker Desktop`
  block. Show blocks like that read-only, or at least warn before editing them.
- **Microsoft Defender** reports hosts files that redirect Microsoft domains as `HostsFileHijack`. Normal dev entries
  are fine. Say so in the README so nobody is surprised.
- **Admin:** use the same model as portkilla. Release builds require elevation. Debug builds open read-only with an
  "elevate" link.
- **Validation:** check IPv4 and IPv6 addresses and hostname syntax while the user types. Flag entries that are exact
  duplicates.

### UI sketch

One list with filter-as-you-type at the top. Each row has a toggle, IP, hostnames and comment. Rows for the same
hostname are grouped visually so variants are easy to see. Groups are collapsible headers with one toggle each. Edit
inline, and use `Del` with the same "arm, then confirm" pattern as portkilla's kill button. `Ctrl+Z` undoes the last
write, which the backup makes simple.

---

## 3. winvski: the manager

A standalone `.exe` like the others. Every tool remains downloadable on its own from the website. The manager adds
three things:

1. **Catalog:** lists every winvski tool from the website's `manifest.json`, showing which are installed and which
   have updates.
2. **Managed installs:** downloads a tool into the winvski folder, adds a Start menu shortcut and keeps it up to date.
3. **Launcher:** a quick way to open any installed tool, the "router" part.

### The manifest (served by the website)

```json
{
  "schema": 1,
  "generated": "2026-12-11T12:00:00Z",
  "apps": [
    {
      "id": "portkilla",
      "name": "Portkilla",
      "tagline": "Find and kill whatever is hogging a port",
      "admin": true,
      "kind": "app",
      "latest": {
        "version": "0.2.0",
        "date": "2026-11-30",
        "url": "https://github.com/<user>/winvski/releases/download/portkilla-v0.2.0/portkilla.exe",
        "sha256": "…",
        "size": 1234567,
        "notes": "https://winvski…/portkilla#0.2.0"
      }
    }
  ]
}
```

- CI creates this file from the release tags, so nobody edits it by hand.
- **Sign it.** These executables run as admin, so a hacked website or CDN must not be able to push a malicious update.
  Sign `manifest.json` with an ed25519 key (minisign style) that is kept offline or in CI secrets, and build the public
  key into the manager. The manager rejects a manifest with a bad signature and a download with the wrong `sha256`.
  This takes very little code and is the most important part of the manager's design.
- `kind` leaves room for `"daemon"` later (see below).

### Installs

Tracked installs are listed in `%APPDATA%\winvski\installs.json`:

```json
{ "installs": [ { "id": "portkilla", "path": "C:\\Users\\…\\winvski\\portkilla.exe", "version": "0.2.0", "managed": true } ] }
```

- **Default location:** `%LOCALAPPDATA%\Programs\winvski\`, which is per-user and needs no admin to write to. That is
  why the manager can run unelevated even though the tools it installs ask for admin themselves.
- **Adopting:** point the manager at an `.exe` you downloaded yourself. It reads the version resource and starts
  tracking that copy in place.
- **Download only:** "Save as…" fetches and verifies the `.exe` but doesn't track it.
- **Updating a running tool:** Windows lets you rename a running `.exe`. Rename it to `tool.exe.old`, write the new
  file, and delete `.old` on the next start. No "please close the app first" prompt.
- The manager updates itself the same way.
- **Update check:** on launch, plus a manual button. No background service just for this.

### Daemons later

Some future tools will need to keep running: hotkeys, watchers, keep-awake. Recommended approach:

- A daemon is still a single `.exe` with a `--background` mode and a tray icon. That keeps the "one exe" rule.
- The manager can turn **start at login** on and off with an `HKCU\…\Run` entry, or a scheduled task when admin is
  needed at login (a Run entry can't elevate silently).
- No shared `winvskid` service for now. One shared host process would be a much bigger commitment. Reconsider only if
  three or more daemons share real needs, like one tray icon or shared hotkeys.

This is where the manager starts to pay off as a control panel: "which winvski things run at startup" is a screen it
can show.

---

## 4. Website and releases

- One release workflow per app, started by tags like `hostage-v0.1.0`. It builds on `windows-latest`, attaches the
  `.exe` to a GitHub Release, then regenerates and signs `manifest.json` and deploys `site/`.
- The site lives in `site/` and is deployed to GitHub Pages. The main page (`/`) is the landing page for the
  winvski manager and the family as a whole, and each tool gets a subpage (`/rustree/`, `/portkilla/`, ...). The
  layout grew out of rustree's original landing page; marks and colours follow the apps.
- The site is a static page per tool with a live HTML preview of the app and a download button pointing to the same
  release asset.
- **Code signing** (Authenticode) is optional at first. Without it, SmartScreen warns on download. Azure Trusted
  Signing is the cheapest option if that warning becomes a problem.

---

## 5. Order of work

1. Create the workspace and move `rustree` and `portkilla` in, keeping their history. Pull the shared code into
   `crates/build`, `crates/sys` and `crates/ui` until both apps build from the workspace and behave exactly as before.
2. Build `hostage`: parser and round-trip tests first, then the UI.
3. Set up release CI, the generated and signed manifest, and a minimal site.
4. Build the `winvski` manager: catalog, install, adopt, update.
5. More tools (below).

---

## 6. Tool ideas

Same spirit as the current tools: Windows-specific, aimed at developers and power users, and each one an annoyance
that ends with one click.

**Uses rustree's MFT engine** (move it to `crates/mft` and reuse it):

- **Instant file search.** Searches file names across a whole drive as you type, like Everything. The engine already
  exists in rustree.
- **Build junk sweeper (in progress as `depsterminator`).** Finds every `node_modules`, `target`, `.next`, `dist`, `__pycache__` and `.gradle` folder on a
  drive, with size and last-modified date, and deletes them in bulk. Very useful to developers.
- **Duplicate finder.** Groups files by size from the MFT, then compares hashes only where sizes match.

**Companions to portkilla:**

- **Who's locking this file?** Pick or drop a file or folder to see which process holds it, using the Restart
  Manager API, then kill it the same way. Probably the strongest idea here, and a natural sibling of portkilla.
- **Service switch.** A fast list of Windows services (and Docker containers?) with start, stop and startup-type
  controls, without `services.msc`.

**Configuration editors (same style as hostage):**

- **PATH and environment editor.** User and system variables, with PATH shown as a list: highlights folders that don't
  exist and duplicates, supports drag to reorder and broadcasts `WM_SETTINGCHANGE` so new terminals see the change.
- **Startup manager.** One list of everything that runs at login: Run keys, the Startup folder and scheduled tasks,
  each with a toggle.
- **DNS switcher.** Switches the active adapter between automatic, 1.1.1.1, 8.8.8.8 and a custom server. Goes well
  with hostage.

**Daemons (would use the manager's startup support):**

- **Keep-awake.** A tray icon that stops sleep for a set time or while a chosen process runs.
- **Audio switcher.** A hotkey cycles the default output device (speakers, headphones).
- **Port watch.** A tray notification when something starts listening on a port you watch, or when your dev server
  dies.

**Developer chores:**

- **WSL and Docker disk compactor.** `ext4.vhdx` and Docker's disk image grow but never shrink. One button shuts down
  WSL, compacts the image and shows the space recovered. Few tools handle this.
- **Local certificate helper.** A GUI for creating and trusting local development certificates (mkcert-style) for the
  hostnames you set up in hostage.
