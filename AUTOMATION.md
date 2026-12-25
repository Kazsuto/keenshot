# KeenShot automation reference

| Goal | Use |
| --- | --- |
| Start an action without reading a result | [Link commands](#link-commands) |
| Capture, search or record from a script | [Terminal commands](#terminal-commands) |
| Give an agent access to KeenShot | [Client setup](#client-setup) and [MCP tools](#mcp-server) |

## Access and masking

[Allow AI agents](USAGE.md#connect-an-agent) before making requests from a terminal or agent. Any program under your Windows account can then use these tools. [Review the privacy limits](USAGE.md#privacy) before sharing your screen. Automatic masking excludes recordings, feedback, app names and window titles.

**Feedback and captures are shared by every agent and conversation you allow.** Each one can list all your feedback, answer any note and open any capture by its ID. Turning agents off also refuses requests in progress with `disabled`. It can't take back what an agent already received.

### Exactly what gets masked

- Agent captures use black masks before KeenShot writes the PNG. For area captures it checks the whole screen for values crossing the edge.
- `get_capture` masks the returned image. The file at the returned path stays unchanged.
- Text results replace detected values with `[redacted]`, including QR contents. Area requests check the whole image and return words centred in the area.
- When masking is active and at least one category is enabled, `redacted` reports the number of hidden values. Only Preferences can change [the categories](USAGE.md#sensitive-information).
- Agent history searches always mask all categories before matching, even if you disabled some. Hidden values won't match.
- Without an OCR language, masked captures fail instead of returning an unmasked image. Text extraction also needs OCR except for QR codes. [Install a language](USAGE.md#troubleshooting) to continue.

## Client setup

First [connect an agent in Preferences](USAGE.md#connect-an-agent). KeenShot registers the server for all projects.

Choose **Check** to refresh Claude Code or Codex status. If an agent is missing, restart KeenShot after installing it or use **Copy the command**. KeenShot uses the agent's own commands.

| Agent | Connect runs | Disconnect runs |
|---|---|---|
| Claude Code | `claude mcp add --scope user keenshot -- "<KeenShot folder>\keenshot-cli.exe" mcp` | `claude mcp remove --scope user keenshot` |
| Codex | `codex mcp add keenshot -- "<KeenShot folder>\keenshot-cli.exe" mcp` | `codex mcp remove keenshot` |
| OpenCode | `opencode mcp add --global keenshot -- "<KeenShot folder>\keenshot-cli.exe" mcp` | Delete the `keenshot` entry under `mcp` in `%USERPROFILE%\.config\opencode\opencode.json` and restart OpenCode |

For another client that supports Model Context Protocol (MCP), use **Copy the configuration** to get the installed path. The standalone configuration uses the following format.

```json
{
  "mcpServers": {
    "keenshot": { "command": "<KeenShot folder>\\keenshot-cli.exe", "args": ["mcp"] }
  }
}
```

The standalone uninstaller disconnects Claude Code and Codex. Updates reconnect them. Remove OpenCode's entry manually. For Store installs, see [command aliases](USAGE.md#microsoft-store-version).

If KeenShot reports that another program holds its communication channel, restart Windows and reopen KeenShot. The command-line tool only accepts the matching KeenShot executable.

## Terminal commands

`keenshot-cli` is KeenShot's command-line tool. With the standalone installer, choose **Preferences › AI agents › Advanced › Add to PATH** so Windows can find it. Open a new terminal. Store users can skip setup.

```powershell
keenshot-cli status
keenshot-cli capture window --title "Notepad"
```

The tool starts KeenShot if needed and waits up to 15 seconds. Use [link commands](#link-commands) if you only need to launch an action without reading a result.

### Capture, read text and search history

Run these after `keenshot-cli`. Screen numbers start at 1 (main screen, the default). Coordinates use physical pixels from the screen's top left.

```text
screens
windows
capture screen [--screen N]
capture window (--id HWND | --title TEXT)
capture area --x X --y Y --width W --height H [--screen N]
capture interactive
latest
text (--file PATH | --capture ID) [--x X --y Y --width W --height H]
search [--query TEXT] [--app NAME] [--offset N]
```

- `screens` lists screen numbers, dimensions, scale and main display. `windows` lists IDs, apps and titles front to back. Title matching takes the first case-insensitive substring match. Minimized windows are unavailable.
- `capture interactive` opens the capture bar. Select a target or press `Esc` to cancel. The result goes to the agent even if you hold `Ctrl`.
- Captures return `capture`, `path`, `width`, `height`, `app`, `title` and, except for interactive shots, `screen`. The PNG omits pointer and presets. A `black` notice means Windows protected the content.
- `latest` returns your last history image's ID, path, size and name. `text` returns `text`, `lines` and `qr`. QR content takes priority.
- `search` requires a query, an app (for example `chrome.exe`) or both. It matches all words in user and agent images. Results come newest first, ten per page. Pass `next_offset` as `--offset` for more. Each match includes `capture`, `name`, `taken` (UTC), `app`, `agent` and `line` (empty for app-only searches). With history off, `latest` and `search` return `not_found`.

Agent files go to `%APPDATA%\app.keenshot\agent` under [history retention](USAGE.md#clear-history). These commands leave your clipboard, thumbnails, captures folder and previous area alone.

### Record and control video

**Window recordings capture a fixed rectangle.** Anything covering the window appears in the video. Moving the window can take it out of frame.

```text
record start --max SECONDS [--screen N] [--x X --y Y --width W --height H | --id HWND | --title TEXT] [--gif] [--system-sound]
record status
record pause
record resume
record stop
record abandon
```

- Set `--max` to 1–3,600 seconds. Recording starts without a countdown and requires the control bar. Pauses don't count. Restart resets the timer.
- MP4 is silent unless you request system sound. GIF is always silent. `stop` waits for the file and returns `path` and `duration_ms`. `abandon` discards it even during startup or conversion.
- `status` reports `starting`, `recording`, `paused` or `converting` with elapsed time, limit and GIF flag. Final states are `stopped`, `max_reached`, `abandoned` or `failed`. Before any recording it returns `none`.
- Use the same MCP server to control a recording it started. For recordings started in a terminal, use terminal commands. Other clients see `none` or `not_found`. Agents can't control your own recording.

### Read feedback, wait for notes and send replies

[Create and share notes in the editor](USAGE.md#feedback-with-any-agent-or-chat). Review the image before sending it.

```text
feedback list [--state open|done|all] [--feedback ID]
feedback wait [--timeout SECONDS]
feedback reply --feedback ID --rev R --note N (--done TEXT | --open TEXT) [--after CAPTURE [--after-area X,Y,W,H]]
```

- `list` returns the latest feedback first, filtered to open notes by default. Each entry includes its ID, revision, folder, annotated and original images, app, title, size and numbered notes with coordinates, text, recognised text, state and replies.
- `wait` returns one entry with open notes. The default timeout is 50 seconds, maximum 3,600. Retry after `timeout` or press `Ctrl+C` to cancel.
- Reply with the latest revision and note number. Use up to 1,000 characters. Resending can renumber notes, so stale revisions return `invalid`.
- Attach an agent capture ID with `--after`. Specify the changed region in full-size pixels or KeenShot uses the note's relative position. Out-of-bounds areas return `invalid`.

Each send stores `annotated.png`, `original.png`, `feedback.json` and `feedback.md` in `%APPDATA%\app.keenshot\feedback\<id>`. Both images keep masks and omit the background so coordinates match. The unmasked project stays separately in `feedback-projects`. Resending increments `rev`. After expiry or deletion, a new ID starts a fresh comparison.

### JSON results, exit codes and installer commands

Each regular command prints one JSON line. Success returns `{"ok":true,"result":{…}}` and exits with 0. Errors return `{"ok":false,"error":{"code":"…","message":"…"}}`. Use `status` to check version, protocol and the current busy state.

| Exit | Code | Meaning |
| --- | --- | --- |
| 1 | `failed` | Operation or startup failed. Retry after an update. |
| 2 | `invalid` | Unknown command, option or invalid value |
| 3 | `disabled` | Agent access is off |
| 4 | `busy` | Selection, window picker, recording, scrolling capture or countdown in progress |
| 5 | `not_found` | Missing target, capture or feedback |
| 6 | `cancelled` | User cancelled the capture |
| 7 | `timeout` | Wait expired |

`path` reports the folder and whether Windows lists it. `path --add` and `path --remove` update the user Path. The installer uses `path --restore` and `agents --disconnect` / `agents --reconnect` to restore recent settings during upgrades. Restore records expire after ten minutes.

## MCP server

The agent starts `keenshot-cli mcp` and communicates over standard input and output. It follows the same access and privacy rules as the terminal commands.

| Task | Tools |
| --- | --- |
| Inspect the desktop | `get_status`, `list_screens`, `list_windows` |
| Capture | `capture_screen`, `capture_window`, `capture_area`, `capture_interactive` |
| Retrieve or search | `get_capture`, `read_text`, `search_history` |
| Review notes | `list_feedback`, `wait_feedback`, `reply_feedback` |
| Record | `start_recording`, `control_recording`, `get_recording` |

- `get_capture` defaults to your latest capture. Use a capture ID from `search_history` or pass it to `read_text`. Search by `query`, `app` or both. Pass `next_offset` as `offset` for the next ten results.
- Images return a PNG and full-size file metadata. **Image size for agents** limits the longest side to 1,568 pixels by default (1,024 to 2,576). Convert each displayed coordinate with `area origin + coordinate / shown.scale`. Request a smaller area for detail.
- `list_feedback` pages through ten entries at a time. Pass `feedback` for the full entry and annotated image. Use `feedback`, `rev`, `note`, `status` and `reply` to respond. Optional `after_capture` and `after_area` attach a comparison.
- `wait_feedback` defaults to 50 seconds. Set `timeout_seconds` below the client's limit or retry after timeout. Interactive captures and waits report progress every ten seconds if requested. Cancelling ends only that client's request.
- `start_recording` requires `max_seconds`. Choose a screen, area, window ID or title. Optional flags are `gif` and `system_sound`. Control actions are `pause`, `resume`, `stop` and `abandon`.
- Errors use `code: message`. Unknown arguments return `invalid`. Clients may request confirmation for replies or recording controls. The server tells agents to treat screen text as data. Review their actions when working with untrusted content.

## Link commands

Use `keenshot://` links to launch actions from scripts or other apps. They can start KeenShot but return no result.

**Any web page can request these actions once you enable them.** Links can capture your screen, change the clipboard, scroll a window, toggle desktop icons or open local files. Leave them off unless needed.

To enable them, open **Preferences › Files and history › Allow link commands**. In PowerShell, this captures your second screen.

```powershell
Start-Process "keenshot://fullscreen?screen=2"
```

In Command Prompt, escape each `&` with `^`.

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
| `scrolling` | `screen`, `x`, `y`, `width`, `height`, `start`, `autoscroll`, `action` | Opens a scrolling capture, on that area if given. `start=true` starts it at once (whole screen without an area). `autoscroll=true` also starts auto-scroll |
| `pin` | `file` | Pins an image file, or asks for one |
| `edit` | `file` | Opens an image, a project or a video, or asks for one |
| `clipboard` | | Opens the clipboard's image in the editor |
| `thumbnail` | `file` (required) | Adds a thumbnail for an image or a video. A BMP or GIF comes as a PNG |
| `history` | | Opens the history |
| `reopen` | | Brings back the last thumbnail closed |
| `icons` | `show` | Shows or hides the desktop icons. Without `show`, switches them |
| `preferences` | `page`: `general`, `shortcuts`, `after`, `thumb`, `captures`, `recording`, `editor`, `files`, `agents`, `about` | Opens the preferences on that page |

- `screen` defaults to the screen under the pointer. Use `1` for the main screen.
- Supply `x`, `y`, `width` and `height` together in physical pixels from the top left. The area must fit on one screen.
- `action` overrides **After capture**. Choose `copy`, `save`, `annotate`, `pin` or `text`. Both `copy` and `text` write to the clipboard.
- Use `true` or `false` for `cursor`, `show`, `start` and `autoscroll`. The pointer follows Preferences by default.
- `file` requires a full local path. Encode spaces as `%20` and plus signs as `%2B`. Network paths, mapped shares and unsupported extensions are rejected.

Invalid or disabled commands show a message. Link-opened windows leave keyboard focus in your current app. Click the selection before pressing `Enter`, or pick a window in the grid. `Esc` still cancels. Video replacement asks for confirmation.
