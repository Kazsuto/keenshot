# KeenShot

Screen capture, annotation and recording for Windows 11. Open source, offline, no account, no telemetry.

> **Status: early development.** KeenShot captures an area of the screen from its tray icon or from `Ctrl+Shift+1`, and keeps the image in memory. Nothing shows or saves the capture yet: that comes next.

## How it is built

- **Shell:** [Tauri 2](https://tauri.app). The app uses the WebView2 runtime that ships with Windows 11, so the installer stays around 2 MB.
- **Core** (`src-tauri/`): Rust. It owns the state and is the only layer that calls Windows APIs.
- **UI** (`src/`): React 19, TypeScript, Vite and Tailwind CSS 4. One route per window; it renders and sends typed commands to the core (`src/commands.ts` ↔ `src-tauri/src/commands.rs`).

KeenShot has no main window. It lives in the notification area and shows floating surfaces, each excluded from screen captures.

## Develop

Requirements: Windows 11, [Node.js](https://nodejs.org) 22 or later, [pnpm](https://pnpm.io), and [Rust](https://rustup.rs) 1.94 or later with the MSVC toolchain.

```sh
pnpm install
pnpm tauri dev      # run the app with hot reload
pnpm tauri build    # build the installer into src-tauri/target/release/bundle/nsis/
```

Run the core's checks with `cargo test` inside `src-tauri/`.

The tray icon is the entry point: left click starts an area capture, right click opens the menu. `Ctrl+Shift+1` starts an area capture from any application. Drag to trace the area, release to capture it; Esc, or the shortcut again, cancels. Only one KeenShot runs at a time: a second launch exits at once.

Three environment variables help when checking a change in a development build:

- `KEENSHOT_DEV_OPEN=preferences,overlay,menu` opens these surfaces at launch.
- `KEENSHOT_DEV_CAPTURABLE=1` lets screenshot tools see KeenShot's windows, which are otherwise hidden from every capture.
- `KEENSHOT_DEV_SAVE=<folder>` also writes each capture to `capture.bmp` in that folder, and each capture prints its size to stderr.

All three are ignored by release builds.

**No icon after launch?** KeenShot starts without a window. Windows 11 files every new tray icon under its hidden icons; if that menu is turned off, the icon is not reachable at all. Turn KeenShot on in Settings > Personalization > Taskbar > Other system tray icons.

## Privacy

At runtime KeenShot makes no network request. The only planned exception is an update check that can be turned off.

## License

Not chosen yet. It will be set before the first release.
