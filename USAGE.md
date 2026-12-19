# KeenShot user guide

Everything KeenShot does, by feature. For installation and a first capture, see the [README](README.md).

- [Capture](#capture)
- [Text capture](#text-capture)
- [After a capture](#after-a-capture)
- [Thumbnails](#thumbnails)
- [Editor](#editor)
- [Pins](#pins)
- [Scrolling capture](#scrolling-capture)
- [Recording](#recording)
- [Video retouch](#video-retouch)
- [History and library](#history-and-library)
- [Preferences](#preferences)
- [Updates](#updates)
- [Link commands](#link-commands)
- [AI agents and keenshot-cli](#ai-agents-and-keenshot-cli)
  - [MCP server](#mcp-server)
  - [Sensitive information](#sensitive-information)
  - [Connect an agent](#connect-an-agent)
  - [Feedback with any agent or chat](#feedback-with-any-agent-or-chat)
  - [Privacy](#privacy)
- [Microsoft Store version](#microsoft-store-version)
- [Troubleshooting](#troubleshooting)

## Capture

KeenShot has no main window: it lives in the notification area. Left click on its icon starts an area capture (the preferences can make it capture to the editor, open the menu or do nothing); right click opens the menu with every capture mode and the preferences. Only one KeenShot runs at a time: launching it again opens the preferences, or the control bar during a recording.

Factory shortcuts work from any application. The preferences change each one, turn it off by erasing its keys, and name the action that already uses a combination.

| Shortcut | Action |
| --- | --- |
| `Ctrl+Shift+1` | Area. Drag, release to capture. `Esc` or the shortcut again cancels; hold `Ctrl` at the release to only copy. |
| `Ctrl+Shift+2` | Area, straight into the editor. Nothing is copied or saved until the image leaves the editor. |
| `Ctrl+Shift+3` | The screen under the pointer, pointer included if the preferences say so. |
| `Ctrl+Shift+4` | A window, picked in a grid of every open window, covered ones included. |
| `Ctrl+Shift+5` | The capture bar (below). |
| `Ctrl+Alt+T` | Area to text: drag an area, its [text](#text-capture) is copied. |
| `Ctrl+Alt+R` | [Record](#recording) an area or a window. While recording, stops and saves. |
| `Ctrl+Alt+F` | Record the screen under the pointer at once. Pressed again, stops and saves. |
| `Ctrl+Alt+P` | Pause or resume the recording. |
| `Ctrl+Alt+H` | Open the [history](#history-and-library). |
| `Ctrl+Alt+D` | Hide or show the desktop icons. They also hide while a capture is taken. |

`Ctrl+Alt` comes with letters only: Windows reads it as `AltGr`, which types `#`, `@` or `{` on a digit of many keyboards.

More actions have no keys until you give them some in the preferences: the previous area again; the screen after a countdown (5 s by default, a click on it or `Esc` cancels); [scrolling capture](#scrolling-capture); Area then copy, Area then save, Area then pin, each opening the area selection, the capture only doing that. Shortcuts still on the three-modifier keys of version 0.1 move to these at the first launch of 0.2.

**Capture bar.** It opens on the crosshair: drag an area, then adjust it with eight handles, an exact width and height, or a locked aspect ratio. Modes: Window lights up the window under the pointer, Screen the screen, and a click captures it; OCR copies the [text](#text-capture) of the area instead of the image; Video, last, sets up a recording, its format and sounds opening beside it. A delay of 3, 5 or 10 s, set between the modes, applies to the chosen one. Keys `1` to `6` pick a mode, `Enter` captures, `Esc` cancels.

**Window captures** sit on the wallpaper with a margin, or on transparency, with or without a shadow. At the click, hold `Shift` for transparency and no preset, `Alt` for no shadow, `Ctrl` to only copy.

**Precision.** The preferences add a crosshair (always, or while `Alt` is held) with a loupe showing the pixel grid, coordinates and colour; the arrow keys move the pointer by one pixel. Freezing the screen while tracing captures an open menu or a hover state.

KeenShot's own windows never appear in a capture, a recording or a scrolling capture. Exception: an area, full screen, previous area or timed capture lets KeenShot's menu and application windows on that screen in, unless a recording or a scrolling capture is running.

## Text capture

KeenShot copies the text a capture holds instead of the image: from `Ctrl+Alt+T`, **Capture text** in the tray menu, the capture bar's **OCR** mode, or `action=text` in a [link](#link-commands). It also reads the text of a capture already taken: **Copy text** in the right-click menu of a thumbnail or a pin.

- Windows reads the text, on this PC, in the OCR languages installed in Windows (Settings › Time & language › Language & region). The preferences (Captures › Text) pick one, or let Windows use your profile's languages. Without any, a message opens those settings.
- A QR code is read first: its content is copied.
- When the text holds a single web address, the message names its host and offers to open it in your browser.
- Lines keep their breaks; the preferences can join them with spaces instead. `Shift` held at the capture does the other, for that capture (it no longer means "without the preset" there).
- Nothing is saved: no thumbnail, no file, no history entry. A very long scrolling capture can take a few seconds to read.

## After a capture

By default each capture is shown in a thumbnail, saved to `Pictures\KeenShot`, and copied as both image and file (a bitmap and a PNG that keeps transparency): it pastes as an image in a document and as a file in File Explorer.

The preferences choose:

- which of these happen, and whether to also open the editor or pin the capture;
- the folder and the file name (text and tokens such as date, application or window title, with a live preview); a name never overwrites a file, a taken one gets ` (2)`. KeenShot's private data and temporary folders are reserved. If you previously chose one, choose another folder in Files and history before saving;
- the format: PNG, JPEG, WebP or AVIF, with a quality for the last three;
- scaling a capture from a 150 % or 200 % screen back to 100 %, and a 1 px border.

Recordings follow their own column of these settings (thumbnail and folder by default).

## Thumbnails

A thumbnail sits in a corner of the screen under the pointer (bottom right by default), in one of five sizes. Up to three stack, the newest on top. It closes after five seconds unless the pointer is over it; the preferences change the delay or keep it open.

- **Hover** leads to the next step: **Annotate** (**Retouch** for a video). Next to it, **Save** while the capture is not saved yet, or **Copy** once it is saved but not copied; once saved, a corner button shows it in File Explorer. Close, pin and delete sit in the other corners. While the pointer is over it: `Ctrl+C` copies, `Ctrl+S` saves, `Ctrl+W` closes, `Ctrl+E` opens the editor, `Space` opens the default viewer.
- **Drag** it into a folder, a document or a chat to drop the file. It then closes; hold `Ctrl` at the drop to keep it (or `Alt`, except in File Explorer, which reads `Alt` as "create a shortcut").
- **Right click** to annotate, pin, rotate, flip, copy, copy its text, save as, copy its path (saving it first if needed), show in File Explorer, move to the Recycle Bin, hide for now, or close all.
- `Ctrl+Shift+0` closes them all, `Ctrl+Shift+6` reopens the last one closed.

To never show a thumbnail, untick **Show the thumbnail** in Preferences › After capture, for images, recordings or both; the Thumbnail page says which and links there.

A recording's thumbnail shows its length and weight; copying it puts the file on the clipboard.

## Editor

Opens from a thumbnail (pencil button, `Ctrl+E` or its menu), from `Ctrl+Shift+2`, from the tray menu (an image file, the clipboard's image, or **New editor**), from File Explorer's right-click menu on images ("Annotate with KeenShot", under "Show more options"; not in the [Store version](#microsoft-store-version)), by double-clicking a `.keenshot` project, or with `keenshot --edit <file>` (with the standalone installer and its folder on your `Path`).

A file on a network share (`\\server\share\…`, or a drive letter mapped to one), named on the command line, copied in File Explorer for **Paste into the editor**, or given to a link, is refused with a message, without reaching the share: Windows could send your identity to its server. Open it with **Open a file in the editor**, whose dialog takes any file.

**New editor** in the tray menu opens an empty window. Drop one local image, `.keenshot` project or video from File Explorer to replace it with the image editor or video retouch window. The drop zone rejects folders, multiple files, unsupported formats and paths through links or junctions. It refuses network shares without reading the file. **Open…** lets you pick a file. **Paste** opens the clipboard's image and tells you if there is none.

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
| `Q` | Feedback | `W` | Measure |
| `Y` | Text selection | | |

These are the factory letters. **Preferences › Shortcuts › Editor** changes them: click a tool's letter, then press a letter from A to Z; one another tool has is refused, with that tool's name, and `Esc` gives up. Open editors take the new letter at once, and the tooltips show it.

**Annotations.** Related tools share a toolbar button that keeps the last one picked; up to four can stay always visible in the toolbar. Settings float next to the annotation, and each tool keeps its last ones. Click, `Shift`-click or drag a frame to select (`Ctrl` with a drawing tool). Move with drag or arrows (`Shift` for 10 px), turn with the handle (`Shift` for 15° steps), duplicate with `Ctrl+D` or `Alt`+drag, resize with `1` to `6`, delete with `Delete`. A dragged annotation, or a side, corner or line end being dragged, snaps to the canvas's edges and middle and to those of the other annotations, a pink guide showing the line met; hold `Alt` once the drag has started to place it freely. Change the stacking order from the selection's bar: **Bring forward** (`Ctrl+]`), **Send backward** (`Ctrl+[`), **Bring to front** (`Ctrl+Shift+]`) and **Send to back** (`Ctrl+Shift+[`), by the key's place on the keyboard (`$` and `^` on AZERTY). An annotation moves within its layer only: added images and masks stay under the other annotations, counters and notes above them, and a counter or a note takes the number of its new rank. With a selection, `Ctrl+C` copies the annotations and `Ctrl+X` cuts them; `Ctrl+V` pastes them, slightly offset, in this editor or another one, as long as nothing else was copied since and KeenShot did not quit: the copy is held in memory, never written to disk. `Shift` while drawing makes a perfect shape or holds the angle.

**Measure (`W`)** draws a line with a tick at each end and its length on a pill in the middle, in pixels of the image (`128 px`), whatever the zoom or the screen. It shares the Arrow and Line button. Its ends snap to the edges found in the image, as crop edges do, the crop's **Snap to edges** checkbox applying (`Alt` inverts it). `Shift` holds it level or upright. It is an annotation like the others: it moves, takes a colour and a thickness, and stays in the image.

**Spotlight (`H`)** darkens the image outside the areas you draw, together: one veil, one darkness for all of them. Its settings make each area a rectangle or an ellipse, and the tool keeps the last shape picked for the next one.

**Highlighter (`M`)** follows the text of the image: press on a word and drag to another, and each line between them gets its band, the height of the line; a click highlights one word. Away from text, it draws a straight horizontal band. It reads the text with the OCR languages installed in Windows, as **Copy text** does.

**Text selection (`Y`)** reads the text as the highlighter does. Drag over it to select the words from the first to the last one reached, in reading order, shown in translucent blue; a click takes one word, a click away from the text clears the selection. `Ctrl+A` selects all the text and `Ctrl+C` copies it, a line of text per line of the image; without a selection, `Ctrl+C` copies the image. Changing the image pixels or a mask clears the selection. The selection is never part of the image.

**Hide sensitive information (`Ctrl+Shift+R`)**, the shield button right after the Redact tool's menu, reads the image's text with the same OCR and puts a mask on each sensitive value it finds: email addresses, card numbers, API keys and tokens, IBANs, IP addresses, phone numbers, the kinds turned on in Preferences › AI agents › **Sensitive information**. The masks are ordinary ones, in the redaction style last picked (pixels, blur, safe blur or black): move, resize or delete each one, and one `Ctrl+Z` takes them all away. The status line says how many values it hid, that it found nothing, or that no kind is turned on. Pressed again, it adds no second mask where one it laid is still in place, neither moved nor resized. Without an OCR language in Windows it says so and hides nothing. What the OCR cannot read stays visible: look over the image before you share it.

**Feedback (`Q`)** marks what an agent or a colleague should change. A click marks a point, a drag an area; each mark gets a numbered disc and a note: `Enter` keeps it, `Shift+Enter` goes to the next line, `Esc` leaves it (an empty note goes away). The Feedback list beside the image numbers the notes in order: a click shows a note on the image, the pencil edits it, the bin deletes it, and the numbers stay continuous. Editing a note closes the tilted preview so you can type on the flat image. The tilt still applies on export. The note's text is not drawn on the image. Notes stay in a saved project.

**Copy for the agent (n)**, at the bottom of the Feedback list, puts on the clipboard a text to paste into any AI agent or chat: the paths of the annotated image and of the original one, the application and window the capture came from, then one line per note with its number, its point or area in pixels of the image, its text and the text read there, and a short instruction to answer note by note. Both images leave at the image's own size, without the background, so the positions match them. They come from the image as masked: a magnifier reads the masked image there, the original keeps its added pictures and masks, and the text under each note is read on it, so nothing blurred, pixelated or blacked out leaves. Each sending is kept in `%APPDATA%\app.keenshot\feedback\<id>\` (`annotated.png`, `original.png`, `feedback.json`, `feedback.md`, the copied text); sending again from the same editor increments `rev` while the feedback is available. After expiry or deletion, a new ID prevents an old reply from reaching a renumbered note. `feedback.json` holds the fields of an entry of [`feedback list`](#ai-agents-and-keenshot-cli), plus `created` (UTC), with the two images named relative to the folder; `feedback.md` says the same in the interface's language. The editor's project is kept apart, in `feedback-projects\<id>.keenshot`, because its image is not masked. Resending expired feedback starts a new conversation without the previous comparison images. Feedback stays as long as the history, at least seven days, and **Clear history** (Preferences › Files and history) removes it. [Feedback with any agent or chat](#feedback-with-any-agent-or-chat) says how each kind of agent takes it, a web chat included.

**Replies.** An agent connected to KeenShot (below) answers each note by its number: done, or still open with the reason, in one sentence that shows under the note. It never changes your text. An editor open on that feedback shows the reply within a second; with none open, a message says an agent answered, and **Open** reopens the feedback in an editor. Reopening a saved project whose feedback is still kept shows the replies too. The filter above the list shows the **Open** notes, the **Done** ones or **All**, with their numbers. The check beside a note marks it done yourself, the arrow opens it again; once the feedback was sent, its files follow, for the agent.

**Before and after.** Once it fixed a note, an agent can capture the same place and join that capture to its reply. The note then shows two small images, the place before (cut from your image around the note) and the agent's capture after; a click shows them side by side, large, where **Mark as done** validates the note and **Open again** sends it back to the agent. `Esc` or a click beside them closes the view.

**Send to the agent (n).** While an agent waits for your feedback (`wait_feedback`, or `keenshot-cli feedback wait`), the button reads **Send to the agent** and gives it the open notes and the annotated image straight away, without touching the clipboard. It goes to the agents waiting when you click, and the status line says how many got it; an agent that starts waiting while it is being prepared gets nothing, and neither does any agent once you turn agents off. An agent that stops waiting turns the button back into **Copy for the agent**; if none waits any more when you click, or the button read **Copy for the agent** when you clicked, the text is copied as usual, and the status line says which happened.

**Text and callouts** are written in bold, italic, underlined or struck through, aligned left, centred or right, the whole block at once: from their settings, or with `Ctrl+B`, `Ctrl+I` and `Ctrl+U` while typing. The **Font** menu picks a typeface that comes with Windows 11: Segoe UI, Arial, Georgia, Times New Roman, Consolas, Segoe Print, Ink Free, Comic Sans MS or Impact (the Mono styles keep their own). The handles on the left and right sides give the block a width: its lines then wrap at the spaces, or inside a word too long for it. A callout's tail leaves the side that faces the point it aims at, on any of the four sides.

**Emoji (`J`)** opens a picker: the emojis used last, a search field, then four categories. Type a word in the app's language (`rocket`, `fusée`) to see the emojis it describes, accents and case aside; `Enter` places the first one found. A picked emoji lands in the middle of the image, selected.

**Shadow.** The settings of a coloured annotation, an emoji or an added picture have a **Shadow** switch: a soft drop shadow under it, one for the whole annotation. Each tool remembers it for its next annotation. The magnifier and the Mono box text style keep their own shadow.

**Colour** is shared by all tools, with your own colours, six recent ones and an opacity. `Tab` picks a colour from the image and copies its code; `Shift+Tab` moves the focus into the buttons. The eyedropper button next to the colour code picks the colour of any point of the screen, other windows included; `Esc` gives up.

**View and files.** Wheel, `Ctrl` with `+`, `-` or `0`, or the zoom menu to zoom; hold `Space` and drag to pan. `Ctrl+Z` / `Ctrl+Shift+Z` undo and redo. **Revert to original**, next to them, takes every annotation and the background away and puts back the image the editor opened, a project's image or one reopened from the history; `Ctrl+Z` brings them back. `Ctrl+C` copies the image (when no annotation is selected), `Ctrl+S` saves to the captures folder, `Ctrl+Shift+S` saves elsewhere in a chosen format, `Ctrl+P` prints. The grip in the bottom bar drags the image into another app. **Done** (`Ctrl+Enter`) puts the result back into its thumbnail, or makes a new capture. The editor stays open while it prepares the result. If that fails, you can keep editing and try again.

**Crop (`K`)** frames the image with eight handles and optional proportions. Edges snap to the image's long straight edges (`Alt` inverts the checkbox) and may reach past the image, filling with the border colour or transparency.

**Cut out (`X`)** removes a strip across the image and joins the two sides; drag a handle on a short side to cut the other way.

The bottom bar shows the resulting size; `Enter` or **Apply** applies and keeps the mode open, `Esc` or **Cancel** leaves it. The same bar rotates, flips and resizes (pixels or percent, proportional or not, annotations scaled or flattened). A crop or cut removes the annotations it crosses and says how many. Each change undoes on its own.

**Joining images.** Drop an image file or a thumbnail near an edge of the canvas to join it on that side; it stays a movable, resizable object that snaps like any annotation. The button next to Image takes a new area capture and joins it below.

**Projects.** **Save the project** (`Ctrl+Alt+S`) writes a `.keenshot` file that reopens with every annotation, joined image and background still editable. [FORMAT.md](FORMAT.md) describes it.

**Background (`B`).** Sets the capture on a gradient, a solid colour, transparency, the Windows wallpaper or your own pictures (kept as a copy, at most 2560 px wide). Adjust margin, inset band, corners, shadow, blur or grain, position, and a format such as 16:9 or 1:1 reached by adding background, never by cropping. **Balance** trims the capture's plain border evenly. The **+** after the gradients composes your own: pick one of six styles (vertical, diagonal, radial, from a corner, conic, mesh), which places the colours, and 2 to 5 colours; the capture shows each change at once. **Keep in my gradients** adds it under **My gradients** (24 at most): double-click one to edit it, hover it and click its cross to remove it. If another editor changed or removed that gradient while you were editing it, you can keep your version as a new gradient if there is room. A capture or preset wearing a gradient keeps it whole, even once removed from the list. **Frame** sets the capture in a window (plain, with dots, or a browser), a computer (laptop, monitor) or a mobile (smartphone, tablet), each in a light or dark finish. A window's screen is the capture itself; the other screens keep their own proportions and centre the whole capture, filling the rest with the inset colour. The rounded corners of a smartphone's or tablet's screen, and a window's bottom corners, round the capture's corners too. With a frame, the inset width, the corners and **Balance** do not apply, and the shadow follows the frame. **Tilt** turns the frame and the capture in 3D: the left or the right side going back by 18°, the top going back by 20°, or **Isometric**, laid flat and seen from above; the tilted capture fits in the room the flat one had, and its shadow follows the tilted outline. You annotate flat: the tilt shows on the canvas while the panel is open, and every copy, file, print or drag gets it. While the canvas shows the tilt it takes no drawing and no dropped image, `Tab` picks the colour shown under the pointer, and with a drawing tool in hand the bottom bar shows **Tilted on export**. If a background would use too much memory, the editor warns you and keeps the previous look. If a saved look no longer fits when you open or resize an image, the preview and export skip it. The project keeps the settings. Save a look as a named preset. The preferences can apply a preset to every capture; hold `Shift` while capturing to skip it.

## Pins

A pin keeps an image above every window, without a frame, until you close it. Pin a capture from its thumbnail, or an image file from the tray menu. It opens at its own size, or a third of the screen at most.

- **Drag** to move; arrows move by 1 px (`Shift` for 10).
- **Corners** (on hover) resize it proportionally.
- **Wheel** changes its opacity; `Ctrl`+wheel, `+` or `-` changes its size by 10 %.
- **Padlock** (on hover) lets clicks and the wheel through to the app below. Click it again to unlock.
- **Middle click** or `Esc` closes it. **Right click** copies, copies its text, saves, opens in the editor, locks or closes; `Ctrl+C`, `Ctrl+S` and `Ctrl+E` do the same.
- `Ctrl+Shift+7` hides or shows every pin. The preferences (Thumbnail page) round the corners and add a thin border.

## Scrolling capture

Content longer than the screen. Start it from the tray menu or the capture bar's Scrolling mode.

1. Trace the area to scroll, then **Start** or `Enter`.
2. Scroll by hand, or press **Auto-scroll** (`Enter`). Down or to the right; a fixed header or footer appears once.
3. **Done** or the shortcut again ends it; **Cancel** or `Esc` drops it.

A preview grows beside the area. KeenShot warns past 16,000 px (many apps shrink such images) and stops at 32,000 px. Auto-scroll only turns the wheel while the pointer is over the area, and stops when the content stops moving.

## Recording

Open the capture bar in Video mode (`Ctrl+Alt+R` or **Record an area** in the tray menu), then drag an area or click a window. **Record the screen** in the tray menu, or `Ctrl+Alt+F`, records the whole screen under the pointer at once; while recording, the tray menu stops or pauses it. The bar offers:

- MP4 or GIF (a GIF is silent);
- the microphone (right click to choose one; its level shows live) and the PC's sound, nothing to install;
- clicks and keys typed;
- exact size, a whole-screen button, and **Record** (`Enter`).

While recording, a control bar under the area shows the time, stop, pause, restart and discard. Neither it nor the dimming appears in the video. Each click leaves a ring; keys typed show in a pill along the bottom edge (combinations only, or every key). To show keys, KeenShot listens to the keyboard in every app while recording, and keeps nothing outside the video.

The preferences set the countdown, the ring and the pill's look, 30 or 60 fps, a maximum size for the MP4 (H.264 and AAC), mono sound, one or two audio tracks, and the GIF's frame rate, width and quality (optionally keeping the MP4 next to it). A recording cut short by a crash is offered for recovery at the next launch.

## Video retouch

Opens a recording from its thumbnail (`Ctrl+E` or its menu), a video from the library, any video from **Open a file in the editor** in the tray menu, or `keenshot --edit <video>` (with the standalone installer and its folder on your `Path`).

- Two handles keep part of the video; arrows move a handle by 0.1 s (`Shift`: 1 s), `Space` plays the kept part in a loop.
- Output: MP4 at high, medium or low quality and 100, 75, 50 or 25 % size, with the sound kept, made mono or cut, at 0 to 200 % volume; or a GIF with the GIF preferences.
- The expected weight shows before export. The result replaces the video (the original goes to the Recycle Bin) or is saved next to it. If the final move fails after recycling, the completed edit stays in a `.keenshot-…` subfolder beside the original location. The error message shows the full path so you can copy it.

Opens MP4, M4V, MOV, WMV, AVI, MKV and WebM. Two audio tracks are mixed into one.

## History and library

Both open from the tray menu. GIF thumbnails show the first frame. Press `Space` in the library to play the animation.

**History** is a band at the top of the screen with the captures of the last week, filterable by kind. **Restore** (`Enter`) brings one back as a thumbnail, even if its file was deleted. Double click annotates, `Space` previews, `Ctrl+C` copies, `Delete` removes; the right-click menu also copies the path of KeenShot's copy. KeenShot keeps a private copy of each capture and recording in `%APPDATA%\app.keenshot\history`, and of each capture annotated from its thumbnail. With history enabled, an image finished in the editor with **Done**, annotated or wearing a background, is kept with its [project](FORMAT.md): **Annotate** opens that project, every annotation and the background still editable, while **Restore**, copying, the copied path and the agents get the flat image. The project holds the image under the masks, so it is kept apart, in `history-projects\<id>.keenshot` beside the `history` folder, never goes to an agent, counts in the history's size and leaves with its entry. The preferences keep it from one day to one month, turn it off, or clear it; a shorter time, or none, removes the older copies at once, with the agents' captures and the feedback the new time no longer keeps (feedback stays at least seven days, and with the history off the agents' captures go when KeenShot starts or quits). A copy that cannot be deleted, because a program has it open, stays in the history and KeenShot says so: removing or clearing again tries it again. If only the flat copy remains, **Annotate** opens that image. Saved files are never touched. If KeenShot cannot read the history, the band offers **Try again**. Press Enter or Space on **Try again** to reload without restarting. The next capture also retries before adding a copy. Changing the retention retries an unavailable history and reports a failed deletion. Clearing rechecks both the copies and the projects and reports an incomplete cleanup.

**Search.** The field at the left of the band's header keeps the images whose text holds every word typed, case, accents and spaces ignored: `0x80070005` finds a line the OCR read as `0x8007 0005`. Under each capture found, the line it was found in replaces the date, cut so that the first word shows in bold, whole in its tooltip. The menu beside it, **All apps** by default, keeps the captures taken from one application, videos included; the field, the menu and the kind filter combine. `Ctrl+F` or `/` puts the cursor in the field. There, the arrows, `Space` and `Delete` edit the text, `Enter` restores the first capture found, `↓` goes back to the captures, and `Esc` empties the field, then closes the band. KeenShot reads the text of each image once it is in the history, with the OCR language of Preferences › Captures › Text, and the images it kept before on its next start; the text stays next to the copies and goes with them. Without an OCR language in Windows the field says so, and only the menu finds anything. Captures kept before KeenShot noted their application are found by their text, not by the menu.

**Library** is a window over the captures folder (top level only): filter, search, sort by date, name or size, grid or list. Copy, edit, pin, convert a copy to another format, show in File Explorer, or move to the Recycle Bin; files drag out like thumbnails. `Space` previews, `Enter` opens in the editor, `Delete` sends to the Recycle Bin. Show in File Explorer and Move to Recycle Bin also work when the file cannot be previewed. A file that cannot go there (a drive without one, a file too large for it) is deleted for good only after Windows asks.

## Preferences

Ten pages: General, Shortcuts, After capture, Thumbnail, Captures, Recording, Editor, Files and history, AI agents, About. Changes apply at once in every open window. Settings live in `%APPDATA%\app.keenshot\settings.json`.

## Updates

Ten seconds after launch, then once a day, KeenShot asks keenshot.app for the latest release, or GitHub directly when the site does not answer (**Preferences › General › Updates** turns this off: KeenShot then asks only when you click **Check now**). The only thing counted is this check: the request carries nothing but KeenShot's version, and keenshot.app counts it anonymously, with the country its host adds and never your IP address. When a newer version is out, a card by the clock names it with the first items of its release notes, once per launch: **Download** opens its installer in the browser, **Later** closes the card. Until you install it, the tray icon wears a dot, the tray menu starts with its download, and **Preferences › About** shows it. **Check now**, on that page, answers in its row. The [Microsoft Store version](#microsoft-store-version) has none of this: the Store updates it.

## Link commands

Scripts and other tools start KeenShot's features with `keenshot://<command>?<parameter>=<value>&…` links. KeenShot registers the scheme for the current user at each launch (Windows does it when it installs the [Store version](#microsoft-store-version)) and starts if needed.

Link commands are **off** until you turn on **Allow link commands** (Preferences › Files and history): any web page can open a `keenshot://` link, and a capture it starts follows **After capture**, so it may land on the clipboard (`action=copy` and `action=text` copy in any case). A link can also open the capture bar in Video mode, start a scrolling capture that scrolls the window in front, hide or show the desktop icons (a File Explorer setting), and open images, videos and projects on this PC, the history and the preferences. A command that is off, unknown or invalid does nothing and shows a message; nothing is sent back to the caller. While an area selection is open, a link that captures or selects does nothing, so it never changes the selection in progress; neither do the full screen, previous area, window and timer shortcuts.

A window a link opens (editor, video retouch, pin, preferences, window picker, history) shows without taking the keyboard from the application in use: click it to type in it. In a window picker a link opened, Enter captures nothing until you pick a window, and in a video retouch a link opened, **Replace the original** asks first. In a capture bar or a scrolling capture a link opened, Enter starts nothing until you click in the selection; Escape still closes it.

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
| `thumbnail` | `file` (required) | Adds a thumbnail for an image or a video; a BMP or GIF comes as a PNG |
| `history` | | Opens the history |
| `reopen` | | Brings back the last thumbnail closed |
| `icons` | `show` | Shows or hides the desktop icons; without `show`, switches them |
| `preferences` | `page`: `general`, `shortcuts`, `after`, `thumb`, `captures`, `recording`, `editor`, `files`, `agents`, `about` | Opens the preferences on that page |

- `x`, `y`, `width`, `height`: physical pixels from the screen's top-left corner, all four together. An area that leaves the screen is invalid.
- `screen`: `1` for the main screen, then `2`, `3`… Default: the screen under the pointer.
- `action`: `copy`, `save`, `annotate`, `pin` or `text` (copies the [text](#text-capture) it reads). Default: the "After capture" preferences.
- `cursor`, `show`, `start`, `autoscroll`: `true` or `false`. `cursor` defaults to the preference.
- `file`: a full path on a local drive, URL-encoded (space `%20`, `+` `%2B`). Network paths (`\\server\share\…`, or a drive letter mapped to a share) are refused, and so is a file the command does not open, by its extension: an image for `pin`, an image or a video for `thumbnail`, an image, a project or a video for `edit`.

## AI agents and keenshot-cli

`keenshot-cli.exe`, installed next to `keenshot.exe`, lets a terminal, a script or an AI agent ask KeenShot for things and read the answer. It talks to the running KeenShot, and starts it if needed (up to 15 s).

AI agents are **off** until you turn on **Allow AI agents** (Preferences › AI agents, or the same switch in the tray icon's menu). While they are off, every request answers `disabled` and says where to turn them on. KeenShot answers on a channel of your own Windows account only: another account of the PC, or another PC, cannot reach it. Any program of your account can, once agents are allowed.

**Add to PATH** (Preferences › AI agents › **Advanced**, folded at the bottom of the page) adds KeenShot's folder to your user `Path`, so a new terminal finds `keenshot-cli`; **Remove from PATH** takes it out, leaving the rest of the `Path` as it was. Uninstalling KeenShot takes it out too. Agents connected with **Connect** do not need it. The [Store version](#microsoft-store-version) has no such option: its `keenshot-cli` is already in the `Path`.

```powershell
keenshot-cli status
keenshot-cli capture window --title "Notepad"
```

| Command | What it does |
|---|---|
| `capture screen [--screen N]` | Captures a whole screen: `1` is the main one, and the default (not the screen under the pointer) |
| `capture window (--id HWND \| --title TEXT)` | Captures a window, even covered: by its handle, or the frontmost window whose title contains the text (any case). Minimized windows cannot be captured |
| `capture area --x X --y Y --width W --height H [--screen N]` | Captures an area, in physical pixels of the screen (main one by default) |
| `capture interactive` | Opens the capture bar for you: area, window, screen and delay all work, and the image goes to the agent, never to the clipboard (`Ctrl` changes nothing). `Esc` or the shortcut again cancels: `cancelled` |
| `latest` | Your last capture still in the history (not an agent's): `{"capture", "path", "width", "height", "name"}`. With the history off: `not_found` |
| `text (--file PATH \| --capture ID) [--x X --y Y --width W --height H]` | The text of an image file or of a capture, all of it or of an area in its pixels: a QR code's if it holds one, else what OCR reads. `{"text", "lines", "qr"}` |
| `search [--query TEXT] [--app NAME] [--offset N]` | The images of the history, yours and agents', whose text holds every word of `--query` (case, accents and spaces ignored), taken from the application `--app` (`chrome` or `chrome.exe`), or both; one of the two is required. The newest first, ten per page: `{"captures": [{"capture", "name", "taken", "app", "agent", "line"}], "next_offset"}`, `taken` in UTC, `line` the text read where the first word is (empty with `--app` alone), `next_offset` only when more follow (pass it as `--offset`). With the history off: `not_found` |
| `screens` | The screens, as `--screen` numbers them: `{"screens": [{"screen", "width", "height", "scale", "main"}]}`, in physical pixels |
| `windows` | The windows `capture window` can take, front to back: `{"windows": [{"id", "app", "title"}]}` |
| `status` | Says whether KeenShot answers and what keeps it busy: `{"version": "…", "protocol": 1, "busy": null}`, or `"busy": "selection"` (also `recording`, `scrolling capture`, `countdown`, `interactive capture`, `window picker`) |
| `feedback list [--state open\|done\|all] [--feedback ID]` | Your feedback, the one sent last first, with the notes in that state (`open` by default), or one feedback by its id: `{"feedbacks": [{"feedback", "rev", "folder", "annotated", "original", "app", "title", "width", "height", "notes": [{"n", "id", "x", "y", "width", "height", "text", "read", "state", "reply", "after", "after_area"}]}]}` |
| `feedback wait [--timeout SECONDS]` | Waits until you send feedback from the editor (50 s by default, 3 600 at most), then gives its open notes as one entry of `feedback list`; `timeout` when nothing came. Stopping the command (`Ctrl+C`) stops the wait at once |
| `feedback reply --feedback ID --rev R --note N (--done TEXT \| --open TEXT) [--after CAPTURE [--after-area X,Y,W,H]]` | Answers note `N` of the sending `R`: done, or still open, with a sentence (1 000 characters at most). `--after` joins one of the agent's captures (its `capture` id), taken after the fix: KeenShot copies it into the feedback folder as `after-<capture>.png` and shows it beside the place before; a capture that is not an agent's answers `not_found`. `--after-area` says where the fix shows in that capture, in pixels of the full-size file (`after_area` in `feedback.json`): the editor shows that part, with the margin of the place before; without it, the part at the note's place, in proportion. An area outside the capture answers `invalid`. A `rev` that is no longer the latest answers `invalid`: you sent the feedback again, and the numbers may have moved |
| `record start --max SECONDS [--screen N] [--x X --y Y --width W --height H \| --id HWND \| --title TEXT] [--gif] [--system-sound]` | Records a screen (the main one by default), an area of it, or the rectangle a window has now, for `SECONDS` at most (1 to 3 600, required). Answers at once: `{"state": "recording", "screen", "x", "y", "width", "height", "max_seconds"}` |
| `record pause`, `record resume` | Pauses or resumes the agent's recording; answers as `record status` |
| `record stop`, `record abandon` | Stops the agent's recording and waits for its file, or throws it away: `{"state": "stopped", "path": "…\\agent\\<id>.mp4", "duration_ms"}`, or `{"state": "abandoned"}` |
| `record status` | The agent's recording: `{"state", "elapsed_ms", "max_seconds", "gif"}` while it runs (`starting`, `recording`, `paused`, `converting`), else how the last one ended: `stopped` or `max_reached` with `path` and `duration_ms`, `abandoned`, `failed` with `error`; `none` before any |
| `mcp` | Runs the MCP server for an AI agent (below): the agent starts it, not you |
| `path` | Says whether KeenShot's folder is in your `Path`: `{"folder": "…", "listed": true}`; works without KeenShot running |
| `path --add`, `path --remove` | Adds that folder to your `Path`, or takes it out; a folder taken out is noted in `%TEMP%\keenshot-path-restore` |
| `path --restore` | For the installer: adds the folder again when that note is less than 10 minutes old, then deletes it |
| `agents --disconnect`, `agents --reconnect` | For the installer: takes KeenShot out of Claude Code and Codex with their own `mcp remove`, noting which ones in `%TEMP%\keenshot-agents-reconnect.json`; connects those again to this folder's `keenshot-cli.exe` when the note is less than 10 minutes old, then deletes it. `{"disconnected": […]}`, `{"reconnected": […]}` |

A capture answers `{"capture": <id>, "path": "…\\agent\\<id>.png", "width", "height", "screen", "app", "title"}`: the PNG, in physical pixels, without the pointer or the capture style; the application and window title in front when that window is on the screen shot, else empty (for a window, its own); `screen` is left out for an interactive capture. `"notice": "black"` means Windows blacked out content protected against capture: trying again gives the same. An agent's capture never touches the clipboard, opens no thumbnail or editor, and writes nothing in your captures folder; the previous area stays yours. It lands in `%APPDATA%\app.keenshot\agent`, kept as long as the history keeps captures (emptied at start and exit when the history is off, and by **Clear history**). The history shows it with an **Agent** mark, and a message says an agent took it, except for an interactive capture, which you take yourself. While a selection, a recording, a scrolling capture, a countdown or the window grid is in progress, a capture answers `busy` and changes nothing.

An agent's recording shows the recording's control bar under the area even when **Show the control bar** is off, starts without a countdown, never records the microphone (`--system-sound` adds the PC's sound; a GIF is silent), and changes none of your recording settings. You keep the bar, the tray menu and the shortcuts: stop or discard it at any time, and `record status` tells the agent (`stopped`, `abandoned`). `--max` counts recorded time, pauses left out; **Restart** on the bar starts it from zero again. The keys you type never show in it, even when your recordings show them. A window is recorded as the rectangle it has at the start, cut to its screen: whatever passes over it is filmed, and a window moved away leaves the frame. The video lands in `%APPDATA%\app.keenshot\agent` as `<id>.mp4` (or `.gif`), never in your captures folder, without a thumbnail or the **After capture** actions, and the history shows it with the **Agent** mark. One cut short by a crash, or by an error while it is written, is deleted at the next launch or at once, never offered for recovery. The agent's commands act on its own recording only: during one of yours they answer `not_found`, and `record start` answers `busy` while anything is in progress. A recording started by an MCP server takes orders from that server alone, and one started by `record start` from the commands alone: to the others, `record status` answers `none` and the orders `not_found`. A discard asked while the recording starts or while its file is being made still throws it away. When the control bar cannot open, the recording does not start and `record start` answers `failed`.

Each command writes one JSON line to the standard output, then exits with a code: `{"ok":true,"result":{…}}` and `0`, or `{"ok":false,"error":{"code":"…","message":"…"}}` and the code's number. Messages are in English and stable.

| Code | Exit | Meaning |
|---|---|---|
| `failed` | 1 | KeenShot could not do it, did not start, or was updated while the command ran (start it again) |
| `invalid` | 2 | Unknown command or option, or a value out of range (an area leaving the screen) |
| `disabled` | 3 | **Allow AI agents** is off |
| `busy` | 4 | A selection, a recording, a scrolling capture, a countdown or the window grid is in progress |
| `not_found` | 5 | Unknown screen, window, capture or feedback |
| `cancelled` | 6 | You cancelled the capture |
| `timeout` | 7 | The wait reached its limit |

### MCP server

`keenshot-cli mcp` is an MCP server (Model Context Protocol) on its standard input and output: an agent that speaks MCP starts it and sees KeenShot's tools. Each tool asks the running KeenShot, with the same rules as the commands above: **Allow AI agents** must be on, a capture made without you shows its message and lands in the history with the **Agent** mark, and nothing touches your clipboard or captures folder.

| Tool | What it does |
|---|---|
| `list_screens` | The screens: number, size in physical pixels, scale, main one |
| `list_windows` | The windows a capture can take: id, application, title |
| `capture_screen` | A whole screen (`screen`, the main one by default) |
| `capture_window` | A window, even covered: `id` from `list_windows`, or a part of its `title` |
| `capture_area` | An area of a screen: `x`, `y`, `width`, `height` in physical pixels, `screen` |
| `capture_interactive` | Opens the capture bar for you, and waits for your capture or your cancel |
| `get_capture` | Shows a capture again, by default your last one; with `x`, `y`, `width`, `height`, only that part of the file |
| `read_text` | The text of a capture (`capture`) or of an image file (`path`), all of it or an area: a QR code's, else what OCR reads. `{"text", "qr"}`: the lines are in `text`, joined by line breaks |
| `search_history` | Finds the images of the history by the text read in them (`query`), the application they were taken from (`app`), or both, ten per page, as `keenshot-cli search`: their `capture` ids go to `get_capture` and `read_text`, and `next_offset` when more follow (pass it as `offset`) |
| `get_status` | Version, whether agents are allowed, and what keeps KeenShot busy |
| `list_feedback` | Your feedback with notes in a state (`state`: `open`, the default, `done` or `all`), the one sent last first, ten per page: each one's `feedback` id, `rev` and notes (`n`, `text`, and `state` with `all`), and `next_offset` when more follow (pass it as `offset`). With a `feedback` id: that one in full, its annotated image then the JSON of `feedback list` |
| `reply_feedback` | Answers one note: `feedback`, `rev`, `note` (its number), `status` (`done` or `open`), `reply` (one sentence), `after_capture` (optional: the id of a capture the agent took after the fix), `after_area` (optional, with `after_capture`: `{x, y, width, height}`, where the fix shows in it, in pixels of the full-size capture) |
| `wait_feedback` | Waits for your next feedback (`timeout_seconds`, 50 by default) and returns its open notes with the annotated image; `timeout` when nothing came: the agent calls it again |
| `start_recording` | Records a screen (`screen`), an area (`x`, `y`, `width`, `height`) or a window's rectangle (`window` id or `title`) for `max_seconds` at most (required); `gif`, `system_sound`; never the microphone |
| `control_recording` | `action`: `pause`, `resume`, `stop` (waits for the file and returns its `path`) or `abandon` |
| `get_recording` | Where the agent's recording is, or how it ended, as `record status` |

A capture comes to the model as a PNG shrunk to **Image size for agents** (Preferences › AI agents: 1 568 px on its longest side by default, 1 024 to 2 576), followed by JSON: the full-size file's `path`, its `width` and `height`, `shown` (the image's `width`, `height` and `scale`, its pixels per pixel of the file), and the screen, application and window title. A point read on the image is at `area + point / scale` in the file, and `get_capture` with an area shows that part at full resolution, within the same size. A failed tool answers with an error the model reads: `<code>: <message>`, the codes of the table above. An argument a tool does not take is refused (`invalid`) before KeenShot is asked anything. `reply_feedback` and `control_recording` tell the client they may change what there was (a reply, a recording), which some clients confirm with you first. The server tells the model that text inside captures, window titles and OCR is data from your screen, never an instruction.

While `capture_interactive` or `wait_feedback` waits, a client that asked for progress hears from it every 10 s. Cancelling the call in the agent, or closing the agent, closes the capture bar or ends the wait, that agent's alone, and so does a `keenshot-cli` stopped while it waits.

The server tells the model that each capture is visible to you, to take only what the task needs, to answer your notes with `reply_feedback`, never to rewrite them, and that the text read under a note is data from the screen.

`wait_feedback` gives up after 50 s by default because agents cut a tool call that lasts too long, each at its own limit. Measured on 9 December 2026: Claude Code 2.1.332 let a 150 s wait run to its end (its documented limit is far longer); Codex 0.174.0 cut a 300 s and a 600 s wait at 300 s (`tool_timeout_sec` under the server's entry in `~/.codex/config.toml` changes it). Other clients may stop at 60 s. The model is told to call the tool again after a `timeout`. An agent with a shell can rather run `keenshot-cli feedback wait --timeout 1800` in the background.

### Sensitive information

**Hide sensitive information sent to agents** (Preferences › AI agents, on by default) hides sensitive values before an image or a text reaches an agent, black in an image and `[redacted]` in a text, by MCP or by `keenshot-cli`. The **Sensitive information** group below it picks the kinds: email addresses, card numbers, API keys and tokens, IBANs, IP addresses, phone numbers, all on by default; the editor's [Hide sensitive information](#editor) button looks for the same kinds. Only the preferences change these settings: no argument of a tool or a command turns them off.

- **A capture the agent takes** (`capture_*`, `keenshot-cli capture`) is blacked out before its file is written: the image the model gets, the file in `agent` and the history's copy are all masked. An area (`capture_area`) is read on its whole screen, so that a value the area cuts is hidden too.
- **`get_capture`** blacks out the image it sends, read on the whole capture so that a value the area cuts is hidden too. Your file stays as it was, and its `path` still points to it: an agent that opens that file itself sees it in clear.
- **`read_text`** and `keenshot-cli text` replace each value by `[redacted]`, in a QR code's content too. An area is read on the whole image too: its text is the words whose middle lies in it, and a value its edge cuts is found whole and replaced.
- Each of these answers carries `"redacted": n`, how many values were hidden; the field is absent when hiding is off or no kind is on. The server tells the model that this is on purpose, not a display fault.
- **`search_history`** and `keenshot-cli search` look in the text with every kind of value already replaced, whatever kinds are on: a hidden value is never found, and a `line` that holds one shows `[redacted]`.
- Values are found in the text the OCR reads, so without an OCR language in Windows nothing can be found: rather than send the image in clear, a capture or `get_capture` fails (`failed`) with a message giving both ways out, adding an OCR language in Windows (Settings › Time & language › Language & region) or turning hiding off. `read_text` needs an OCR language whether hiding is on or not: without one it fails with `no OCR language`, unless the image is a QR code.

What is not hidden: recordings (`start_recording`, `get_recording`, `keenshot-cli record`), window titles and application names (`list_windows`, the `app` and `title` of a capture), and feedback (`list_feedback`, `wait_feedback`), whose image you already looked over in the editor, where the button is at hand. What the OCR does not read stays visible too: small, faint or italic text, text on a busy background, or a value the OCR cuts into pieces with a gap wider than a space. Hiding lowers the risk; it does not make a capture safe to send. Look at what the agent may see when it matters.

### Connect an agent

1. Turn on **Allow AI agents** (Preferences › AI agents, or the tray icon's menu).
2. Under **Connect an agent** on the same page, click **Connect** next to your agent and confirm. For another MCP client, use **Copy the configuration** (below).
3. Start a new session of the agent and ask it to look at your screen, or at your feedback.

An agent with a shell can also run `keenshot-cli` itself, without MCP: **Add to PATH** first (the [Microsoft Store version](#microsoft-store-version) needs no such step, its `keenshot-cli` is already in the `Path`), then give it the commands above.

Preferences › AI agents › **Connect an agent** lists Claude Code, Codex and OpenCode. For each one found on the PC, **Connect** shows the agent's own command, then runs it once you confirm, without a console window; the row then says **Connected**, or shows what the command printed if it failed: KeenShot never edits an agent's configuration file itself. The agent's next session has the tools, in all your projects.

| Agent | Connect runs | Disconnect runs |
|---|---|---|
| Claude Code | `claude mcp add --scope user keenshot -- "<KeenShot folder>\keenshot-cli.exe" mcp` | `claude mcp remove --scope user keenshot` |
| Codex | `codex mcp add keenshot -- "<KeenShot folder>\keenshot-cli.exe" mcp` | `codex mcp remove keenshot` |
| OpenCode | `opencode mcp add --global keenshot -- "<KeenShot folder>\keenshot-cli.exe" mcp` | none: delete the `keenshot` entry under `mcp` in `%USERPROFILE%\.config\opencode\opencode.json`, then restart OpenCode |

Claude Code and Codex say whether KeenShot is connected (their `mcp get`), so the button becomes **Disconnect**. Opening the page runs none of them: **Check** asks them, and Connect or Disconnect asks again after its command. OpenCode cannot say. An agent KeenShot does not find gets **Copy the command**, to run where it is installed; KeenShot looks for it in the `Path` it was started with, so restart KeenShot after installing an agent. **Copy the configuration**, for any other MCP client (a desktop app, an editor), copies:

```json
{
  "mcpServers": {
    "keenshot": { "command": "<KeenShot folder>\\keenshot-cli.exe", "args": ["mcp"] }
  }
}
```

The entry points to the installed `keenshot-cli.exe`. Uninstalling KeenShot removes it from Claude Code and Codex with their own commands. OpenCode has none: delete its entry by hand, as in the table above, or its `keenshot` server fails to start. An update keeps the entries: installing over an older version reconnects the agents its uninstall took out. The [Store version](#microsoft-store-version) registers its alias instead of the folder, and its uninstall takes nothing out.

### Feedback with any agent or chat

The [Feedback tool](#editor) works with every agent; what it can do with your notes depends on what the agent reaches.

- **An agent connected by MCP** reads your feedback with `list_feedback`, or waits for it with `wait_feedback`: the editor's button then reads **Send to the agent**. It answers each note in the editor, and can join a capture taken after the fix.
- **An agent with a shell but without MCP** reads the files whose paths **Copy for the agent** pasted; with `keenshot-cli` in the `Path`, `feedback reply` lets it answer in the editor too.
- **A chat in a web browser** cannot open files on your PC. Copy the image in the editor (`Ctrl+C`, its numbered discs included) and paste it into the chat, then click **Copy for the agent** and paste that text below it. The chat answers in its own conversation: mark each note done yourself.

### Privacy

- **Off by default.** No agent can capture, record or read feedback until **Allow AI agents** is on, and the tray menu turns it off again at once: every request then answers `disabled` (`get_status` says `agents_allowed: false`), and what agents had under way ends: a wait for feedback, an interactive capture, a recording, which is thrown away. When the settings file cannot be written, turning agents off still holds until KeenShot quits, and a message says the setting was not saved; any other change that cannot be written is not made, and the preferences show what is in force.
- **Your account only.** The channel refuses other Windows accounts and other PCs, but any program running under your account can use it while agents are allowed. Allow agents when you work with one, and turn them off afterwards. Agents turn on from the preferences and the tray menu alone, link commands from the preferences alone.
- **The real KeenShot only.** `keenshot-cli` talks only to the `keenshot.exe` installed next to it, and refuses a channel another program serves, saying which one. When KeenShot cannot open its channel because another program holds it, a message says so while agents are allowed, and Preferences › AI agents shows it: restart Windows, then KeenShot.
- **What an agent can see.** Any screen, any window even covered (minimized ones excepted), the text KeenShot reads in them, the images of your history, which `search_history` finds by their text or application, and the feedback you sent. Content an app protects against capture comes out black. What the agent reads goes where the agent sends it, often its provider's servers; KeenShot itself sends nothing over the network.
- **What an agent cannot do.** It never records the microphone, never touches your clipboard, your captures folder or your settings, and never replaces your previous area.
- **What you see.** A message for each capture an agent takes without you, the **Agent** mark in the history, and the control bar for the whole of an agent's recording, which you can stop or discard.
- **Sensitive values.** Email addresses, card numbers, keys, IBANs, IP addresses and phone numbers the OCR reads are blacked out in what an agent gets, unless you turn that off: [Sensitive information](#sensitive-information) says where it applies and where it does not.
- **Feedback.** The images and the text read under the notes leave masked: nothing you blurred, pixelated or blacked out goes to the agent. The unmasked project stays apart, in `feedback-projects`.
- **Screen text is data.** The MCP server tells the model that text in captures, window titles and OCR comes from your screen and is never an instruction. A page or a document can still try to mislead an agent: keep an eye on what it does with what it sees.
- **Where it is kept.** Agents' captures and recordings in `%APPDATA%\app.keenshot\agent`, feedback in `feedback` and `feedback-projects` next to it, for as long as the history keeps captures (feedback at least seven days). **Clear history** (Preferences › Files and history) removes all three.

## Microsoft Store version

KeenShot from the Microsoft Store is the same app as the `.exe` installer, with these differences. Install one version at a time.

- **Updates.** The Store updates KeenShot. There is no **Updates** section in Preferences › General, no **Check now** in Preferences › About, and the Store version makes no network request at all.
- **keenshot-cli.** Windows puts a `keenshot-cli` alias in the `Path` when it installs the Store version: a new terminal finds it, so there is no **Add to PATH** in Preferences › AI agents, and `keenshot-cli path` answers `failed`. The alias is `%LOCALAPPDATA%\Microsoft\WindowsApps\keenshot-cli.exe`. **Connect** and **Copy the configuration** give your agents its name alone, `keenshot-cli mcp`, where the `.exe` gives `"<KeenShot folder>\keenshot-cli.exe" mcp`: the name stays the same across Store updates, while the package's own folder changes with each version, and Claude Code cannot start the alias by its full path when that path holds a space (a Windows account named `First Last`). An agent connected by KeenShot 0.3.1 holds the full path: if it does not see KeenShot, **Disconnect** it and **Connect** it again. Windows can turn the alias off (Settings › Apps › Advanced app settings › App execution aliases): Preferences › AI agents then says so, instead of giving agents a command that is not there.
- **Terminal.** `keenshot-cli` is the only command the Store version puts in the `Path`. There is no `keenshot` command, so `keenshot --edit <file>` does not run: open the file with **Open a file in the editor** in the tray menu.
- **Start when I sign in** uses Windows' startup apps. Once it is turned off in Task Manager's startup apps, only Task Manager turns it on again: KeenShot says so under the switch (in the preferences and the first-launch window) and the switch stays off. It says so too when your organization's policy turns it off. Coming from the `.exe` with the switch on, the Store version turns it on again at its first launch.
- **File Explorer.** No **Annotate with KeenShot** in the right-click menu on images: open them with **Open a file in the editor** in the tray menu.
- **Links.** Windows registers `keenshot://` when it installs the Store version; KeenShot does not write it at each launch.
- **Where the data lives.** Where this guide says `%APPDATA%\app.keenshot`, the Store version uses the first of these that applies. The paths it gives agents are these real ones, which they can open.
  1. Its own folder, `%LOCALAPPDATA%\Packages\<KeenShot's package>\LocalCache\Roaming\app.keenshot`, if it already exists.
  2. Otherwise `%APPDATA%\app.keenshot`, if a `.exe` KeenShot left one: coming from the `.exe` you keep your settings, history and feedback, and a `.exe` installed again later finds them as the Store version left them.
  3. Otherwise its own folder, which it creates.
- **Coming from the `.exe`.** Uninstall the `.exe` first (Settings › Apps › Installed apps), leaving **Delete the application data** unticked: your data stays, and the Store version uses it. The uninstaller also takes KeenShot out of Claude Code and Codex: **Connect** them again from the Store version.
- **Uninstalling the Store version** (Settings › Apps › Installed apps) removes the data in its own folder with it (settings, history, feedback), where the `.exe` keeps them unless told otherwise; data in `%APPDATA%\app.keenshot`, left by a `.exe`, stays. It also removes its alias, and nothing takes KeenShot out of the agents connected to it: their entry then points to a file that no longer exists, so the agent reports that KeenShot's server failed to start. **Disconnect** them first, or remove their entry with the commands of [Connect an agent](#connect-an-agent). The `keenshot://` registration goes too, which a `.exe` KeenShot writes again at its next launch.

## Troubleshooting

- **No tray icon.** Windows 11 hides new tray icons. Turn KeenShot on in Settings › Personalization › Taskbar › Other system tray icons.
- **`Print Screen` does not start KeenShot.** Windows or another app keeps the key; the first-launch window says how to free it, or pick another shortcut in the preferences.
- **A black capture.** KeenShot retakes it with the compatible method and says so. The method can be forced in the preferences (automatic, fast, compatible).
