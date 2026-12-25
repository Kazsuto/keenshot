# KeenShot

Screen capture, annotation and recording for Windows 11. Source available, offline, no account; only the update check is counted, anonymously.

<img src=".github/readme/editor-demo.webp" alt="In KeenShot's editor, a pointer outlines failed payments on a sales dashboard, creates a three-color mesh gradient, adds a dark laptop frame and tilts it in 3D." width="880">

**[Download the latest release](https://github.com/Kazsuto/keenshot/releases/latest)** · Windows 11 x64 · [User guide](USAGE.md) · [Website](https://keenshot.app)

> [!NOTE]
> KeenShot is in early development.

## Features

- **Capture** an area, a window, a screen, after a delay, or content longer than the screen by scrolling.
- **Copy the text** of an area, a window or a screen, QR codes included, read offline by Windows.
- **Keep each capture at hand** in a floating thumbnail: copy, save, drag into another app, or pin it above every window.
- **Annotate** with 25 tools. Measure a distance in pixels, select text to copy, align arrows and callouts, or [hide sensitive information](USAGE.md#sensitive-information). Check the result before sharing, as text recognition can miss details.
- **Edit** an image from a file, the clipboard or a capture. Crop, rotate, resize, join images, or add a custom gradient, device frame and 3D tilt. Save an editable project to keep the original and its annotations.
- **Record** an area, a window or a screen as MP4 or GIF, with the microphone, the PC's sound, clicks and keys. Trim or lighten the video afterwards.
- **Find captures again** by text or application in history, reopen annotated projects, or browse saved files in the library.
- **Work with [AI agents](USAGE.md#ai-agents-and-keenshot-cli)** when you enable access. Send numbered feedback, compare changes and let an agent capture the screen or search history. KeenShot masks detected sensitive values by default in agent captures and text results.
- **Automate** any capture with [`keenshot://` links](USAGE.md#link-commands).
- Choose English or French, light or dark theme, global shortcuts and editor tool letters.

<table>
  <tr>
    <td width="50%"><img src=".github/readme/editor.png" alt="The KeenShot editor on a sample dashboard: the title highlighted with a party emoji, three cards numbered 1 to 3, a spotlight on the chart with a 'Launch day!' callout pointing at the tallest bar, and a column of email addresses blurred out."></td>
    <td width="50%"><img src=".github/readme/capture.png" alt="The capture bar under an area traced over a chart, with the Area, Window, Screen, Scrolling, Delay, OCR and Video buttons, the exact size and the Capture button."></td>
  </tr>
  <tr>
    <td>Highlight, number, call out, spotlight and blur in the editor.</td>
    <td>One bar for every kind of capture: area, window, screen, scrolling, text or video.</td>
  </tr>
  <tr>
    <td><img src=".github/readme/background.png" alt="The editor's background panel: gradients, images or a solid colour, padding, inset, corners, shadow, background effect, position and format."></td>
    <td><img src=".github/readme/recording.gif" alt="Animation of a recording: an area is set up in the capture bar's Video mode, its format and sound switches framed beside it, the control bar counts the time while clicks leave rings and Ctrl+C shows in a pill, then the video lands as a thumbnail."></td>
  </tr>
  <tr>
    <td>A background, margins and a shadow, saved as presets.</td>
    <td>Record as MP4 or GIF, with clicks and keys shown in the video.</td>
  </tr>
</table>

## Install

KeenShot comes in two versions, the same app: install one of them, not both.

- **[Microsoft Store](https://apps.microsoft.com/detail/9MXDQK16N8X6)** (recommended): signed by Microsoft, so it installs without a warning, and the Store keeps it up to date. It has no "Annotate with KeenShot" menu in File Explorer; the [user guide](USAGE.md#microsoft-store-version) lists its few differences.
- **Installer** (`.exe`, below): for a PC without the Store. It is not code-signed, so SmartScreen warns before running it, and KeenShot checks for updates itself.

Moving from the installer to the Store version keeps your settings and history: the [user guide](USAGE.md#microsoft-store-version) gives the steps.

To install the `.exe`:

1. Download `KeenShot_<version>_x64-setup.exe` from the [latest release](https://github.com/Kazsuto/keenshot/releases/latest).
   To check it is the file published, compare its SHA-256 with the one at the end of the release notes. In PowerShell, in the folder of the download:

   ```powershell
   (Get-FileHash -LiteralPath (Read-Host "Downloaded installer file name") -Algorithm SHA256).Hash
   ```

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
| `Ctrl+Alt+T` | Copy the text of an area |
| `Ctrl+Alt+R` | Record an area; again to stop |

The [user guide](USAGE.md) covers shortcuts, editing, pins, recording and history. See the [automation reference](AUTOMATION.md) for links, terminal commands and agent tools.

## Privacy

- No account, no automatic error report. The only thing counted is the update check: the request carries nothing but KeenShot's version, and keenshot.app counts it anonymously, with the country its host adds and never your IP address.
- The only network request is that update check: ten seconds after launch, then once a day, KeenShot asks keenshot.app for the latest release, or GitHub directly when the site does not answer. Turn it off in **Preferences › General › Updates**: KeenShot then asks only when you click **Check now** in **Preferences › About**.
- The Microsoft Store version makes no network request at all: the Store updates it, so it has no update check.
- KeenShot turns off the WebView2 runtime's component updates. The runtime itself may still contact Microsoft at launch on a PC signed in to a Microsoft account; KeenShot sends nothing through it.
- Settings and the capture history stay in `%APPDATA%\app.keenshot` (for the Store version, see [where its data lives](USAGE.md#microsoft-store-version)).

## Help

Report a bug or ask a question in [GitHub issues](https://github.com/Kazsuto/keenshot/issues). For a security problem, follow the [security policy](SECURITY.md) instead: the report stays private.

## Build from source

Requirements: Windows 11, [Node.js](https://nodejs.org) 22 or later (`.nvmrc` names the version the project uses), [pnpm](https://pnpm.io), and [Rust](https://rustup.rs) with the MSVC toolchain: rustup installs the version pinned in `rust-toolchain.toml`.

```sh
pnpm install
pnpm tauri dev      # run with hot reload
pnpm tauri build    # installer in src-tauri/target/release/bundle/nsis/
pnpm pack:msix      # Microsoft Store package in src-tauri/target/msix/
```

`pnpm pack:msix` builds the release executables itself, without the installer, and needs the Windows SDK (`makeappx`, `makepri`). The package is unsigned: the Store signs it.

Run the core's tests with `cargo test` in `src-tauri/`.

KeenShot is a [Tauri 2](https://tauri.app) app. The core (`src-tauri/`, Rust) owns the state and is the only layer that calls Windows APIs. The UI (`src/`, React 19, TypeScript, Vite, Tailwind CSS 4) renders one route per window and sends typed commands to the core (`src/commands.ts` ↔ `src-tauri/src/commands.rs`).

<details>
<summary>Debug environment variables (development builds only)</summary>

- `KEENSHOT_DEV_OPEN=a,b,…` runs these surfaces or modes at launch, in order: `overlay`, `select`, `bar`, `editor`, `clipboard`, `menu`, `record`, `recordscreen`, `stop`, `scroll`, `done`, `history`, `library`, `preferences`, `welcome`, `wait` (5 s), `fullscreen`, `previous`, `window`, `timer`, `icons`.
- `KEENSHOT_DEV_CAPTURABLE=1` lets screenshot tools see KeenShot's windows.
- `KEENSHOT_DEV_SAVE=<folder>` also writes each capture to `capture.png` there. Captures and thumbnail actions are printed to stderr.
- `KEENSHOT_DEV_MIC_STOP=<seconds>` makes the microphone fail that long after it starts.
- `KEENSHOT_DEV_MIC_TONE=1`, with the `studio` feature, replaces every microphone with a short tone each second. Nobody is recorded, and `KEENSHOT_DEV_MIC_STOP` has no effect.
- `KEENSHOT_DEV_ENCODER=1280x720@60` refuses to write a video of more pixels or frames per second, recordings included, as a PC with a smaller encoder does.
- `KEENSHOT_DEV_VERSION=<version>` makes the update check compare the latest release with that version instead of the running one, so `0.1.0` gets the update offered.

</details>

## License

[Functional Source License 1.1, MIT Future License](LICENSE.md) (FSL-1.1-MIT). You may use, study, modify and share KeenShot for any purpose except offering a competing commercial product. Each version becomes available under the MIT license two years after its release.
