# portkilla

A tiny, good-looking Windows app that tells you which process is listening on a port and lets you kill it. Written in Rust on [GPUI](https://gpui.rs), Zed's GPU-accelerated UI framework.

## Use

Run `portkilla.exe` and accept the UAC prompt. Release builds always run as administrator so they can kill services and other users' processes.

- Type a port: results update live, refreshing every 1.5 s.
- `↑` / `↓` change the port by one, `Esc` clears it, and `Ctrl+V` pastes it (`localhost:3000` becomes `3000`).
- **kill** arms the button and **sure?** terminates the process. The button disarms itself after 3 s.
- PIDs 0 and 4 (Windows kernel) and portkilla itself show **system** and can't be killed.
- Drag the window by its top bar. Minimize and close are custom buttons, because gpui 0.2 doesn't implement window moves on Windows; see `sys::begin_window_drag`.

## Build

Requires the MSVC Rust toolchain and the Windows 10/11 SDK (for `fxc.exe`, which compiles the shaders, and `rc.exe`).

```powershell
cargo build --release   # -> target\release\portkilla.exe (requests admin)
cargo build             # debug build, runs unelevated, has a "not admin · elevate" link
```

`tools/make_icon.py` regenerates `resources/app.ico` (needs Pillow).
