# KeenShot

Screen capture, annotation and recording app for Windows 11. Source available under FSL-1.1-MIT, offline, no account, no telemetry.

## Stack

- Shell: Tauri 2 (Rust core, system WebView2). Target: Windows 11 only.
- UI: React 19, TypeScript, Vite, Tailwind CSS 4, pnpm.
- Core: Rust. It is the only layer that calls Windows APIs; the UI sends typed commands and renders.

## Commands

Standard pnpm and cargo invocations (`pnpm tauri dev`, `pnpm tauri build`, `cargo test` in `src-tauri/`). What differs:

- From Git Bash, `pnpm tauri dev` may not start the UI server. Run `pnpm dev` and, in `src-tauri/`, `cargo run` separately.
- Built UI under the production CSP, debug traces kept: `pnpm build`, then `cargo run --features tauri/custom-protocol` in `src-tauri/`.
- `keenshot --edit <file>` opens a file in the editor (a video in the retouch), in the running KeenShot if there is one.
- `keenshot://<command>` links drive any build; the list is in `USAGE.md`, "Link commands".

Debug builds only, to check a change without the tray icon (each surface command is printed to stderr):

- `KEENSHOT_DEV_OPEN=a,b,…` runs these names at launch, in order. Source of truth: the `match` in `src-tauri/src/main.rs`.
  - Surfaces: `select`, `bar`, `editor`, `clipboard`, `menu`, `preferences`, `history`, `library`, `welcome`.
  - Flows: `overlay` (dims for 3 s, then dismisses), `record`, `recordscreen`, `stop`, `scroll`, `done`, `wait` (5 s), or any `modes::Mode` name.
  - The welcome opens at every launch until the first launch is finished.
- `KEENSHOT_DEV_CAPTURABLE=1` makes the surfaces visible to screenshot tools.
- `KEENSHOT_DEV_VERSION=<version>` makes the update check compare the latest release with that version instead of the running one, so `0.1.0` gets the update offered.
- `KEENSHOT_DEV_SAVE=<folder>` writes each capture to `capture.png` there. `KEENSHOT_DEV_MIC_STOP=<seconds>` makes the microphone fail that long after it starts, as an unplugged one does.

## Website

The showcase site (https://keenshot.app) lives in its own private repository, checked out next to this one at `../../keenshot-site`; its `AGENTS.md` and `README.md` say where each page's content is. A change to a user-facing feature, a shortcut or a release also needs the site updated, on every page it touches: end the task by asking the owner to update the site, with what to change page by page (`.agents/rules/release.md`, "Website"), and edit the site only after that yes.

## Universal Rules

- This repository is public. Write code, comments, commit messages, `README.md`, this file and rule files in English.
- `docs/` is private, gitignored, and has its own nested Git repository. Its documents are written in French. Briefs live in `docs/brief/<name>/` (`brief.md`, `tasks.md`, `trace.md`), proposals in `docs/proposals/`. Screenshots taken to test or prove a change go in the brief's `captures/` folder, never at its root.
- **NEVER** run `git add -f` on anything under `docs/`, and never copy its content into a tracked file.
- **NEVER** write an absolute local path, a personal name or a personal email address into a tracked file.
- **NEVER** commit, in this repository or in `docs/`, until the owner asks for it once the changes are finished; this overrides the workspace rule to commit at the end of a task and any skill that commits each finished step. Leave the changes in the working tree and say what is ready to commit.
- Commit task progress (ticked checkboxes in `tasks.md`, rows in `trace.md`) with `git -C docs`, never in this repository.
- Never leave the shell inside `docs/` (`cd docs`): reach it with `git -C docs` and full paths. `docs/` is a Git repository of its own, so the session trace hook would write its ledger to `docs/.claude/` instead of the project's `.claude/`.
- Do not delete a finished brief folder, and do not work on a brief in a Git worktree: a worktree has no `docs/`.
- Commit with the repository's local Git identity: never override `user.name` or `user.email`, never add `Co-Authored-By` or AI attribution.
- **NEVER** create a remote, push or publish a release without the owner's explicit request; this overrides the workspace rule to push at the end of a task. Before any push, `git ls-files docs` must print nothing and `git log --format="%an %ae"` must show only the handle and the GitHub `noreply` address.
- Ship only permissively licensed dependencies: MIT, Apache-2.0, BSD, ISC, 0BSD, Zlib, Unicode-3.0, CC0-1.0, BSL-1.0, and MPL-2.0 if unmodified. No GPL, LGPL or AGPL. Build-only tools are exempt.
- Original work only: never reuse another product's assets, text or UI copy, and never name a competing app in code, UI strings or public docs. Naming dependencies and platforms is fine.
- At runtime, the app makes no network request except the daily update check (`updates.rs`), which the `updates` setting turns off. Never add another.
- Every user-facing string exists in `src/i18n/en.json` and `src/i18n/fr.json`. Never hardcode one.
- A change to a `keenshot://` command or the `.keenshot` project format updates `USAGE.md` ("Link commands") or `FORMAT.md` in the same commit. A change to a user-facing feature or shortcut updates `USAGE.md` too.

## Rules

Detailed rules live in `.agents/rules/`; read the relevant file before acting. Link each new file here.

- **Tauri** - [.agents/rules/tauri.md](.agents/rules/tauri.md) - Official doc page to check before auditing or changing the Tauri layer, plus its security constraints
- **Verify** - [.agents/rules/verify.md](.agents/rules/verify.md) - Launch, drive and restore the app when checking a change in it
- **Release** - [.agents/rules/release.md](.agents/rules/release.md) - Where the version number lives, patch or minor, how a release is prepared, and which site pages to bring up to date
