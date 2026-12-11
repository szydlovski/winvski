# depsterminator

Finds every dependency and build-output folder on a drive (`node_modules`, Rust `target`, `.venv`, `.next`, .NET
`bin`/`obj` and friends) and deletes them in bulk. Written in Rust with [GPUI](https://gpui.rs) (Zed's GPU-accelerated
UI framework).

Pick a drive, hit **Scan**, and get one row per dependency folder with its project, kind, size and when the project was
last touched. Stale projects stand out. Select what you don't need and delete it.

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

**Last touched** is the newest file in the project folder, *outside* its dependency folders. A fresh `npm install` in a
two-year-old project doesn't make it look recent.

Reading the raw volume requires **administrator rights**, so the release build asks for elevation (UAC) on launch. If
the MFT can't be read (no admin, or the drive isn't NTFS), depsterminator falls back to a parallel folder walk. The
stats bar shows which method ran.

## How it deletes

Deleting is **permanent**: nothing goes to the Recycle Bin, which takes minutes for a single large `node_modules`. The
UI says so next to the Delete button, and the button needs two clicks (it arms, then asks again; it disarms by itself
after a few seconds).

- Every file is deleted with POSIX semantics and `FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE`, so **read-only
  files** go too, without changing their attributes first. On file systems that can't do that (FAT), it clears the
  read-only bit and falls back to a classic delete.
- **Junctions and symlinks are never followed.** They are opened with `FILE_FLAG_OPEN_REPARSE_POINT` and removed as
  links; whatever they point to is left alone. pnpm and Yarn workspaces put junctions all over `node_modules`, so this
  matters.
- **Long paths** work: every path is in `\\?\` form, so the 260-character limit doesn't apply.
- Folders are deleted in parallel (rayon, per directory and per file). The bar shows the folder being deleted, bytes
  freed and files removed. **Stop** finishes the current file and stops.

Folders that couldn't be fully deleted (a file in use, say) stay in the list with a ⚠ and the reason in the status bar.

## Build

Requires a stable Rust toolchain with the MSVC target. From the repo root:

```powershell
cargo build --release -p depsterminator
```

The result is a single self-contained executable: `target\release\depsterminator.exe`.

Debug builds run without admin and use the folder walk, which is handy for UI work. A folder passed on the command line
shows up as an extra card next to the drives, which is the safe way to try deleting things:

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
| Click a drive card | Select it |
| **Scan** / **Rescan** (or F5) | Find dependency folders on the selected drive (**Cancel** while running) |
| Click a column header | Sort by project, kind, last touched or size (click again to reverse) |
| Type anywhere | Filter rows by path or kind (Esc clears, Ctrl+Backspace too) |
| Click a row | Select or deselect it |
| Shift+click a row | Select or deselect the range from the last clicked row |
| Header checkbox, or Ctrl+A | Select or deselect every visible row |
| **30 days** / **90 days** / **6 months** / **1 year** | Select exactly the visible rows whose project is older than that |
| Hover a row → folder button | Show the folder in Explorer |
| **Delete**, then **Click again** | Delete the selected folders permanently |

## Code layout

```
src/
  main.rs          window setup
  rules.rs         the detection table, protected folders, name patterns
  app/
    mod.rs         state, actions (scan, sort, filter, select, delete)
    header.rs      title bar, drive picker, scan button, stats strip
    table.rs       filter and quick-select row, hit table, delete bar, status bar
  scan/
    mod.rs         records, rule matching, sizes and project ages
    mft.rs         NTFS MFT reader (from rustree, plus times and junctions)
    walk.rs        parallel directory walk (rayon)
  delete.rs        parallel delete: POSIX semantics, no link following, long paths
  drives.rs        drive enumeration (Win32), folder cards
  explorer.rs      reveal paths in Explorer
  theme.rs         colors, fonts, icons
  format.rs        byte and count formatting
```

## Known limits

- Sizes are **logical** file sizes, so the space actually freed is usually a bit more (a `node_modules` full of small
  files wastes a lot of cluster slack).
- A file with several hard links is counted once. pnpm's store hard-links packages into every project, so deleting one
  project's `node_modules` frees less than its size if other projects share the same packages.
- The protected-folder list is a guess at where installed software keeps its own dependencies. Anything outside it that
  matches a rule is listed, so look before deleting.
- Windows only. The UI uses Segoe Fluent Icons and Cascadia Mono (both ship with Windows 11), and Inter if it's
  installed.
