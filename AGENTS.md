# KeenShot

Screen capture, annotation and recording app for Windows 11. Open source, offline, no account, no telemetry.

## Stack

- Shell: Tauri 2 (Rust core, system WebView2). Target: Windows 11 only.
- UI: React 19, TypeScript, Vite, Tailwind CSS 4, pnpm.
- Core: Rust. It is the only layer that calls Windows APIs; the UI sends typed commands and renders.

## Commands

Standard pnpm and cargo invocations (`pnpm tauri dev`, `pnpm tauri build`, `cargo test` in `src-tauri/`). What differs:

- From Git Bash, `pnpm tauri dev` may not start the UI server. Run `pnpm dev` and, in `src-tauri/`, `cargo run` separately.
- Debug builds only: `KEENSHOT_DEV_OPEN=preferences,select,wait,fullscreen` opens surfaces and starts capture modes at launch, in that order (`overlay` dims the screens for three seconds, then dismisses itself; `select` leaves the selection open; `bar` opens the capture bar; `editor` opens a selection for the editor; `clipboard` opens the clipboard's image in the editor; `menu` opens the tray menu; `record` opens the recording's start panel, `recordscreen` records the screen under the pointer, `stop` stops the recording; `scroll` opens the selection of a scrolling capture, `done` ends it; `history`, `library` and `welcome` (the first launch, also opened by any launch until it is finished) open them; `wait` pauses five seconds; a mode name of `modes::Mode` starts it), and each surface command is printed to stderr. `KEENSHOT_DEV_CAPTURABLE=1` makes the surfaces visible to screenshot tools. `KEENSHOT_DEV_SAVE=<folder>` writes each capture to `capture.png` there. `keenshot --edit <file>` opens a file in the editor (a video in the retouch), in the running KeenShot if there is one.
- To check the built UI under the production CSP with those traces: `pnpm build`, then `cargo run --features tauri/custom-protocol` in `src-tauri/`.

## Universal Rules

- This repository is public. Write code, comments, commit messages, `README.md`, this file and rule files in English.
- `docs/` is private, gitignored, and has its own nested Git repository. Its documents are written in French. Briefs live in `docs/brief/<name>/` (`brief.md`, `tasks.md`), proposals in `docs/proposals/`.
- **NEVER** run `git add -f` on anything under `docs/`, and never copy its content into a tracked file.
- **NEVER** write an absolute local path, a personal name or a personal email address into a tracked file.
- Commit task progress (ticked checkboxes in `tasks.md`, rows in `trace.md`) with `git -C docs`, never in this repository.
- Do not delete a finished brief folder, and do not work on a brief in a Git worktree: a worktree has no `docs/`.
- Commit with the repository's local Git identity: never override `user.name` or `user.email`, never add `Co-Authored-By` or AI attribution.
- **NEVER** create a remote, push or publish a release without the owner's explicit request; this overrides the workspace rule to push at the end of a task. Before any push, `git ls-files docs` must print nothing and `git log --format="%an %ae"` must show only the handle and the GitHub `noreply` address.
- Ship only permissively licensed dependencies: MIT, Apache-2.0, BSD, ISC, 0BSD, Zlib, Unicode-3.0, CC0-1.0, BSL-1.0, and MPL-2.0 if unmodified. No GPL, LGPL or AGPL. Build-only tools are exempt.
- Original work only: never reuse another product's assets, text or UI copy, and never name a competing app in code, UI strings or public docs. Naming dependencies and platforms is fine.
- At runtime, the app makes no network request except the update check, which the user can turn off.
- Every user-facing string exists in French and English. Never hardcode one.

## Rules

Detailed rules live in `.agents/rules/`; read the relevant file before acting. None yet: link each new file here.
