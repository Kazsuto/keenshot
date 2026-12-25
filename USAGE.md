# KeenShot user guide

1. Press `Ctrl+Shift+1` and drag around what you want to capture.
2. Release the mouse button. A thumbnail appears in the corner of your screen.
3. Press `Ctrl+V` in a chat or document to paste the image. To edit it first, hover over the thumbnail and choose **Annotate**.

By default, KeenShot also saves a copy in `Pictures\KeenShot`. If the thumbnail disappears, press `Ctrl+Shift+6` to bring it back.

**What would you like to do?**

- [Capture a window or screen](#capture) · [Capture a long page](#scrolling-capture) · [Copy text or read a QR code](#text-capture)
- [Edit an image](#editor) · [Hide private details](#sensitive-information) · [Pin an image](#pins)
- [Record video or GIF](#recording) · [Trim a video](#video-retouch) · [Find a past capture](#history-and-library)
- [Change settings](#preferences) · [Switch to the Microsoft Store](#microsoft-store-version) · [Fix a problem](#troubleshooting)
- [Share feedback](#feedback-with-any-agent-or-chat) · [Connect an AI agent](#ai-agents-and-keenshot-cli) · [Run terminal commands](#run-commands-in-a-terminal) · [Use links](#link-commands)

## Capture

KeenShot runs in the system tray near the Windows clock. Click its icon to capture an area, or right-click it for all capture modes and **Preferences**. If you haven't installed it yet, [get KeenShot for Windows 11](README.md).

| Capture | Shortcut | How it works |
| --- | --- | --- |
| An area | `Ctrl+Shift+1` | Drag and release. Hold `Ctrl` as you release to copy only. |
| An area straight into the editor | `Ctrl+Shift+2` | Drag and release. You can edit before copying or saving. |
| A full screen | `Ctrl+Shift+3` | Move the pointer to that screen first. |
| A window | `Ctrl+Shift+4` | Pick it from the grid, even if another window covers it. |
| An exact size or a delayed shot | `Ctrl+Shift+5` | Adjust the selection in the capture bar and press `Enter`. |

Press `Esc` to cancel. To hide or show desktop icons, press `Ctrl+Alt+D`.

### Use the capture bar

Press `Ctrl+Shift+5`, drag around the content, then adjust the handles or enter a width and height. Choose **Delay** if you need 3, 5 or 10 seconds to open a menu before the shot.

Open **Quick settings** beside the size controls to hide desktop icons, show the pointer or change what happens after capture. Press `Esc` to return to the same selection, or choose **Preferences** for all settings. A frozen image keeps the original desktop. For photos, the pointer setting applies to full-screen and timed shots.

<img src=".github/readme/capture.png" width="480" alt="A chart selected for capture. The bar below the selection shows the size fields and the blue Capture button.">

<details>
<summary>Window backgrounds, precise selections and extra shortcuts</summary>

- Press `1` through `6` to switch modes. **Area** (`1`) and **Video** (`6`) share the same selection. In **Window** or **Screen**, click the highlighted target.
- Open **Sizes and aspect ratios** beside the dimensions. Choose **720p**, **1080p**, **Square** or **Portrait** to set a size and lock its proportions. If it won't fit, KeenShot shows the smaller area available. Choose **Free** to adjust each side independently.
- Drag a handle with `Shift` to keep the starting proportions or `Ctrl` for 10-pixel steps. Hold both to step one side and scale the other. Release to resume normal resizing. Press `Enter` in a size field to finish typing.
- Window captures can include wallpaper, a margin and a shadow. Hold `Shift` when you click for transparency without a preset, `Alt` to skip the shadow or `Ctrl` to copy only.
- In **Preferences › Captures**, enable the crosshair and magnifier to check coordinates and colours. Use arrow keys for one-pixel adjustments. Freeze the screen to keep a menu or hover effect visible.
- In **Preferences › Shortcuts**, assign keys to **Previous area**, **Timer** (5 seconds by default), **Scrolling capture**, or an area capture that only copies, saves or pins. Clear a shortcut to disable it. KeenShot flags conflicts.
- During an area selection, other capture shortcuts and links can't replace your selection. Area, screen, previous-area and timed shots can include KeenShot windows. Recordings and scrolling captures exclude them.

</details>

## Scrolling capture

1. Right-click the tray icon and choose **Scrolling capture**.
2. Drag around the part of the page that scrolls and press `Enter` to start.
3. Scroll down or to the right. For **Auto-scroll**, press `Enter` again and keep the pointer inside the area.
4. Watch the preview grow. Choose **Done** to keep it or press `Esc` to discard it.

Fixed headers and footers appear once. KeenShot warns at 16,000 pixels because some apps shrink large images. It stops at 32,000 pixels.

## Text capture

Press `Ctrl+Alt+T`, drag over the text, then paste with `Ctrl+V`. If there's a QR code, KeenShot copies its contents first. For a single web address, you can review the host before opening it.

This creates no file, thumbnail or history entry. For an existing capture, right-click its thumbnail or pin and choose **Copy text**.

Windows reads text on your PC using optical character recognition (OCR). In **Preferences › Captures › Text**, choose a language and whether to keep line breaks. Hold `Shift` while capturing text to reverse that choice once.

## After a capture

Paste into a document to insert the image, or into File Explorer to paste a file. To change what happens automatically, open **Preferences › After capture**. Set images and recordings separately. You can also open the editor, pin images or turn off **Show the thumbnail**.

Enable **Save to the folder**, then **Open the folder after saving** to see the new file selected in File Explorer. The folder opens only if the save succeeds.

### Thumbnails

Drag a thumbnail into a chat, document or folder. Hold `Ctrl` as you drop it to keep the thumbnail open. Hover to pause the five-second timer.

| While hovering | Action |
| --- | --- |
| `Ctrl+E` | Annotate an image or trim a video |
| `Ctrl+C` / `Ctrl+S` | Copy / save |
| `Space` | Open in the default viewer |
| `Ctrl+W` | Close this thumbnail |

Right-click for more actions, including **Copy path**, **Save as…**, rotation and the Recycle Bin. From any app, press `Ctrl+Shift+0` to close all thumbnails or `Ctrl+Shift+6` to reopen the last one you closed.

### Pins

Choose **Pin to screen** on a thumbnail to keep a reference above your other windows. For a saved image, choose **Pin a file…** from the tray menu.

- Drag to move, drag a corner to resize, or scroll to adjust opacity. Click the padlock to interact with the app underneath.
- Press `Ctrl+Shift+7` to hide or show all pins. Middle-click a pin or press `Esc` to close it.

<details>
<summary>More pin controls</summary>

Use arrow keys to move by 1 pixel, or hold `Shift` for 10. Resize in 10% steps with `Ctrl` + wheel, `+` or `-`. Click the padlock again to unlock. Right-click for actions such as **Copy text**, or use `Ctrl+C` to copy, `Ctrl+S` to save and `Ctrl+E` to edit.

</details>

## Editor

Press `Ctrl+Shift+2` to capture directly into the editor. For a saved image, choose **Open a file in the editor** from the tray menu. **New editor** lets you drop a file or paste an image.

### Point something out

1. Press `A` and drag an arrow toward the detail you want to show.
2. Press `T` and click to add text, or use `U` for a callout.
3. Choose **Done** (`Ctrl+Enter`) to return the result to a thumbnail.

<img src=".github/readme/editor.png" width="480" alt="A spotlight isolates a chart. A callout points to Friday's bar and numbered markers identify three figures above it.">

### Save or keep editing

| What you need | Shortcut |
| --- | --- |
| Copy the finished image | `Ctrl+C` with nothing selected |
| Save in your captures folder | `Ctrl+S` |
| Choose a folder or image format | `Ctrl+Shift+S` |
| Keep each annotation editable | `Ctrl+Alt+S` (**Save the project**) |
| Print | `Ctrl+P` |

The button at the bottom right repeats your last successful **Copy** or **Save**. Open its arrow to switch action or turn on **Close after success**, which applies to every copy and save. Choosing there runs nothing. The editor stays open if the action fails, you cancel it or you change the image meanwhile.

Double-click a [`.keenshot` project](FORMAT.md) to continue editing. To share the result, export an image. **Projects contain the original pixels under any masks.**

### Sensitive information

1. Press `Ctrl+Shift+R` or click the shield beside **Redact**. KeenShot masks the values it recognises using your last redaction style.
2. Check the whole image. Press `P` and draw a black mask over anything it missed. You can move or resize each mask.
3. Export the image and check it before sharing. Text recognition can miss small, faint or broken-up text.

Choose which values to detect in **Preferences › AI agents › Sensitive information**. The editor and [agent captures](#privacy) share this list, which includes email addresses, phone numbers, card numbers, IBANs, IP addresses, API keys and tokens.

### Crop, combine or frame images

- **Crop** (`K`) keeps the area inside the handles. **Cut out** (`X`) removes a strip and joins the two sides. Press `Enter` to apply, then `Esc` to leave the tool. A cut can remove annotations it crosses. `Ctrl+Z` undoes it.
- **Join images** by dropping a file or thumbnail near an edge of the canvas. Drag the added image to reposition it. The button next to **Image** captures another area and adds it below.
- **Background** (`B`) adds space around the image. Pick a colour, gradient, wallpaper or picture. Choose a format such as 16:9 to fit the image without cropping it.

<details>
<summary>Custom gradients, frames and tilt</summary>

- Click **+** after the gradients, choose a style and pick 2 to 5 colours. **Keep in my gradients** saves up to 24 designs. Double-click to edit one. Removing it leaves existing captures and presets intact.
- Use **Balance** to trim a plain border evenly. Adjust the margin, corners, shadow, blur, grain and position, or choose **Frame** for a window, browser, computer, phone or tablet. A frame controls its own corners and inset and disables **Balance**.
- **Tilt** previews the angle while the panel is open. Close the panel to draw on the flat image. Copies, prints, drags and saved images keep the angle.
- Save a look as a preset and apply it automatically in Preferences. Hold `Shift` during an image capture to skip the preset. If a look needs too much memory, the editor may omit it from preview and export. The project keeps the settings.

</details>

<details>
<summary>All editor tools and their default keys</summary>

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

In **Preferences › Shortcuts › Editor**, click a tool's letter and press an unused letter. Press `Esc` to cancel. Tooltips show the current keys.

- **Highlighter** follows text across lines. Click for one word or drag across several. Away from text it draws a horizontal band.
- **Text selection** lets you copy words with `Ctrl+C`. Use `Ctrl+A` for all recognised text. The selection disappears when you change pixels or masks.
- **Measure** shows distances in image pixels at any zoom. Hold `Shift` for horizontal or vertical lines. Hold `Alt` to reverse **Snap to edges** when measuring or cropping.
- **Spotlight** dims everything outside your rectangles or ellipses. All spotlights share the same darkness.
- **Emoji** searches in the app's language. Press `Enter` to insert the first match.

</details>

<details>
<summary>Select, arrange and style annotations</summary>

| Action | How |
| --- | --- |
| Select several | `Shift`-click or drag a box. Hold `Ctrl` with a drawing tool. |
| Move | Drag or use arrows. Hold `Shift` for 10-pixel steps. |
| Align | Follow the pink guides. Hold `Alt` after starting the drag to move freely. |
| Duplicate | `Ctrl+D` or hold `Alt` before dragging |
| Rotate or constrain a shape | Drag the rotation handle with `Shift` for 15° steps. Hold `Shift` while drawing to constrain proportions or angles. |
| Resize / remove | `1` through `6` / `Delete` |
| Move forward / backward | `Ctrl+]` / `Ctrl+[`. On AZERTY use `$` / `^`. |
| Bring to front / send to back | `Ctrl+Shift+]` / `Ctrl+Shift+[` |
| Copy, cut, paste | `Ctrl+C`, `Ctrl+X`, `Ctrl+V`. Paste across editors until you copy something else or quit. |
| Bold, italic, underline | `Ctrl+B`, `Ctrl+I`, `Ctrl+U` while typing. Formatting applies to the whole block. |
| Pick a colour | `Tab` samples the image and copies the code. The eyedropper samples any window. `Shift+Tab` moves focus to the buttons. |

Images and masks stay below other annotations. Counters and notes stay above them and renumber when reordered. Drag a text block's sides to wrap lines. Use its settings for font, alignment, strikethrough and shadow.

</details>

<details>
<summary>Zoom, undo and open files from other apps</summary>

- Scroll to zoom, or use `Ctrl` with `+`, `-` or `0` (reset). Hold `Space` and drag to pan.
- Undo with `Ctrl+Z` and redo with `Ctrl+Shift+Z`. **Revert to original** removes all edits and the background in one undoable step. The bottom bar also lets you rotate, flip, resize or drag the result into another app.
- With the standalone installer, right-click an image in File Explorer and choose **Show more options › Annotate with KeenShot**. With KeenShot on your `Path`, you can also run `keenshot --edit <file>`.
- Drop one local image, project or video into **New editor**. For network shares and mapped drives, use **Open a file in the editor**. KeenShot blocks network paths from command arguments, links, drops and pasted file paths to avoid sending your Windows identity to a server.

</details>

## Recording

**A window selects a fixed area.** Moving or covering it can reveal the desktop or another app in the recording.

1. Press `Ctrl+Alt+R` and drag over an area, click a window or choose **Whole screen**. You can also [choose an exact size](#use-the-capture-bar).
2. Choose **MP4** for video with optional sound, or **GIF** for a silent animation. Check the area and file dimensions above the bar. The frame drops the last row or column if the size is odd. Recording preferences can reduce the output further.
3. For MP4, turn on your microphone, PC audio or both. Right-click the microphone to choose a device.
4. Choose **Record** or press `Enter`. Press `Ctrl+Alt+P` to pause or resume.
5. Press `Ctrl+Alt+R` again to stop and save.

For an immediate full-screen recording, move the pointer to the screen and press `Ctrl+Alt+F`. Press it again to finish. The control bar lets you restart or discard a recording and stays out of the video.

**Showing keystrokes?** KeenShot listens across apps while recording. If you show every key, viewers may see what you type, including passwords. Choose shortcuts only or turn the display off.

<details>
<summary>Recording quality, sound and recovery</summary>

Choose the recording countdown in **Quick settings**. A **Delay** on the bar replaces the countdown. In **Preferences › Recording**, adjust click rings and keystroke display. For MP4, choose 30 or 60 frames per second, maximum size, mono sound or separate audio tracks. For GIF, set frame rate, width and quality, and choose whether to keep the MP4.

If KeenShot crashes during your recording, reopen it to check for a recovery prompt. Agent recordings can't be recovered.

</details>

### Video retouch

Hover over the recording thumbnail and press `Ctrl+E`, or open a video from the library.

1. Drag the two handles around the part to keep. Arrow keys move a handle by 0.1 seconds, or 1 second with `Shift`.
2. Press `Space` to preview the selection on repeat.
3. Choose MP4 or GIF. Check the estimated file size and save a copy beside the original. Clear **Close after a copy** to keep the window open for another export. KeenShot remembers this choice and the format of your last copy.

**Replace the original** moves the old file to the Recycle Bin. If the final move fails, the error message gives the location of the finished edit.

<details>
<summary>Supported video files and export options</summary>

Open MP4, M4V, MOV, WMV, AVI, MKV or WebM. MP4 export offers three quality levels and 25%, 50%, 75% or full size. Keep, mute or convert audio to mono and set volume from 0% to 200%. Two tracks mix into one. GIF export uses your recording preferences.

</details>

## History and library

**History** keeps temporary copies, even if you delete the saved file. **Library** shows the actual files in your captures folder.

### Find a capture by its contents

1. Press `Ctrl+Alt+H` to open **History**, then `Ctrl+F` or `/` to search.
2. Type something you remember seeing, such as `0x80070005`. Search ignores case, accents and spaces, so it also finds `0x8007 0005`.
3. Narrow the results by capture type or choose an app under **All apps**. The app filter also works for videos.
4. Press `Enter` to restore the first match as a thumbnail, or press `↓` to browse the results.

Double-click an image to edit it. If you used **Done** with annotations or a background and history was enabled, **Annotate** reopens the editable project when available. **Restore** gives you the finished image.

### Prepare a demonstration (Studio development builds only)

1. On the capture bar, choose **Video**, **Project**, then **Demonstration**. The profile stays on for your next Project takes and leaves **Quick** recordings as they are.
2. Open **Quick settings** to set its countdown, proportions, desktop icons and **Control bar**: **Full**, **Compact** or **Vertical**. Hidden icons come back as they were when the take ends, or the next time KeenShot starts if it was interrupted.
3. To read a text while you record, turn on **Show the prompter** and fill in **Text to read**. KeenShot keeps it in memory until it closes and never saves it. If you close the prompter with **×**, it comes back on the next take.
4. Press `Ctrl+Alt+M` or choose **Mark this moment** during the take. Find the marks again on the timeline, where **Remove the mark** deletes one.

**The bar and the prompter stay out of the film.** If Windows can't leave the prompter out, KeenShot doesn't show it and says so. If it can't leave the bar out of a screen area, the take is cancelled.

### Choose the pointer of a take (Studio development builds only)

In a **Project** take, choose what happens to the pointer beside **Gestures**, or in **Quick settings**:

- **Embedded pointer** films the one Windows shows. It stays in the recorded picture.
- **Rebuilt pointer** films without it. KeenShot draws a sharp one afterwards, in the preview and the exports, at the standard size for the screen where the take started. A mask hides it with its clicks.
- **No pointer** leaves it out.

**The rebuilt pointer needs the gestures**, the private record of where the pointer went. If you choose **Stop gestures**, it stops showing from that moment. If you choose **Erase gestures**, the film has no pointer at all. A take recovered after an interruption has none either. It does not show over KeenShot itself, so not while you draw during the take.

In the editing window, open **Pointer** to change the rebuilt one over the whole film:

- **Style** and **Size (%)** make it easier to see.
- **Movement** replays your own pace, or goes at a constant speed between two clicks or two rests. In a long move, it is at its real place every 5 seconds.
- **Smoothing (%)** rounds off hesitations. Clicks stay exactly where you made them.
- **Motion blur (%)** gives fast moves a trail.
- **Hide when it rests** fades it out after 2 seconds without a move.
- **Shrink while pressed**, **Halo** and **Wave at each click** make clicks easier to follow. Choose the color of the halo and the wave, then the length and speed of the wave.
- **Click sound** adds a short tick to each click, even in a film without sound. A silenced passage or a masked click has none, and neither does **Solo preview** or a GIF.

### Draw during a take (Studio development builds only)

1. During a **Project** take, press `Ctrl+Alt+B` or choose **Show the drawing tools** on the control bar.
2. Choose a tool and draw over what you film. A drawing enters the film once it is finished. Hold `Shift` for a straight end with the pencil or the highlighter, a square, a circle, or to keep the direction of an arrow while you set its length. Release it to go on freely.
3. Press `Ctrl+Alt+G`, or the button that says **Drawing** or **Using the application**, to switch between drawing and clicking in the application. The drawings stay on screen. A blue edge shows that the pointer draws.
4. Choose **Move or change a drawing** to drag one, pull a corner, turn it or give it another colour or size. **Paste the clipboard image** adds a picture, reduced to the size of the film if it is larger. For a text, press `Ctrl+Enter` or `Esc` when it is done.
5. **Undo**, **Delete** and **Clear all the drawings** end a drawing at that moment of the film. It still shows before.

You can draw while the take is paused. **Restart** clears the drawings. If Windows can't leave the drawing window out of the film, the tools stay closed and the take goes on. **Quick** recordings have no drawing tools.

To change the shortcuts, open **Preferences › Shortcuts**. If one is already in use, the buttons still work.

In **Preferences › Recording**, **Project: bar and frame** changes the place and opacity of the bar and the look of the frame.

If the disk is almost full, a Project take pauses while it can still be saved. Free up space and resume, or stop to keep it.

### Resume a video project (Studio development builds only)

In **History**, select a recording and choose **Edit** to make a private working copy. Choose **Resume** to return to it. You can also drop one local MP4 or `project.json` onto History, or choose **Open MP4 or project.json…**. Use **Video projects** in History or Library to locate a moved project or reopen a draft.

**Drafts and video projects contain the original video.** They stay available when copies expire or you clear or turn off history. Removing a recent project only removes its shortcut.

An interrupted recording appears in **Video projects**. **Recover a copy** opens what could be saved and leaves the take unchanged. Opening it again returns to the same copy while that draft exists. To delete the take itself, choose **Delete the take…**, then confirm.

1. Click the timeline or enter **Position** in seconds or as `hh:mm:ss.fffffff`. Arrow keys move the playhead or a handle by 0.1 seconds, or 1 second with `Shift`. Use **+** and **−** to zoom, then **‹** and **›** to see the previous or next part. **Snap** aligns drags with whole seconds and edit points.
2. Choose **Split** to select the next section, or set **Start** and **End** directly. **Loop** repeats the selection during playback. Check the duration kept before choosing **Remove**. Click a join or choose it under **Cuts**, enter the duration to restore and choose **From left** or **From right**. Use `Ctrl+Z` to undo and `Ctrl+Y` to redo.
3. Select a waveform. **Solo preview** isolates one track for listening. **Mute** and **Mix level (%)** change the saved mix. A positive **Shift (ms)** delays the track before cuts, a negative value advances it. **Reset** clears the delay. Set the shift first: a cut or a muted passage locks it, because moving the sound could bring back what you removed.
   - **Clean up the voice** listens to the whole track, then lowers its background noise and brings the voice to a usual level. Turn either one off beside the picture. If KeenShot hears nothing to improve, or no voice, it says so and changes nothing.
   - To compare, choose **Original voices** under the picture, even while the film plays. The exports keep the clean-up. **Remove the clean-up** brings the recorded voice back.
4. Select a passage and choose **Zoom**. Draw the target on the picture, move it or pull a corner, then choose **Apply**. Drag the block under the timeline to move it, or its edges to change its length. Set **Magnification**, **Entry** and **Exit** beside the picture. **Duplicate** copies the zoom after itself, and **Same magnification for all** applies its value to every zoom. Zooms can't overlap.
   - Turn on **Follow the pointer** if the take kept its gestures. The frame starts at the target you drew, moved towards the pointer if **Sensitivity (%)** asks for it. It stays put while the pointer is well in view, under a mask or out of the film. Raise the sensitivity to move it sooner, and **Softness (%)** to slow each move. When the movement is soft, a very fast pointer can leave the frame for a moment.
   - **Suggested zooms** come from your double-clicks and marks if the take kept its gestures. They appear dashed under the timeline and stay out of the film until you choose **Accept**. Click one to see its target or change it before you choose **Apply**. **Refuse** removes it, and it stays away when you reopen the project. **Suggest again** brings back the ones you refused, and those you accepted then deleted. A click that is masked or cropped out suggests nothing.
   - For a mark without a suggestion, go to the mark, choose **Zoom** beside **Marks** and draw the target.
5. To hide something, select the whole passage where it shows and choose **Mask**. Leave a margin around it: the mask doesn't follow movement. A mask also hides the drawings under it. Move along the timeline to check the passage before you apply it. **Mute passage** silences every track over the selection, added music and voices included.
6. To speed up a wait or slow down a gesture, select the passage and choose **Speed**. It plays twice as fast until you set **Speed (×)** beside the picture, from 0.25 to 16. Pull the edges of its block under the timeline to change its length. Speeds can't overlap.
   - Set **Gradual start** and **Gradual end** to change speed little by little. They count in the original take. **Watch the passage** plays it from one second before.
   - **Find waits** looks through the whole take for moments of 3 seconds or more without sound, gestures or large changes on screen. They appear dashed under the timeline. The list **Waits to speed up**, beside the picture, gives their length before and after. The film stays the same until you choose **Accept**. Click one to play it as it is. **Refuse** removes it until your next search. A sound that never stops, such as music, hides the waits: mute its track first.
   - **Find pauses** looks for shorter silences, from 0.6 seconds, where nobody speaks and nothing changes on screen, not even a word being typed. A short breath stays around the words. Click a pause to play it as it is. **Accept** cuts it out of the film, **Refuse** keeps it until your next search, and **Remove all** cuts all those left, except any that would leave a part of the film without a picture. You can restore each cut like any other. If steady noise hides the pauses, clean up the voice first. Music in a track hides them too: mute that track.
   - Voices keep their pitch. Beyond ×2 they get hard to follow: turn on **Mute this passage** to leave out all its sound, clicks included.
   - Zooms, masks and drawings stay on the same pictures, so they go by faster or slower too.
   - If the preview can't keep up with a very fast passage, it pauses, then goes on. The export isn't affected.
7. Choose **Draw** to change the drawings of the film or add new ones, which last for the whole selection. Pick one on the picture or in the list, then drag it, use the arrow keys, `Shift` and the arrow keys for its size, or `Delete`. Set when it shows with **Start** and **End**, then choose **Done**.
   - Besides the tools of a take, you can add a **Counter**, a **Magnifier**, a **Spotlight** or a **Mosaic**. Each counter takes the number after the highest in the film. Select one of these drawings to change its value. A magnifier never shows what a mask hides.
   - **A mosaic is only an effect:** what it covers can sometimes be guessed. To hide a secret, use **Mask**.
   - Each drawing is a block of the **Drawings** row under the timeline. Drag it to move it in time, or its edges to change its length. **Fade in** and **Fade out** beside the picture make it appear and go away little by little.
   - The eye button of the row takes all the drawings out of the film and the exports, or puts them back. Masks stay.
8. Under **Framing**, choose **Crop** and draw the part to keep, then choose **Apply**. Lines cut it in thirds to help you place your subject. **Rotate left** and **Flip** turn the picture. All of them apply to the whole film, and drawings follow: a flip also reverses their texts. **Reset** brings the whole picture back.
9. To put a background behind the film or change its format, choose **Background and format** under **Framing**. The picture shows the result where the playhead is. Choose **Done** when you are finished, or **No background** to go back to the film alone.
   - Pick a gradient, a picture, your wallpaper or a colour, as for an image. Under **Images**, **The film, blurred** makes a background of the film itself. The project keeps its own copy of the background.
   - **Format** makes the film `16:9`, `1:1` or `9:16`. **Fit** shows it whole. **Fill** makes it larger and cuts what goes past its room: **Placement** chooses the part kept.
   - **Padding**, **Inset**, **Corners** and **Shadow** work as for an image. Inside an inset, the corners of the film follow its curve.
   - Select a zoom to choose what it **Enlarges**: **The film** alone, in its place, or **Everything**, its background included.
10. To give several films the same look, open the menu under **Video profile**, type a **Profile name** and choose **Save**. In the next film, pick the profile in the same menu. It brings the background, the format, the pointer and the export settings of the first film, never its cuts, masks, crop, drawings, zooms or sounds.
    - Picking a profile is one step for **Undo**. A film recorded without a pointer to draw gets the rest.
    - When the film no longer looks like its profile, KeenShot says so. **Update** replaces the settings of the profile with those of the film, and can't be undone. **New profile…** keeps them under another name instead. Pick the profile again to go back to it.
    - The buttons beside a name rename, duplicate or delete it. A deleted profile doesn't come back. Your other films keep the settings they have, even when their profile changes or is deleted.
    - A profile stays on this PC. The wallpaper it asks for is the one this PC has when you pick it.
11. To paste one picture of the film elsewhere, go to its moment and choose **Copy the picture shown**. It has the full size of the film, with its masks, drawings, framing and background.
12. To add a sound, go to the moment it should start, then choose **Music…** or **Voice…** under **Music and voices**. KeenShot reads MP3, M4A, AAC, WAV and FLAC files, up to 30 minutes each, and the project keeps its own copy.
    - To say it now, choose **Record a voice**, then speak while the film plays without its sound. Choose **Finish**, or let the film end: your voice starts where the ruler was. **Cancel** keeps nothing. KeenShot listens to the microphone chosen for recordings, and only until then.
    - Each sound is a block under the timeline. Drag it to move it. Pull its edges to choose the part that plays. Set its **Level (%)**, **Fade in** and **Fade out** beside the picture.
    - A sound keeps its start on the same picture, then plays on through the cuts and the changes of speed. If you remove that picture, the sound starts at the join, or leaves the film when nothing follows. KeenShot tells you before you cut.
    - The music goes down under a voice. **Music left (%)** sets how much of it stays. To lower it elsewhere, under a sentence of the take for example, select the passage and choose **Lower the music**.
    - Select an added voice to find **Clean up the voice**, as for a track.
13. Choose **Export…**, then MP4 or GIF. Check the length, size and estimated weight, which follow the settings below. For an MP4, KeenShot works the weight out from a few seconds of the film, which takes a moment. The export is a new file with the cuts, speeds, masks, drawings, framing, background and one mixed track, or no sound for a GIF.
    - The progress shows at the bottom of the window. Go on playing and editing the film: the copy is the film as it was when you started. **Cancel** there leaves no file behind.
    - Hiding or removing more of the take than the copy does stops the export: a mask, a silence, a muted passage or track, a tighter framing or a cut. Export again to get a copy without what you hid.
    - Turn on **Close after success** to finish: KeenShot then asks what to do with the draft. The window stays open if the export fails or if you changed something meanwhile. Closing it yourself stops the export, after a warning.
    - For an MP4, **Size** goes from that of the film down to 25%. 4K, 1080p and 720p count the shorter side, so a vertical film has them too. **Frames per second** can be lower than in the film. An export is never larger or faster than its film.
    - **Quality** keeps the picture as sharp from start to end and advises a bit rate for this film: a still screen takes less than a lively one. The size and the frames per second set the most it can take. Type a **Bit rate (Mbit/s)** to set it yourself, from 0.1 to 100, and choose a quality to go back.
    - If this PC can't write the MP4 you ask for, such as 4K at 120 frames per second, KeenShot says so before the export and offers a smaller size, a lower rate or a GIF. Pick one, check the new weight, then export. Masks and silences stay.
    - For a GIF, choose the **Width**, the **Quality** and the **Frames per second**. **Make it lighter** leaves out what doesn't move. The estimated weight doesn't count the quality. A film starts with the GIF settings of your preferences.
    - The project keeps these settings. They aren't steps for **Undo**, except when a video profile brings them.
14. To explain the film in writing, choose **Make a guide…** under **Step by step guide**, then **Make the steps from the clicks**. Each click becomes a numbered step with its picture, a circle where you clicked and a text to complete. The film stays the same.
    - Click a step to open it and change its text. Untick it to leave it out: the others are numbered again, and it keeps its text if you tick it back before you close the window. A guide has up to 200 steps.
    - The picture shows the surroundings of the click. **Frame the picture** lets you draw another part, and **Automatic frame** goes back.
    - Marks are in the list too, unticked and without text. So are the clicks that a mask or the crop hides: if you tick one, its picture is whole, without a circle, and you can't frame it. A click in a passage you cut isn't in the list.
    - **Export as PDF** writes one file. **Export as Markdown** writes a folder with the text and its pictures. The pictures have the masks, crop and drawings of the film, without its zooms or background. If you change the film or the guide before the end, the export stops and leaves nothing: export again.
    - KeenShot can't hide what you type: read the title and the texts again before you share the guide.
15. To show a moment of the film to an agent or to anyone else, choose **Prepare a note…** under **Note to attach**. Type your note, then go to a moment and choose **Add the picture shown**, up to 6 times. KeenShot makes a folder that you attach yourself: it sends nothing, and no agent can read the note from KeenShot.
    - **Keep an area** leaves the rest of a picture out of the note. To add a short passage, select up to 30 seconds on the ruler, then choose **Add the selected passage**. It is silent unless you turn on **With the sound**.
    - Choose **See what leaves…** to look at each file and read the exact text. The files have the masks, silences and framing of the film. **Export the folder** writes these files and nothing else.
    - If you change the film, choose **See what leaves…** again. When the change moves what the pictures show, they leave the note and your text stays.
    - KeenShot can't hide what you type or what you left in a picture, and whoever receives the folder can pass it on. The note goes away when you close the window.

**Masks, crops and silences protect the preview, the copied picture, the exports, the pictures of a guide and the files of a note only.** The project folder and its draft still contain the original picture and sound, and the whole of each added sound. Share the exported file, never the project.

Close the window to keep the draft or save a new project folder. Split marks and solo listening last only for this editing session.

### Manage saved files

Open **Library** from the tray menu to sort, search, convert or drag out files. It only lists the top level of your captures folder.

| Key | History | Library |
| --- | --- | --- |
| `Space` | Preview | Preview or play a GIF |
| `Enter` | Restore a thumbnail | Open in the editor |
| `Ctrl+C` | Copy | Copy |
| `Delete` | Remove the history entry | Move the saved file to the Recycle Bin |

If Windows can't recycle a file, it asks before deleting it permanently.

### Clear history

Open **Preferences › Files and history**. The default is one week. Choose a day to a month, turn history off or select **Clear history**.

**Shortening retention removes older copies immediately.** Clearing history also removes associated image projects, agent captures and feedback. Files you saved separately stay in place.

<details>
<summary>What history stores and how to retry a cleanup</summary>

Under `%APPDATA%\app.keenshot` (see [Store locations](#microsoft-store-version)), `history` holds copies and recognised text. Editable projects in `history-projects` count toward history size and leave with their entries. Agents receive the flattened image. Projects can contain unmasked originals.

KeenShot indexes images locally using your OCR language. Older captures may lack app names. While typing, `Esc` clears the query first, then closes history.

If history won't load, select **Try again**. If cleanup is incomplete, close any program using the files and retry. With history off, KeenShot clears agent captures at startup and exit. Feedback normally stays at least seven days unless you clear it.

</details>

## Preferences

Right-click the tray icon and choose **Preferences**. Changes apply immediately. Launching KeenShot again opens Preferences, or the control bar during a recording.

| To change… | Open |
| --- | --- |
| What clicking the tray icon does or whether KeenShot starts at sign-in | **General** |
| Global shortcuts or editor keys | **Shortcuts** |
| Automatic copying, saving, editing or pinning | **After capture** |
| Thumbnail position, size, timeout or pin borders | **Thumbnail** |
| Image format, scaling, pointer, border or text recognition | **Captures** |
| Video, GIF, sound or keystrokes | **Recording** |
| Drawing tools and toolbar | **Editor** |
| Save folder, filenames, retention or link commands | **Files and history** |
| Agent access and sensitive information | **AI agents** |

Choose PNG, JPEG, WebP or AVIF. Preview filenames with dates, app names or window titles. If a name is taken, KeenShot adds a number such as ` (2)`. Choose a folder outside KeenShot's private and temporary folders. If the folder you chose disappears, KeenShot doesn't recreate it: choose another.

In Studio development builds, choose **Captures folder**, **Saved projects** and **Video exports** separately under **Files and history**. Choose local folders outside existing projects. Changes leave files and open projects in place. If a saved project is missing from recent projects, reopen the `project.json` shown after saving.

### Updates

The Microsoft Store handles its own updates. With the standalone installer, open **Preferences › About › Check now**. A dot on the tray icon means an update is available. Choose **Download** to open the installer link.

<details>
<summary>Automatic checks and local settings</summary>

KeenShot checks keenshot.app shortly after launch and daily, with GitHub as a fallback. It sends the app version. The site counts checks anonymously by country without storing your IP address. Turn off **Preferences › General › Updates** for manual checks only.

Settings are in `%APPDATA%\app.keenshot\settings.json` unless the Store uses its own folder.

</details>

## Microsoft Store version

Install one version at a time. Follow these steps to keep your data when switching from the standalone installer.

1. In Windows **Settings › Apps › Installed apps**, uninstall KeenShot. Leave **Delete the application data** unchecked.
2. Install KeenShot from the [Microsoft Store](https://apps.microsoft.com/detail/9MXDQK16N8X6) and open it.
3. Check your settings and history. Reconnect Claude Code or Codex if you used them.

The Store version uses its own data folder if one already exists. Otherwise it reuses your standalone data. It makes no network requests. To edit a file, use **Open a file in the editor** from the tray menu. The Explorer shortcut and `keenshot --edit` are unavailable.

**Before uninstalling the Store version**, save anything you need from history and disconnect agents. Windows removes the Store's own data folder and command alias. It leaves standalone data and agent configuration entries in place.

<details>
<summary>Data folders, startup and command aliases</summary>

- The Store checks `%LOCALAPPDATA%\Packages\<KeenShot's package>\LocalCache\Roaming\app.keenshot` first, then `%APPDATA%\app.keenshot`. If neither exists, it creates the first folder.
- If Task Manager disabled **Start when I sign in**, re-enable it in **Startup apps** there. An organisation policy may prevent changes.
- Windows registers `keenshot://` and the `keenshot-cli` alias at install time. Check **Settings › Apps › Advanced app settings › App execution aliases** if the command is missing.
- Store connections use `keenshot-cli mcp` by name so they survive updates. If an older connection uses a full path, disconnect and reconnect it. The Store has no **Add to PATH**, and `keenshot-cli path` returns `failed`.

</details>

## Troubleshooting

| Problem | Try this |
| --- | --- |
| No icon near the clock | In Windows, open **Settings › Personalization › Taskbar › Other system tray icons** and enable KeenShot. |
| Print Screen opens another app | Follow the first-launch instructions to free the key or choose another shortcut in **Preferences › Shortcuts**. |
| A capture is black | Try the compatible capture method in Preferences. Protected content can still appear black. |
| Text capture or search doesn't work | Install an OCR language in Windows **Settings › Time & language › Language & region**. Select it in **Preferences › Captures › Text**. |
| A thumbnail closed too soon | Press `Ctrl+Shift+6` or open [History](#history-and-library) with `Ctrl+Alt+H`. |

## Feedback with any agent or chat

Press `Q` in the editor. Click a point or drag around an area, type a note and press `Enter`. Use `Shift+Enter` for a new line or `Esc` to leave the note. The image shows numbers. The **Feedback** list holds the text.

**Review the image and notes before sharing.** Feedback includes the app, window title and text read under each note. Apply masks yourself. Automatic agent masking doesn't cover feedback.

- **Web chat:** Clear the selection, press `Ctrl+C` and paste the numbered image into the chat. Then choose **Copy for the agent** and paste the notes. A web chat can't open the local paths in the text.
- **Agent with local file access:** Paste **Copy for the agent** into the conversation. The agent can open the annotated image and its matching original with your masks applied.
- **Connected agent:** Ask it to read your feedback. If it is already waiting, **Send to the agent** delivers open notes and the annotated image to all waiting agents. Check the status message to see whether KeenShot sent or copied the feedback.

Replies appear under each note. Click a before-and-after pair to compare, then choose **Mark as done** or **Open again**. Use **Open**, **Done** or **All** to filter notes. Save a project to keep editing them later.

## AI agents and keenshot-cli

You can [share numbered notes](#feedback-with-any-agent-or-chat) without granting screen access. Enable access only if you want an agent or script to capture, record, search history or reply inside KeenShot.

### Privacy

**Access is off by default.** Once enabled, any program running under your Windows account can use it. Other accounts and PCs can't. An agent can see screens, covered windows, history images and feedback. Its provider may receive what it reads.

KeenShot shows a message for unattended captures, labels agent entries **Agent** in history and keeps recording controls visible. You can stop or discard a recording yourself. Agent recordings never include your microphone or a keystroke overlay.

**Hide sensitive information sent to agents** is on by default. It masks detected values in agent screenshots and text results. **Recordings, feedback, app names and window titles are outside this protection.** An agent with file access can still open your original files.

[See what KeenShot masks for agents](AUTOMATION.md#exactly-what-gets-masked).

### Connect an agent

1. Open **Preferences › AI agents** and turn on **Allow AI agents**.
2. Under **Connect an agent**, choose **Connect** beside Claude Code, Codex or OpenCode. Review and confirm the command. This applies across projects.
3. Start a new agent session. Try asking it to wait for your next feedback.

When finished, choose **Turn off AI agents** in the tray menu. This cancels pending requests and discards any active agent recording. If the setting can't be saved, check it again after restarting KeenShot.

For another agent, choose **Copy the configuration**. See [connection and removal instructions](AUTOMATION.md#client-setup) if you need help.

### Run commands in a terminal

`keenshot-cli` is KeenShot's command-line tool. With the standalone installer, choose **Preferences › AI agents › Advanced › Add to PATH** so Windows can find it. Open a new terminal. Store users can skip setup.

See [terminal commands](AUTOMATION.md#terminal-commands) to check the connection and take a first capture.

### MCP server

Agents use the Model Context Protocol (MCP) to call KeenShot tools. Your connected agent starts the server automatically. See [available tools](AUTOMATION.md#mcp-server).

## Link commands

Use `keenshot://` links to launch actions from scripts or other apps. They can start KeenShot but return no result.

**Any web page can request these actions once you enable them.** Links can capture your screen, change the clipboard, scroll a window, toggle desktop icons or open local files. Leave them off unless needed.

To enable them, open **Preferences › Files and history › Allow link commands**.

[Browse all link commands and parameters](AUTOMATION.md#link-commands).
