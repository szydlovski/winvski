# depsterminator

Finds every dependency and build-output folder on a drive (`node_modules`, Rust `target`, `.venv`, `.next`, .NET
`bin`/`obj` and friends) and deletes them in bulk. Written in Rust with [GPUI](https://gpui.rs) (Zed's GPU-accelerated
UI framework).

Pick a drive, hit **Scan**, and get the reclaimable total, a bar split by folder kind, and one row per project with its
dependency folders, total size and when the project was last touched. Projects untouched for a year stand out. Select
what you don't need and delete it.

## How it finds them

depsterminator reads the **NTFS Master File Table** directly, the same way rustree does (the reader is a copy of
rustree's, extended to also read each record's last-write time and junction flag). One pass over the raw volume gives
every file and folder on the drive, with no per-folder syscalls. The rules are then applied to the rebuilt hierarchy.

The rules live in one table in [`src/rules.rs`](src/rules.rs). Each is "a folder named X, when Y holds", so a plain
name is never enough where it could be a real folder:

| Folder | Kind | Only when |
| --- | --- | --- |
| `node_modules` | Node | `package.json` beside it |
| `.next`, `.svelte-kit`, `.turbo`, `.parcel-cache`, `.expo` | Next.js, SvelteKit, … | `package.json` beside it |
| `.nuxt`, `.output` | Nuxt | `nuxt.config.*` beside it |
| `.angular` | Angular | `angular.json` beside it |
| `bower_components` | Bower | `bower.json` beside it |
| `target` | Rust / Maven | `Cargo.toml` / `pom.xml` beside it |
| `.gradle`, `build` | Gradle | `build.gradle(.kts)` or `settings.gradle(.kts)` beside it |
| `bin`, `obj` | .NET | a `*.csproj`, `*.fsproj` or `*.vbproj` beside it |
| `__pycache__`, `.pytest_cache`, `.mypy_cache`, `.ruff_cache` | Python cache | always |
| `.tox`, `.nox` | Python tox | `tox.ini` / `noxfile.py` beside it |
| `.venv`, `venv`, `env`, `.env` | Python venv | holds a `pyvenv.cfg` |
| `.dart_tool`, `build` | Dart | `pubspec.yaml` beside it |
| `vendor` | PHP | `composer.json` beside it |
| `.terraform` | Terraform | a `*.tf` beside it |
| `.zig-cache`, `zig-cache`, `zig-out` | Zig | `build.zig` beside it |
| `_build`, `deps` | Elixir | `mix.exs` beside it |
| `.stack-work` | Haskell | always |
| `elm-stuff` | Elm | `elm.json` beside it |
| `cmake-build-*`, `build`, `out` | CMake | holds a `CMakeCache.txt` |

Once a folder matches, the scan doesn't look inside it, so nested `node_modules` count toward the outer one. Some places
are never searched because what lives there belongs to installed software (deleting a VS Code extension's
`node_modules` breaks the extension): `Windows`, `Program Files`, `ProgramData` and other system folders at the drive
root, and `AppData`, `.git`, `.vscode`, `.cursor`, `.cargo`, `.rustup`, `.nuget`, `.m2`, `.npm`, `scoop` and a few more
anywhere.

On top of that, your own **excludes** are never scanned, listed or deleted (see [Settings](#settings)). By
default they cover `%SystemRoot%`, `C:\Program Files*`, `%ProgramData%`, `%APPDATA%` and `%LOCALAPPDATA%`.

**Last touched** is the newest file in the project folder, *outside* its dependency folders. A fresh `npm install` in a
two-year-old project doesn't make it look recent.

Reading the raw volume requires **administrator rights**, so the release build asks for elevation (UAC) on launch. If
the MFT can't be read (no admin, or the drive isn't NTFS), depsterminator falls back to a parallel folder walk. The
tooltip on the line under the total says which method ran; "Restart as admin" in the title bar relaunches elevated.

## What it won't let you delete by accident

Every folder is checked for two kinds of use, and the reason is shown on its project's row:

- **In use** (dimmed, with a lock instead of a checkbox, "In use by node.exe"): a running program has its executable or
  a loaded DLL inside the folder, as every process's module list reports it. That catches a dev server's `node.exe` in `node_modules`, a
  running binary in `target`, a venv's `python.exe`, a native `.node` addon. These folders can't be selected; close
  the program and rescan. When only some of a project's folders are in use, the rest stay selectable.
- **Recent** (dimmed, "Recent"): the project was touched within the last `recent_days` (14 by default). Ctrl+A,
  Shift+click ranges and the "Untouched for" quick-select skip these rows; clicking one row still selects it.

Then, right before each folder is deleted, it is checked again, because the scan may be minutes old. The folder must
still lie inside the scanned drive or folder, not be excluded, have no junction or symlink anywhere on the way to it,
still match its detection rule on disk (the `package.json` is still there, say), and no running program may have
loaded anything from it. A folder that fails any check is left alone and its row shows ⚠ with the reason.

## How it deletes

Deleting is **permanent**: nothing goes to the Recycle Bin, which takes minutes for a single large `node_modules`. The
bottom bar says so next to the Delete button, and the button needs two clicks (it arms, "Click again to delete 3"; it
disarms by itself after 4 seconds, on Esc, or when the selection changes).

- Every file is deleted with POSIX semantics and `FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE`, so **read-only
  files** go too, without changing their attributes first. On file systems that can't do that (FAT), it clears the
  read-only bit and falls back to a classic delete.
- **Junctions and symlinks are never followed.** They are opened with `FILE_FLAG_OPEN_REPARSE_POINT` and removed as
  links; whatever they point to is left alone. pnpm and Yarn workspaces put junctions all over `node_modules`, so this
  matters.
- **Long paths** work: every path is in `\\?\` form, so the 260-character limit doesn't apply.
- Folders are deleted one after another, each in parallel (rayon, per directory and per file). The bottom bar shows
  the folder being deleted and bytes freed. **Stop** finishes the current file and stops.
- A folder **stops at its first error** (a file held open, say): nothing is retried, the rest of that folder is left as
  it is, and deletion moves on to the next folder. The row stays in the list with a ⚠ and the error.

## Settings

One small text file, `%APPDATA%\winvski\depsterminator\settings.txt`, written with defaults on first run and re-read
on every scan. **Excludes** opens it in Notepad; the ⊘ button on a hovered row adds that row's project to it.

```ini
# Projects touched within this many days are marked 'recent'.
recent_days = 14

# Folders never scanned, listed or deleted. %VARIABLES% are expanded;
# a * inside a name matches anything (C:\Program Files* covers both).
exclude = %SystemRoot%
exclude = C:\Program Files*
exclude = %ProgramData%
exclude = %APPDATA%
exclude = %LOCALAPPDATA%
exclude = D:\work\client-x
```

## Build

Requires a stable Rust toolchain with the MSVC target. From the repo root:

```powershell
cargo build --release -p depsterminator
```

The result is a single self-contained executable: `target\release\depsterminator.exe`.

Debug builds run without admin and use the folder walk, which is handy for UI work. A folder passed on the command line
is added to the drive picker and scanned straight away, which is the safe way to try deleting things:

```powershell
cargo run -p depsterminator -- C:\some\scratch\folder
```

```powershell
cargo test -p depsterminator
```

The app icon is generated by `tools/make_icon.py` (needs Pillow) into `resources/app.ico`, which `build.rs` embeds in the
exe.

## Using it

| Action | Does |
| --- | --- |
| Drive picker (**C: ▾**) | Pick a drive or a command-line folder and scan it |
| **Scan** / **Rescan** (or F5) | Find dependency folders on the selected drive (**Cancel** while running) |
| Click a kind in the bar or its legend | Show only that kind (node_modules, target, Other); click again for all |
| **Untouched for** 3 mo / 6 mo / 1 yr | Select exactly the visible unprotected projects older than that; **Any** clears the selection |
| **Size ▾** / **Age ▾** | Sort largest first, or oldest first |
| Type anywhere | Filter by path or kind (Esc clears, Ctrl+Backspace too) |
| Click a project | Select or deselect its folders (not possible for folders in use) |
| Shift+click a project | Select or deselect the range from the last clicked project, skipping protected ones |
| Ctrl+A | Select every visible unprotected project, or deselect all visible ones |
| Hover a project → folder button | Show it in Explorer |
| Hover a project → ⊘ button | Exclude that project from now on |
| **Excludes** | Open the settings file in Notepad (applies on the next scan) |
| **Delete**, then **Click again to delete N** | Delete the selected folders permanently (Esc disarms) |

## Code layout

```
src/
  main.rs          window setup
  rules.rs         the detection table, protected folders, name patterns
  settings.rs      settings file: excludes, recent days
  inuse.rs         which running programs have files loaded from a folder
  app/
    mod.rs         state, actions (scan, group by project, sort, filter, select, delete)
    header.rs      reclaimable total, drive picker, scan button, kind bar; age, sort and filter row
    table.rs       project list, bottom bar with Delete, empty states
  scan/
    mod.rs         records, rule matching, sizes and project ages
    mft.rs         NTFS MFT reader (from rustree, plus times and junctions)
    walk.rs        parallel directory walk (rayon)
  delete.rs        pre-delete checks; parallel delete: POSIX semantics, no link following,
                   long paths, stop at first error
  drives.rs        drive enumeration (Win32), command-line folders
  format.rs        byte and count formatting
```

## Known limits

- Sizes are **logical** file sizes, so the space actually freed is usually a bit more (a `node_modules` full of small
  files wastes a lot of cluster slack).
- A file with several hard links is counted once. pnpm's store hard-links packages into every project, so deleting one
  project's `node_modules` frees less than its size if other projects share the same packages.
- The protected-folder list and the default excludes are a guess at where installed software keeps its own
  dependencies. Anything outside them that matches a rule is listed, so look before deleting.
- "In use" means a program has an executable or DLL loaded from the folder. A program that only has ordinary files
  open there (an editor, a file watcher) isn't detected up front; deleting that folder stops at the first file it
  can't remove.
- Windows only. The UI uses Segoe Fluent Icons and Cascadia Mono (both ship with Windows 11), and Inter if it's
  installed.
