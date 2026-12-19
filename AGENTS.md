# KeenShot

Screen capture, annotation and recording app for Windows 11. Source available under FSL-1.1-MIT, offline, no account; only the update check is counted, anonymously.

## Stack

- Shell: Tauri 2 (Rust core, system WebView2). Target: Windows 11 only.
- UI: React 19, TypeScript, Vite, Tailwind CSS 4, pnpm.
- Core: Rust. It is the only layer that calls Windows APIs; the UI sends typed commands and renders.

## Commands

Standard pnpm and cargo invocations (`pnpm tauri dev`, `pnpm tauri build`, `cargo test` in `src-tauri/`). What differs:

- `pnpm check` runs `cargo fmt --check`, `cargo clippy` and `tsc --noEmit`, then `cargo test`: run it before calling any change done.
- A Rust change is done only when `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` pass in `src-tauri/`; a `Cargo.lock` change also needs `cargo audit` with no vulnerability.
- From Git Bash, `pnpm tauri dev` may not start the UI server. Run `pnpm dev` and, in `src-tauri/`, `cargo run` separately.
- Built UI under the production CSP, debug traces kept: `pnpm build`, then `cargo run --features tauri/custom-protocol` in `src-tauri/`.
- `pnpm pack:msix` builds the release exes, without the installer, and packs the Microsoft Store package into `src-tauri/target/msix/`. Steps in `.agents/rules/release.md`.
- Debug-only launch variables (`KEENSHOT_DEV_*`) are in `.agents/rules/verify.md`.

## Universal Rules

- This repository is public: code, comments, commits, `README.md`, this file and rule files in English. **NEVER** write an absolute local path, a personal name or a personal email into a tracked file.
- `docs/` is private, gitignored and in no Git repository; its documents are in French. **NEVER** `git add -f` it or copy its content into a tracked file. Test screenshots go in the brief's `captures/` folder.
- A finished brief, proposal or review moves to `docs/.archive/` under the same path, even when a skill says to delete it. Read the archive only when the owner asks. Do not work on a brief in a Git worktree: it has no `docs/`.
- Commit and push only when the owner asks. Running `/ship:ship` on a spec, or `/piloter-taches` with or without `--auto`, is that request for the spec's branch: commit and push each task there without asking again, and with `--auto`, open its pull request at the end. Never push `main`, create a remote or publish a release without an explicit request in the session. Otherwise leave the changes in the working tree and say what is ready.
- Before any push, `node scripts/public-check.mjs` passes: no `docs/` file, no path of this machine or term of `.git/info/private-terms` (untracked, one per line), and only GitHub `noreply` identities in the history, except the already public commits of `scripts/public-check-exempt.txt` (a hash goes there only with the owner's yes). The CI and the local `.git/hooks/pre-push` run it. Never override the local `user.name` or `user.email`.
- Ship only permissively licensed dependencies: MIT, Apache-2.0, BSD, ISC, 0BSD, Zlib, Unicode-3.0, CC0-1.0, BSL-1.0, and MPL-2.0 if unmodified. No GPL, LGPL or AGPL. Build-only tools are exempt.
- Original work only: never reuse another product's assets, text or UI copy, and never name a competing app in code, UI strings or public docs. Naming dependencies and platforms is fine.
- At runtime, the app makes no network request except the daily update check (`updates.rs`), which the `updates` setting turns off. Never add another.
- Every user-facing string exists in `src/i18n/en.json` and `fr.json`. Never hardcode one.
- A change to a `keenshot://` command, a user-facing feature or a shortcut updates `USAGE.md` in the same commit; a change to the `.keenshot` format updates `FORMAT.md`.
- A change to a user-facing feature, a shortcut or a release also needs the private site (`../../keenshot-site`) updated: end the task by asking the owner, with what to change page by page (`.agents/rules/release.md`, "Website"), and edit the site only after that yes. Read `../../keenshot-site/AGENTS.md` before editing it.

## Rules

Detailed rules live in `.agents/rules/` (local, not published); read the relevant file before acting. Link each new file here.

- **Tauri** - [.agents/rules/tauri.md](.agents/rules/tauri.md) - Official doc page to check before auditing or changing the Tauri layer, plus its security constraints
- **Rust** - [.agents/rules/rust.md](.agents/rules/rust.md) - Panics in commands, panic strategy, Win32 resource ownership and WebView input in `src-tauri/`
- **Verify** - [.agents/rules/verify.md](.agents/rules/verify.md) - Launch, drive and restore the app when checking a change in it
- **Release** - [.agents/rules/release.md](.agents/rules/release.md) - Where the version number lives, patch or minor, how a release is prepared, and which site pages to bring up to date
