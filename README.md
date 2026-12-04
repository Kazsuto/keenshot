# KeenShot

Screen capture, annotation and recording for Windows 11. Open source, offline, no account, no telemetry.

> **Status: early development.** KeenShot captures an area, a screen or a window, and keeps each capture at hand in a floating thumbnail to copy, save, drag into another app or pin above every window, and annotates it with shapes, arrows, text, callouts, counters, emojis, freehand lines, redaction, spotlights and magnifiers, then crops, cuts out, turns, flips or resizes it, joins other images to it, sets it on a background with presets, and saves it as a project to edit again later. Scripts and other tools start any of this with a `keenshot://` link. A history brings back the captures of the last days, and a library shows the whole captures folder. It records an area, a window or a screen as an MP4 or a GIF, with the microphone and the PC's sound, the clicks and the keys typed, behind a control bar that never shows in the video. A retouch shortens a video, makes it lighter or turns it into a GIF. Its preferences set every shortcut, the language (English or French) and the theme.

## Install

KeenShot runs on Windows 11 (x64). The WebView2 runtime it needs is part of Windows 11.

1. Open the [latest release](https://github.com/Kazsuto/keenshot/releases/latest) and download `KeenShot_<version>_x64-setup.exe`. Until a release is published, build the installer yourself (see [Develop](#develop)).
2. Run it. It installs for your account only, without administrator rights. The installer is not code-signed, so Windows SmartScreen may stop it: choose **More info**, then **Run anyway**.
3. KeenShot starts in the notification area (next to the clock; it may be under the `^` arrow) and opens its first-launch window.

To remove it, use **Settings › Apps › Installed apps › KeenShot › Uninstall**.

## Your first capture

1. In the first-launch window, pick the capture shortcut: `Print Screen` or `Ctrl+Shift+1`. Keep the proposed captures folder (`Pictures\KeenShot`), then take the trial capture it offers.
2. Press the shortcut anywhere. The screen dims: drag over the part you want, then release the mouse button. `Esc` cancels.
3. A thumbnail appears in the bottom-right corner. The capture is already saved in the captures folder and copied: paste it with `Ctrl+V` in a document or a chat. Hover the thumbnail to copy, save, annotate, pin or delete it.

Left click on the tray icon also starts an area capture; right click opens the menu with every other kind of capture and the preferences.

## How it is built

- **Shell:** [Tauri 2](https://tauri.app). The app uses the WebView2 runtime that ships with Windows 11, so the installer stays around 4 MB.
- **Core** (`src-tauri/`): Rust. It owns the state and is the only layer that calls Windows APIs.
- **UI** (`src/`): React 19, TypeScript, Vite and Tailwind CSS 4. One route per window; it renders and sends typed commands to the core (`src/commands.ts` ↔ `src-tauri/src/commands.rs`).

KeenShot has no main window. It lives in the notification area and shows floating surfaces, each excluded from screen captures. A screen shot by KeenShot (area, full screen, previous area, timer) lets its menu and application windows on that screen in while it is taken, and any other capture running at that moment sees them too. Window mode, recordings and scrolling captures never show them.

## Develop

Requirements: Windows 11, [Node.js](https://nodejs.org) 22 or later, [pnpm](https://pnpm.io), and [Rust](https://rustup.rs) 1.94 or later with the MSVC toolchain.

```sh
pnpm install
pnpm tauri dev      # run the app with hot reload
pnpm tauri build    # build the installer into src-tauri/target/release/bundle/nsis/
```

Run the core's checks with `cargo test` inside `src-tauri/`.

The first launch asks four things, one per step: the capture shortcut (`Print Screen`, which takes the key from the Windows capture tool, or `Ctrl+Shift+1`, which leaves it), the captures folder, a trial capture, then whether to start with Windows. When Windows or another application keeps `Print Screen`, the step says how to free it.

The tray icon is the entry point: left click starts an area capture (the preferences can make it capture to the editor, open the menu or do nothing), right click opens the menu. Only one KeenShot runs at a time: a second launch exits at once and opens the preferences, the way back if the tray icon is hidden. Each capture mode has its menu entry and a shortcut that works from any application. These are the factory shortcuts; the preferences change each one, turn it off without forgetting it, and name the action that already uses a combination:

| Shortcut | Capture |
| --- | --- |
| `Ctrl+Shift+1` | An area. Drag to trace it, release to capture it; Esc, or the shortcut again, cancels. Hold `Ctrl` at the release to only copy it. |
| `Ctrl+Shift+2` | An area, straight into the editor. Nothing is copied or saved until the image leaves the editor. |
| `Ctrl+Shift+5` | The capture bar, opening on the crosshair alone: drag an area, then adjust it with its eight handles, the exact width and height or an aspect ratio to lock. Its modes show at once: Window lights up the window under the pointer and Screen the screen, on any screen, and a click captures it; Video sets up a recording. A delay (3, 5 or 10 s) applies to the mode chosen. Keys `1` to `5` pick a mode, `Enter` captures, `Esc` cancels. |
| `Ctrl+Alt+Shift+1` | The previous area again, without tracing it. |
| `Ctrl+Shift+3` | The whole screen under the pointer, pointer included if the preferences say so. |
| `Ctrl+Shift+4` | A window, picked in a grid of every open window, covered ones included. It sits on the wallpaper with a margin, or on transparency, with or without a shadow. Hold `Shift` at the click for transparency and no preset, `Alt` for no shadow, `Ctrl` to only copy it. With a preset for every capture, the window comes alone and the preset gives it its background and shadow. |
| `Ctrl+Alt+Shift+3` | The screen under the pointer after a countdown (5 s by default). A click on the countdown, Esc or the shortcut again cancels it. |
| `Ctrl+Alt+Shift+4` | Content longer than the screen, by scrolling: described below. While it runs, the shortcut again ends it. |
| `Ctrl+Alt+Shift+D` | Not a capture: hides or shows the desktop icons. They also hide while a capture is taken. |
| `Ctrl+Alt+Shift+R` | Records an area: opens the capture bar in Video mode, described below. While recording, it stops and saves. |
| `Ctrl+Alt+Shift+S` | Records the whole screen under the pointer at once, with the format and sound switches of the capture bar's Video mode. Pressed again, it stops and saves. |
| `Ctrl+Alt+Shift+P` | Pauses the recording in progress, or resumes it. |

The editor opens from a thumbnail (its pencil button, `Ctrl+E` while the pointer is over it, or its right-click menu), from `Ctrl+Shift+2`, and from the tray menu on an image file or the clipboard's image. The installer adds "Annotate with KeenShot" to File Explorer's right-click menu on images (under "Show more options"), and a double-click on a `.keenshot` project opens it in the editor. In the editor, each tool has a key: `V` select, `R` rectangle, `F` filled rectangle, `O` ellipse, `E` filled ellipse, `L` line, `N` path, `A` arrow, `T` text, `U` callout, `C` counter, `J` emoji, `D` pencil, `M` highlighter, `G` eraser, `P` redact (pixels, blur, safe blur or black), `H` spotlight, `Z` magnifier, `I` image, `K` crop, `X` cut out, and `B` opens the background panel. Related tools share a toolbar button that keeps the last one picked, and up to four of them can be pinned to the toolbar. An annotation's settings float next to it, and each tool keeps its last settings. Click, `Shift`-click or drag a frame (`Ctrl` with a drawing tool) to select; drag, use the arrow keys (`Shift` for 10 px), the handles, the turning handle (`Shift` for 15° steps), `Ctrl+D` or `Alt`+drag to duplicate, `1` to `6` to resize, `Delete` to remove. `Shift` while drawing makes a perfect shape or holds the angle. The colour is shared by all tools, with your own colours, the six recent ones and an opacity; `Tab` picks a colour from the image and copies its code, and `Shift+Tab` moves the keyboard focus into the buttons. The wheel, `Ctrl` with `+`, `-` or `0` and the zoom menu zoom; `Space` held while dragging moves the view. `Ctrl+Z` and `Ctrl+Shift+Z` undo and redo; `Ctrl+C` copies, `Ctrl+S` saves to the captures folder, `Ctrl+Shift+S` saves elsewhere in a chosen format, `Ctrl+P` prints; the grip in the bottom bar drags the image into another app. **Done** (`Ctrl+Enter`) puts the result back into its thumbnail, or makes it a new capture.

Crop (`K`) frames the whole image with eight handles and optional proportions; drag inside the frame to move it, outside to draw a new one. Its edges snap to the image's long straight edges (`Alt` does the opposite of the checkbox in the bottom bar) and may reach past the image, the added area taking the colour found on the image's border or staying transparent. Cut out (`X`) takes a strip across the image and joins the two sides; drag its edges to widen it, or a handle on a short side to cut the other way, and it always leaves some image on both sides. The size the image will have shows in the bottom bar; `Enter` or **Apply** applies and the mode stays open for another cut, `Esc`, **Cancel**, a click beside the image or another tool leaves it. The same bar turns the image left, flips it, and resizes it in pixels or percent, keeping the proportions or not, with the annotations scaled or flattened into the image. Annotations follow each change; a crop or a cut removes those it goes through and says how many. Each change undoes on its own.

Drop an image file (or a thumbnail) near an edge of the canvas to join it on that side: the canvas grows by its size, a band shows the side before the drop, and the image comes in as an object that moves, resizes and turns, with pink guides when it lines up with the canvas's edges and middle or with another joined image. The button next to Image (`I`) takes a new area capture, the editor stepping aside meanwhile, and joins it below. **Save the project** (`Ctrl+Alt+S`, or the button in the bottom bar) writes a `.keenshot` file that opens again, from **Open a file in the editor** or `keenshot --edit`, with every annotation, joined image and the background still editable; [FORMAT.md](FORMAT.md) describes it.

The background panel (`B`) sets the capture on a background: a gradient, a solid colour, transparency, the Windows wallpaper or pictures of your own (kept as a copy, at most 2560 px wide). It sets the margin, an inset band of the colour found on the capture's edges or of one you choose, the corners, a wide or close shadow and its opacity, a blur or grain on the background, the capture's position, and a format such as 16:9 or 1:1 reached by adding background, never by cropping. **Balance** trims the capture's plain border to the same width on every side. Annotations stay on the capture, and the image that leaves is the canvas, pixel for pixel. A look saves as a named preset, applied again in one click, renamed, updated or deleted; the built-in one always stays. The preferences can apply a preset to every capture, with a different background each time if you like; hold `Shift` while capturing (at the release of an area, at the click on a window or a menu entry) to leave it out. A dressed capture opens in the editor as it was before, wearing its look, which can still change or go.

To aim at a pixel, the preferences add a crosshair (always, or while `Alt` is held) with a loupe that shows the pixel grid, the coordinates and the color; the arrow keys move the pointer by one pixel. Freezing the screen while the area is traced captures an open menu or a hover state. A capture that comes out black is taken again with the compatible method, and a message says so; the method can also be forced (automatic, fast, compatible).

By default each capture is shown in a thumbnail, saved to `Pictures\KeenShot` and copied to the clipboard, image and file together (a bitmap and a PNG that keeps transparency), so it pastes into a document as an image and into File Explorer as a file. Preferences choose which of the three happen, and can also open each capture in the editor or pin it to the screen; they choose the folder, the file name (text and tokens such as date, application or window title, with a live preview), the format (PNG, JPEG, WebP or AVIF, with a quality for the last three), and whether to scale a capture from a 150 % or 200 % screen back to 100 % and add a 1 px border. A name never overwrites a file: a taken one gets ` (2)`. Settings live in `%APPDATA%\app.keenshot\settings.json`.

A thumbnail sits in a corner of the screen under the pointer (bottom right by default), in one of five sizes; up to three stack there, the newest on top. It closes itself after five seconds unless the pointer is over it; the preferences change the delay or keep it open.

- **Hover** shows its buttons: Copy, Save, close, annotate, pin, delete. While the pointer is over it, `Ctrl+C` copies, `Ctrl+S` saves, `Ctrl+W` closes and `Space` opens the image in your default viewer, from any application.
- **Drag** it into a folder, a document or a chat to drop the file there, saved or not. The thumbnail closes after the drop; hold `Alt` or `Ctrl` at the drop to keep it. File Explorer only accepts `Ctrl`: it reads `Alt` as "create a shortcut".
- **Right click** opens its menu: annotate, pin to the screen, rotate, flip, copy, save as, show in File Explorer, move to the Recycle Bin, hide for now, close all.
- `Ctrl+Shift+8` hides or shows the thumbnails, `Ctrl+Shift+9` saves them all, `Ctrl+Shift+0` closes them all, with the message shown at the bottom of the screen, and `Ctrl+Shift+6` reopens the last one closed.

A pin keeps an image above every window, without a frame, until you close it. Pin a capture from its thumbnail (the pin button or its menu), or an image file from the tray menu; it opens in the middle of the screen under the pointer, at its own size or a third of the screen at most, and as many pins as you like can stay open.

- **Drag** it anywhere to move it; the arrow keys move it by one pixel (`Shift` for 10).
- **Its corners**, on hover, resize it keeping its proportions, the opposite corner staying put.
- **The wheel** changes its opacity; `Ctrl` with the wheel, `+` or `-` changes its size in steps of 10 %, shown at the top on hover.
- **Lock** it with the padlock on hover: the pointer then goes through the image, and clicks and the wheel reach the application under it. Only the padlock stays; click it to unlock.
- **Middle click** or `Esc` closes it. **Right click** copies it, saves it to the captures folder, opens it in the editor (the pin closes), locks it, closes it or closes all pins; `Ctrl+C`, `Ctrl+S` and `Ctrl+E` do the same while it has the keyboard.
- `Ctrl+Shift+7` hides or shows every pin; a hidden pin takes no click. The preferences round its corners or not, and add a thin border.

A scrolling capture starts from `Ctrl+Alt+Shift+4`, the tray menu or the Scrolling mode of the capture bar: trace the area to scroll, then **Start** or `Enter`. The rest of the screens dims, the wheel goes through to the application under the area, and every frame is sewn onto the image as its content scrolls, by hand or with **Auto-scroll** (`Enter`), down or to the right. A header or footer that stays put comes out once. A preview beside the area grows with the image and its length shows above it, with a warning past 16,000 px (many applications shrink such an image) and a stop at 32,000 px. The automatic scroll only turns the wheel while the pointer is over the area, and ends the capture when the content stops moving. **Done** or the shortcut again ends it, **Cancel** or `Esc` drops it; the image then follows the after-capture settings.

Recording starts from the Video mode of the capture bar, which `Ctrl+Alt+Shift+R` and the tray menu open directly. Drag an area or click a window; the right of the bar then holds an MP4 | GIF switch, kept for the next time, switches for the microphone (right click to choose one, its level showing live) and the PC's sound, captured as Windows plays it, nothing to install, and for the clicks and the keys typed, the exact width and height, a button for the whole screen and the red Record button, or `Enter`. A GIF is silent: its sound switches grey out. A missing or muted microphone is said under the bar before the start. While recording, the rest of the screens dims (or the area is only framed) and a control bar sits under the area: the time with the stop button, pause and resume, restart and discard (both ask first), and a handle to move it. Neither shows in the video. Each click leaves a ring in the video where it happened, and the keys typed show in a pill along the bottom edge: the combinations only (a modifier stays in sight while it is held) or every key, typed characters running on. To show the keys, KeenShot listens to the keyboard in every application while it records, and keeps nothing anywhere but in the video. The preferences add a countdown, which the bar's delay replaces when one is set, the ring's color, size, outline or fill and animation, the pill's content, place, size and dark or light look, choose 30 or 60 frames per second and a largest size for the MP4 (H.264 and AAC), mono sound and the microphone and the PC's sound on one track or two, and the GIF's frames per second, width, weight optimisation and quality, with the recorded MP4 kept next to it if you like. A recording then follows its own column of the after-capture settings (thumbnail and folder by default); its thumbnail shows its length and weight, and copying it puts the file on the clipboard. A recording cut short by a crash is offered for recovery at the next launch.

The **video retouch** opens a recording from its thumbnail (the button on hover, its right-click menu or `Ctrl+E` over it), a video of the library, any video picked from **Open a file in the editor** in the tray menu, or `keenshot --edit <video>`; the after-capture settings can open it after every recording. Two handles keep a part of the video (arrows move a focused handle by 0.1 s, `Shift` by 1 s; `Space` plays the part kept, which loops). It comes out as an MP4 of high, medium or low quality, at 100, 75, 50 or 25 % of its size, its sound kept, made mono or cut, at 0 to 200 % of its volume, or as a GIF with the GIF settings of the preferences. The weight of the result shows before it is made: that of an MP4 follows the bit rates it is written at, that of a GIF is a rough guess. The result replaces the video, which goes to the Recycle Bin, or is saved next to it; from a thumbnail, it goes back into that thumbnail, or into a new one. Each track of a video with two is mixed into one. MP4, MOV, WMV, AVI, MKV and WebM open; the preview plays what the web view reads, and the retouch works without it on the others.

The tray menu opens the history and the library.

- **History** is a band at the top of the screen; the rest of the screen stays usable. It shows the captures of the last week, newest on the left, filtered by kind. **Restore** (`Enter`) brings one back as a thumbnail, as if it had just been taken, even when its file was deleted; the band stays open. Double click annotates it, `Space` opens it in your default viewer, `Ctrl+C` copies it, `Delete` removes it, and its right-click menu annotates, pins or removes it. KeenShot keeps a private copy of each capture (PNG) and recording (MP4 or GIF) in `%APPDATA%\app.keenshot\history`, apart from the captures folder. The preferences keep the history from one day to one month, or turn it off, and clear it after a confirmation; saved files are never touched.
- **Library** is a window over the captures folder (its top level only): filters by kind, search, sort by date, name or size, a grid or a list, and the chosen file's dimensions, size and date. Its actions copy the image and the file, open it in the editor, pin it, convert a copy to another format next to it, show it in File Explorer, or move it to the Recycle Bin; a file also drags out like a thumbnail. Arrows move the selection, `Space` or a double click shows it large, `Enter` opens it in the editor, `Ctrl+C` copies it, `Delete` sends it to the Recycle Bin.

The preferences have nine pages: General (start with Windows, tray icon and its left click, theme, language, reduce transparency, desktop icons, update check), Shortcuts (every action, searchable), After capture, Thumbnail, Captures, Recording (control bar, countdown, dimming, clicks, keys, video, sound, GIF), Editor (pencil smoothing, the background panel, starting tools, pinned tools, pins), Files and history, About. Each change applies at once, in every open window, and is kept.

Four environment variables help when checking a change in a development build:

- `KEENSHOT_DEV_OPEN=preferences,select,wait,window` opens surfaces and starts capture modes at launch, in that order: `overlay` dims the screens for three seconds, `select` opens a selection and leaves it open, `bar` opens the capture bar, `editor` opens a selection whose capture goes to the editor, `clipboard` opens the clipboard's image in the editor, `menu` opens the tray menu, `record` opens the capture bar in Video mode, `recordscreen` records the screen under the pointer, `stop` stops the recording, `scroll` opens the selection of a scrolling capture, `done` ends the one in progress, `history`, `library` and `welcome` (the first launch) open them, `wait` pauses five seconds, and `fullscreen`, `previous`, `window`, `timer` or `icons` starts that mode.
- `KEENSHOT_DEV_CAPTURABLE=1` lets screenshot tools see KeenShot's windows, which are otherwise hidden from captures, but for the moments described above.
- `KEENSHOT_DEV_SAVE=<folder>` also writes each capture to `capture.png` in that folder. Each capture and each thumbnail action is printed to stderr.
- `KEENSHOT_DEV_MIC_STOP=<seconds>` makes the microphone fail that long after it starts, as an unplugged one does.

All four are ignored by release builds.

### Link commands

A script or another tool starts KeenShot's features with a `keenshot://<command>?<parameter>=<value>&…` link, for example `start keenshot://area?x=0^&y=0^&width=800^&height=600^&action=copy` in a Command Prompt, or `Start-Process "keenshot://fullscreen?screen=2"` in PowerShell. KeenShot registers the scheme for the current user at each launch, and starts if it is not running. Link commands are off until you turn on "Allow link commands" (Preferences, Files and history): any web page can open a `keenshot://` link, and a capture copied without asking could be pasted back to it. A command that is off, unknown or invalid does nothing and shows a message; nothing is sent back to the caller.

| Command | Parameters | What it does |
|---|---|---|
| `bar` | `screen`, `x`, `y`, `width`, `height` | Opens the capture bar, on that area if given |
| `area` | `screen`, `x`, `y`, `width`, `height`, `action` | Captures the area at once if given, or opens the selection |
| `previous` | `action` | Captures the previous area again |
| `fullscreen` | `screen`, `cursor`, `action` | Captures a whole screen |
| `window` | `action` | Opens the window picker |
| `timer` | `screen`, `x`, `y`, `width`, `height`, `seconds` (1 to 99), `cursor`, `action` | Counts down, then captures the screen or the area |
| `record` | `screen`, `x`, `y`, `width`, `height` | Opens the capture bar in Video mode, on that area if given |
| `scrolling` | `screen`, `x`, `y`, `width`, `height`, `start`, `autoscroll`, `action` | Opens the selection of a scrolling capture, on that area if given. `start=true` starts it at once, on the whole screen without an area; `autoscroll=true` also starts the automatic scroll |
| `pin` | `file` | Pins an image file, or asks for one |
| `edit` | `file` | Opens an image, a project or a video, or asks for one |
| `clipboard` | | Opens the clipboard's image in the editor |
| `thumbnail` | `file` (required) | Adds a thumbnail for a PNG or JPEG image, or a video |
| `history` | | Opens the history |
| `reopen` | | Brings back the last thumbnail closed |
| `icons` | `show` | Shows or hides the desktop icons; without `show`, switches them |
| `preferences` | `page`: `general`, `shortcuts`, `after`, `thumb`, `captures`, `recording`, `editor`, `files`, `about` | Opens the preferences on that page |

- `x`, `y`, `width` and `height` are physical pixels from the top-left corner of the screen, and go together. An area that leaves the screen is invalid.
- `screen` is `1` for the main screen, then `2`, `3`… for the others. Without it, the screen under the pointer.
- `action` is `copy`, `save`, `annotate` (opens the editor) or `pin`. Without it, the capture does what the "After capture" preferences say.
- `cursor`, `show`, `start` and `autoscroll` take `true` or `false`; `cursor` defaults to the preference.
- `file` is a whole path on a drive of this PC, such as `D:\Captures\shot.png`; a network path (`\\server\share\…`) is refused. Encode it as in any URL: a space is `%20`, a `+` is `%2B`.

**No icon after launch?** KeenShot starts without a window. Windows 11 files every new tray icon under its hidden icons; if that menu is turned off, the icon is not reachable at all. Turn KeenShot on in Settings > Personalization > Taskbar > Other system tray icons.

## Privacy

KeenShot has no account, no key, no telemetry and no automatic error report. Its only network request is the update check: a minute after launch, then once a day, it asks GitHub for the latest published release through the `curl.exe` that ships with Windows, and shows a message when a newer version is out. **Preferences › General › Updates** turns it off; **Preferences › About › Check now** asks at once. KeenShot also turns off the component updates of the WebView2 runtime that draws its windows. On a PC signed in to a Microsoft account, the WebView2 runtime itself was seen connecting to Microsoft servers at launch; that connection belongs to the runtime, not to KeenShot, which sends nothing through it. KeenShot has no setting that turns it off; only the update check above comes from KeenShot.

## License

MIT. See [LICENSE](LICENSE).
