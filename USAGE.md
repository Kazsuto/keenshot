# KeenShot user guide

Everything KeenShot does, by feature. For installation and a first capture, see the [README](README.md).

- [Capture](#capture)
- [After a capture](#after-a-capture)
- [Thumbnails](#thumbnails)
- [Editor](#editor)
- [Pins](#pins)
- [Scrolling capture](#scrolling-capture)
- [Recording](#recording)
- [Video retouch](#video-retouch)
- [History and library](#history-and-library)
- [Preferences](#preferences)
- [Link commands](#link-commands)
- [Troubleshooting](#troubleshooting)

## Capture

KeenShot has no main window: it lives in the notification area. Left click on its icon starts an area capture (the preferences can make it capture to the editor, open the menu or do nothing); right click opens the menu with every capture mode and the preferences. Only one KeenShot runs at a time: launching it again opens the preferences.

Factory shortcuts work from any application. The preferences change each one, turn it off, and name the action that already uses a combination.

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+1` | Area. Drag, release to capture. `Esc` or the shortcut again cancels; hold `Ctrl` at the release to only copy. |
| `Ctrl+Shift+2` | Area, straight into the editor. Nothing is copied or saved until the image leaves the editor. |
| `Ctrl+Shift+3` | The screen under the pointer, pointer included if the preferences say so. |
| `Ctrl+Shift+4` | A window, picked in a grid of every open window, covered ones included. |
| `Ctrl+Shift+5` | The capture bar (below). |
| `Ctrl+Alt+Shift+1` | The previous area again. |
| `Ctrl+Alt+Shift+3` | The screen under the pointer after a countdown (5 s by default). A click on it, `Esc` or the shortcut cancels. |
| `Ctrl+Alt+Shift+4` | [Scrolling capture](#scrolling-capture). The shortcut again ends it. |
| `Ctrl+Alt+Shift+R` | [Record](#recording) an area or a window. While recording, stops and saves. |
| `Ctrl+Alt+Shift+S` | Record the screen under the pointer at once. Pressed again, stops and saves. |
| `Ctrl+Alt+Shift+P` | Pause or resume the recording. |
| `Ctrl+Alt+Shift+D` | Hide or show the desktop icons. They also hide while a capture is taken. |

**Capture bar.** It opens on the crosshair: drag an area, then adjust it with eight handles, an exact width and height, or a locked aspect ratio. Modes: Window lights up the window under the pointer, Screen the screen, and a click captures it; Video sets up a recording. A delay of 3, 5 or 10 s applies to the chosen mode. Keys `1` to `5` pick a mode, `Enter` captures, `Esc` cancels.

**Window captures** sit on the wallpaper with a margin, or on transparency, with or without a shadow. At the click, hold `Shift` for transparency and no preset, `Alt` for no shadow, `Ctrl` to only copy.

**Precision.** The preferences add a crosshair (always, or while `Alt` is held) with a loupe showing the pixel grid, coordinates and colour; the arrow keys move the pointer by one pixel. Freezing the screen while tracing captures an open menu or a hover state.

KeenShot's own windows never appear in a capture, a recording or a scrolling capture. Exception: an area, full screen, previous area or timed capture lets KeenShot's menu and application windows on that screen in.

## After a capture

By default each capture is shown in a thumbnail, saved to `Pictures\KeenShot`, and copied as both image and file (a bitmap and a PNG that keeps transparency): it pastes as an image in a document and as a file in File Explorer.

The preferences choose:

- which of these happen, and whether to also open the editor or pin the capture;
- the folder and the file name (text and tokens such as date, application or window title, with a live preview); a name never overwrites a file, a taken one gets ` (2)`;
- the format: PNG, JPEG, WebP or AVIF, with a quality for the last three;
- scaling a capture from a 150 % or 200 % screen back to 100 %, and a 1 px border.

Recordings follow their own column of these settings (thumbnail and folder by default).

## Thumbnails

A thumbnail sits in a corner of the screen under the pointer (bottom right by default), in one of five sizes. Up to three stack, the newest on top. It closes after five seconds unless the pointer is over it; the preferences change the delay or keep it open.

- **Hover** shows Copy, Save, close, annotate, pin and delete. While the pointer is over it: `Ctrl+C` copies, `Ctrl+S` saves, `Ctrl+W` closes, `Ctrl+E` opens the editor, `Space` opens the default viewer.
- **Drag** it into a folder, a document or a chat to drop the file. It then closes; hold `Ctrl` at the drop to keep it (or `Alt`, except in File Explorer, which reads `Alt` as "create a shortcut").
- **Right click** to annotate, pin, rotate, flip, copy, save as, show in File Explorer, move to the Recycle Bin, hide for now, or close all.
- `Ctrl+Shift+8` hides or shows the thumbnails, `Ctrl+Shift+9` saves them all, `Ctrl+Shift+0` closes them all, `Ctrl+Shift+6` reopens the last one closed.

A recording's thumbnail shows its length and weight; copying it puts the file on the clipboard.

## Editor

Opens from a thumbnail (pencil button, `Ctrl+E` or its menu), from `Ctrl+Shift+2`, from the tray menu (an image file or the clipboard's image), from File Explorer's right-click menu on images ("Annotate with KeenShot", under "Show more options"), by double-clicking a `.keenshot` project, or with `keenshot --edit <file>`.

| Key | Tool | Key | Tool |
| --- | --- | --- | --- |
| `V` | Select | `C` | Counter |
| `R` / `F` | Rectangle / filled | `J` | Emoji |
| `O` / `E` | Ellipse / filled | `D` | Pencil |
| `L` | Line | `M` | Highlighter |
| `N` | Path | `G` | Eraser |
| `A` | Arrow | `P` | Redact: pixels, blur, safe blur or black |
| `T` | Text | `H` | Spotlight |
| `U` | Callout | `Z` | Magnifier |
| `I` | Image | `K` | Crop |
| `B` | Background panel | `X` | Cut out |

**Annotations.** Related tools share a toolbar button that keeps the last one picked; up to four can be pinned to the toolbar. Settings float next to the annotation, and each tool keeps its last ones. Click, `Shift`-click or drag a frame to select (`Ctrl` with a drawing tool). Move with drag or arrows (`Shift` for 10 px), turn with the handle (`Shift` for 15° steps), duplicate with `Ctrl+D` or `Alt`+drag, resize with `1` to `6`, delete with `Delete`. `Shift` while drawing makes a perfect shape or holds the angle.

**Colour** is shared by all tools, with your own colours, six recent ones and an opacity. `Tab` picks a colour from the image and copies its code; `Shift+Tab` moves the focus into the buttons.

**View and files.** Wheel, `Ctrl` with `+`, `-` or `0`, or the zoom menu to zoom; hold `Space` and drag to pan. `Ctrl+Z` / `Ctrl+Shift+Z` undo and redo. `Ctrl+C` copies, `Ctrl+S` saves to the captures folder, `Ctrl+Shift+S` saves elsewhere in a chosen format, `Ctrl+P` prints. The grip in the bottom bar drags the image into another app. **Done** (`Ctrl+Enter`) puts the result back into its thumbnail, or makes a new capture.

**Crop (`K`)** frames the image with eight handles and optional proportions. Edges snap to the image's long straight edges (`Alt` inverts the checkbox) and may reach past the image, filling with the border colour or transparency.

**Cut out (`X`)** removes a strip across the image and joins the two sides; drag a handle on a short side to cut the other way.

The bottom bar shows the resulting size; `Enter` or **Apply** applies and keeps the mode open, `Esc` or **Cancel** leaves it. The same bar rotates, flips and resizes (pixels or percent, proportional or not, annotations scaled or flattened). A crop or cut removes the annotations it crosses and says how many. Each change undoes on its own.

**Joining images.** Drop an image file or a thumbnail near an edge of the canvas to join it on that side; it stays a movable, resizable object with alignment guides. The button next to Image takes a new area capture and joins it below.

**Projects.** **Save the project** (`Ctrl+Alt+S`) writes a `.keenshot` file that reopens with every annotation, joined image and background still editable. [FORMAT.md](FORMAT.md) describes it.

**Background (`B`).** Sets the capture on a gradient, a solid colour, transparency, the Windows wallpaper or your own pictures (kept as a copy, at most 2560 px wide). Adjust margin, inset band, corners, shadow, blur or grain, position, and a format such as 16:9 or 1:1 reached by adding background, never by cropping. **Balance** trims the capture's plain border evenly. Save a look as a named preset. The preferences can apply a preset to every capture; hold `Shift` while capturing to skip it.

## Pins

A pin keeps an image above every window, without a frame, until you close it. Pin a capture from its thumbnail, or an image file from the tray menu. It opens at its own size, or a third of the screen at most.

- **Drag** to move; arrows move by 1 px (`Shift` for 10).
- **Corners** (on hover) resize it proportionally.
- **Wheel** changes its opacity; `Ctrl`+wheel, `+` or `-` changes its size by 10 %.
- **Padlock** (on hover) lets clicks and the wheel through to the app below. Click it again to unlock.
- **Middle click** or `Esc` closes it. **Right click** copies, saves, opens in the editor, locks or closes; `Ctrl+C`, `Ctrl+S` and `Ctrl+E` do the same.
- `Ctrl+Shift+7` hides or shows every pin. The preferences round the corners and add a thin border.

## Scrolling capture

Content longer than the screen. Start it from `Ctrl+Alt+Shift+4`, the tray menu or the capture bar's Scrolling mode.

1. Trace the area to scroll, then **Start** or `Enter`.
2. Scroll by hand, or press **Auto-scroll** (`Enter`). Down or to the right; a fixed header or footer appears once.
3. **Done** or the shortcut again ends it; **Cancel** or `Esc` drops it.

A preview grows beside the area. KeenShot warns past 16,000 px (many apps shrink such images) and stops at 32,000 px. Auto-scroll only turns the wheel while the pointer is over the area, and stops when the content stops moving.

## Recording

Open the capture bar in Video mode (`Ctrl+Alt+Shift+R` or the tray menu), then drag an area or click a window. The bar offers:

- MP4 or GIF (a GIF is silent);
- the microphone (right click to choose one; its level shows live) and the PC's sound, nothing to install;
- clicks and keys typed;
- exact size, a whole-screen button, and **Record** (`Enter`).

While recording, a control bar under the area shows the time, stop, pause, restart and discard. Neither it nor the dimming appears in the video. Each click leaves a ring; keys typed show in a pill along the bottom edge (combinations only, or every key). To show keys, KeenShot listens to the keyboard in every app while recording, and keeps nothing outside the video.

The preferences set the countdown, the ring and the pill's look, 30 or 60 fps, a maximum size for the MP4 (H.264 and AAC), mono sound, one or two audio tracks, and the GIF's frame rate, width and quality (optionally keeping the MP4 next to it). A recording cut short by a crash is offered for recovery at the next launch.

## Video retouch

Opens a recording from its thumbnail (`Ctrl+E` or its menu), a video from the library, any video from **Open a file in the editor** in the tray menu, or `keenshot --edit <video>`.

- Two handles keep part of the video; arrows move a handle by 0.1 s (`Shift`: 1 s), `Space` plays the kept part in a loop.
- Output: MP4 at high, medium or low quality and 100, 75, 50 or 25 % size, with the sound kept, made mono or cut, at 0 to 200 % volume; or a GIF with the GIF preferences.
- The expected weight shows before export. The result replaces the video (the original goes to the Recycle Bin) or is saved next to it.

Opens MP4, MOV, WMV, AVI, MKV and WebM. Two audio tracks are mixed into one.

## History and library

Both open from the tray menu.

**History** is a band at the top of the screen with the captures of the last week, filterable by kind. **Restore** (`Enter`) brings one back as a thumbnail, even if its file was deleted. Double click annotates, `Space` previews, `Ctrl+C` copies, `Delete` removes. KeenShot keeps a private copy of each capture and recording in `%APPDATA%\app.keenshot\history`. The preferences keep it from one day to one month, turn it off, or clear it; saved files are never touched.

**Library** is a window over the captures folder (top level only): filter, search, sort by date, name or size, grid or list. Copy, edit, pin, convert a copy to another format, show in File Explorer, or move to the Recycle Bin; files drag out like thumbnails. `Space` previews, `Enter` opens in the editor, `Delete` sends to the Recycle Bin.

## Preferences

Nine pages: General, Shortcuts, After capture, Thumbnail, Captures, Recording, Editor, Files and history, About. Changes apply at once in every open window. Settings live in `%APPDATA%\app.keenshot\settings.json`.

## Link commands

Scripts and other tools start KeenShot's features with `keenshot://<command>?<parameter>=<value>&…` links. KeenShot registers the scheme for the current user at each launch and starts if needed.

Link commands are **off** until you turn on **Allow link commands** (Preferences › Files and history): any web page can open a `keenshot://` link. A command that is off, unknown or invalid does nothing and shows a message; nothing is sent back to the caller.

```powershell
Start-Process "keenshot://fullscreen?screen=2"
```

```bat
start keenshot://area?x=0^&y=0^&width=800^&height=600^&action=copy
```

| Command | Parameters | What it does |
|---|---|---|
| `bar` | `screen`, `x`, `y`, `width`, `height` | Opens the capture bar, on that area if given |
| `area` | `screen`, `x`, `y`, `width`, `height`, `action` | Captures the area at once if given, or opens the selection |
| `previous` | `action` | Captures the previous area again |
| `fullscreen` | `screen`, `cursor`, `action` | Captures a whole screen |
| `window` | `action` | Opens the window picker |
| `timer` | `screen`, `x`, `y`, `width`, `height`, `seconds` (1 to 99), `cursor`, `action` | Counts down, then captures the screen or the area |
| `record` | `screen`, `x`, `y`, `width`, `height` | Opens the capture bar in Video mode, on that area if given |
| `scrolling` | `screen`, `x`, `y`, `width`, `height`, `start`, `autoscroll`, `action` | Opens a scrolling capture, on that area if given. `start=true` starts it at once (whole screen without an area); `autoscroll=true` also starts auto-scroll |
| `pin` | `file` | Pins an image file, or asks for one |
| `edit` | `file` | Opens an image, a project or a video, or asks for one |
| `clipboard` | | Opens the clipboard's image in the editor |
| `thumbnail` | `file` (required) | Adds a thumbnail for a PNG or JPEG image, or a video |
| `history` | | Opens the history |
| `reopen` | | Brings back the last thumbnail closed |
| `icons` | `show` | Shows or hides the desktop icons; without `show`, switches them |
| `preferences` | `page`: `general`, `shortcuts`, `after`, `thumb`, `captures`, `recording`, `editor`, `files`, `about` | Opens the preferences on that page |

- `x`, `y`, `width`, `height`: physical pixels from the screen's top-left corner, all four together. An area that leaves the screen is invalid.
- `screen`: `1` for the main screen, then `2`, `3`… Default: the screen under the pointer.
- `action`: `copy`, `save`, `annotate` or `pin`. Default: the "After capture" preferences.
- `cursor`, `show`, `start`, `autoscroll`: `true` or `false`. `cursor` defaults to the preference.
- `file`: a full path on a local drive, URL-encoded (space `%20`, `+` `%2B`). Network paths (`\\server\share\…`) are refused.

## Troubleshooting

- **No tray icon.** Windows 11 hides new tray icons. Turn KeenShot on in Settings › Personalization › Taskbar › Other system tray icons.
- **`Print Screen` does not start KeenShot.** Windows or another app keeps the key; the first-launch window says how to free it, or pick another shortcut in the preferences.
- **A black capture.** KeenShot retakes it with the compatible method and says so. The method can be forced in the preferences (automatic, fast, compatible).
