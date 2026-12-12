# portkilla

A tiny, good-looking Windows app that tells you which process is listening on a port and lets you kill it. Written in Rust on [GPUI](https://gpui.rs), Zed's GPU-accelerated UI framework.

## Use

Run `portkilla.exe` and accept the UAC prompt. Release builds always run as administrator so they can kill services and other users' processes.

- With no port typed, it lists every port with a TCP listener ("In use now"). Click one to fill it in.
- Type a port: the processes holding it (TCP listeners and bound UDP sockets) update live, refreshing every 1.5 s. `Enter` rescans now.
- `↑` / `↓` change the port by one, `Esc` clears it, and `Ctrl+V` pastes it (`localhost:3000` becomes `3000`). These are also in the port field's tooltip.
- **Kill** arms the button and **Click again** terminates the process. It disarms after 4 s or on `Esc`.
- PIDs 0 and 4 (Windows kernel) and portkilla itself show **System** and can't be killed.
- `portkilla 3000` opens with the port filled in.

## Build

Requires the MSVC Rust toolchain and the Windows 10/11 SDK (for `fxc.exe`, which compiles the shaders, and `rc.exe`).

```powershell
cargo build --release   # -> target\release\portkilla.exe (requests admin)
cargo build             # debug build, runs unelevated, shows "Not admin" in the title bar (click it to restart elevated)
```

`tools/make_icon.py` regenerates `resources/app.ico` (needs Pillow).
