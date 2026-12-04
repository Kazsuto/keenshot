# KeenShot

Screen capture, annotation and recording for Windows 11. Open source, offline, no account, no telemetry.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/readme/editor-dark.png">
  <img src=".github/readme/editor-light.png" alt="The KeenShot editor showing a sample dashboard set on a pink and purple gradient, with a framed card, an arrow and a 'Best day' label pointing at the tallest bar, and a column of email addresses blurred out." width="900">
</picture>

**[Download the latest release](https://github.com/Kazsuto/keenshot/releases/latest)** · Windows 11 x64 · [User guide](USAGE.md)

> [!NOTE]
> KeenShot is in early development: 0.1.0 is its first release.

## Features

- **Capture** an area, a window, a screen, after a delay, or content longer than the screen by scrolling.
- **Keep each capture at hand** in a floating thumbnail: copy, save, drag into another app, or pin it above every window.
- **Annotate**: shapes, arrows, text, callouts, counters, emojis, freehand, redaction, spotlight, magnifier.
- **Edit**: crop, cut out, rotate, resize, join images, set the capture on a background, save an editable project.
- **Record** an area, a window or a screen as MP4 or GIF, with the microphone, the PC's sound, clicks and keys. Trim or lighten the video afterwards.
- **Find captures again** in a history of the last days and a library of the captures folder.
- **Automate** any capture with [`keenshot://` links](USAGE.md#link-commands).
- English or French, light or dark theme, every shortcut configurable.

## Install

1. Download `KeenShot_<version>_x64-setup.exe` from the [latest release](https://github.com/Kazsuto/keenshot/releases/latest).
2. Run it. It installs for your account only, without administrator rights.
   The installer is not code-signed: if SmartScreen stops it, choose **More info**, then **Run anyway**.
3. KeenShot starts in the notification area, next to the clock, and opens its first-launch window.

The WebView2 runtime KeenShot needs is part of Windows 11. To uninstall: **Settings › Apps › Installed apps › KeenShot › Uninstall**.

**No icon?** Windows 11 hides new tray icons. Turn KeenShot on in **Settings › Personalization › Taskbar › Other system tray icons**.

## Your first capture

1. In the first-launch window, pick the capture shortcut (`Print Screen` or `Ctrl+Shift+1`) and keep the captures folder (`Pictures\KeenShot`).
2. Press the shortcut, drag over the part of the screen you want, and release. `Esc` cancels.
3. A thumbnail appears bottom right. The capture is already saved and copied: paste it with `Ctrl+V`, or hover the thumbnail to annotate or pin it.

Left click on the tray icon also starts an area capture; right click opens every other mode and the preferences.

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+1` | Capture an area |
| `Ctrl+Shift+2` | Capture an area into the editor |
| `Ctrl+Shift+3` | Capture the screen |
| `Ctrl+Shift+4` | Capture a window |
| `Ctrl+Shift+5` | Open the capture bar (every mode, delay, video) |
| `Ctrl+Alt+Shift+R` | Record an area; again to stop |

The [user guide](USAGE.md) covers every shortcut, the editor, pins, recording, history and link commands.

## Privacy

- No account, no telemetry, no automatic error report.
- The only network request is the update check: once a day, KeenShot asks GitHub for the latest release. Turn it off in **Preferences › General › Updates**.
- KeenShot turns off the WebView2 runtime's component updates. The runtime itself may still contact Microsoft at launch on a PC signed in to a Microsoft account; KeenShot sends nothing through it.
- Settings and the capture history stay in `%APPDATA%\app.keenshot`.

## Help

Report a bug or ask a question in [GitHub issues](https://github.com/Kazsuto/keenshot/issues).

## Build from source

Requirements: Windows 11, [Node.js](https://nodejs.org) 22+, [pnpm](https://pnpm.io), and [Rust](https://rustup.rs) 1.94+ with the MSVC toolchain.

```sh
pnpm install
pnpm tauri dev      # run with hot reload
pnpm tauri build    # installer in src-tauri/target/release/bundle/nsis/
```

Run the core's tests with `cargo test` in `src-tauri/`.

KeenShot is a [Tauri 2](https://tauri.app) app. The core (`src-tauri/`, Rust) owns the state and is the only layer that calls Windows APIs. The UI (`src/`, React 19, TypeScript, Vite, Tailwind CSS 4) renders one route per window and sends typed commands to the core (`src/commands.ts` ↔ `src-tauri/src/commands.rs`).

<details>
<summary>Debug environment variables (development builds only)</summary>

- `KEENSHOT_DEV_OPEN=a,b,…` runs these surfaces or modes at launch, in order: `overlay`, `select`, `bar`, `editor`, `clipboard`, `menu`, `record`, `recordscreen`, `stop`, `scroll`, `done`, `history`, `library`, `preferences`, `welcome`, `wait` (5 s), `fullscreen`, `previous`, `window`, `timer`, `icons`.
- `KEENSHOT_DEV_CAPTURABLE=1` lets screenshot tools see KeenShot's windows.
- `KEENSHOT_DEV_SAVE=<folder>` also writes each capture to `capture.png` there. Captures and thumbnail actions are printed to stderr.
- `KEENSHOT_DEV_MIC_STOP=<seconds>` makes the microphone fail that long after it starts.

</details>

## License

MIT. See [LICENSE](LICENSE).
