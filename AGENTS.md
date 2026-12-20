# KeenShot

Screen capture, annotation and recording app for Windows 11. Source available under FSL-1.1-MIT, offline, no account; only the update check is counted, anonymously.

## Stack

- Shell: Tauri 2 (Rust core, system WebView2). Target: Windows 11 only.
- UI: React 19, TypeScript, Vite, Tailwind CSS 4, pnpm.
- Core: Rust. It is the only layer that calls Windows APIs; the UI sends typed commands and renders.

## Commands

Standard pnpm and cargo invocations (`pnpm tauri dev`, `pnpm tauri build`, `cargo test` in `src-tauri/`). What differs:

- Per task, run the affected tests or a warm `pnpm check` (target under 15 seconds for the default Rust suite). Read the local Verify rule first for any desktop check. Reuse evidence only for identical inputs.
- Name automated codec tests `media_e2e_*` and mark them `#[ignore = "run with pnpm check:media"]`. The dedicated command selects this prefix only. Never run all ignored tests together. Some require manual input or private fixtures.
- At milestones and in CI run `pnpm check` (Rust formatting, clippy on all targets with warnings denied, TypeScript, default Rust and Node tests), `pnpm build` and `pnpm check:media` (real codecs, exports and privacy). Run affected heavy checks earlier when their contracts change. Interactive fixtures stay separate. A `Cargo.lock` change also needs a clean `cargo audit`.
- From Git Bash, `pnpm tauri dev` may not start the UI server. Run `pnpm dev` and, in `src-tauri/`, `cargo run` separately.
- Built UI under the production CSP, debug traces kept: `pnpm build`, then `cargo run --features tauri/custom-protocol` in `src-tauri/`.
- `pnpm pack:msix` builds the release exes, without the installer, and packs the Microsoft Store package into `src-tauri/target/msix/`. Steps in `.agents/rules/release.md`.
- Debug-only launch variables (`KEENSHOT_DEV_*`) are in `.agents/rules/verify.md`.

## Universal Rules

- This repository is public: code, comments, commits, `README.md`, this file and rule files in English. **NEVER** write an absolute local path, a personal name or a personal email into a tracked file.
- `docs/` is private, gitignored and in no Git repository; its documents are in French. **NEVER** `git add -f` it or copy its content into a tracked file. Test screenshots go in the brief's `captures/` folder.
- Start each proposal with `PROPOSAL.md` only. Ship keeps one adjacent `trace.md` for multi-session work (status, next action, blockers, evidence). Link existing evidence instead of adding progress reports. Keep pilot journals in the Git directory. Create folders only with their first file.
- Reuse existing checks first. Keep permanent tests beside their owners. Only when needed, put private reusable tools in `essais/windows/` and temporary tools in `essais/<proposal-directory-name>/`. Record their purpose and replacement condition in the trace. Shared checks must work after archiving a proposal.
- Isolate each run. After evidence review, trash only its disposable outputs. Preserve required captures, replay inputs, open failures and interrupted work. At closure verify equivalent coverage and remaining callers before proposing removal of temporary tools. Never clean user data or a whole working directory.
- A finished brief, proposal or review moves to `docs/.archive/` under the same path, even when a skill says to delete it. Read the archive only when the owner asks. Do not work on a brief in a Git worktree: it has no `docs/`.
- Commit and push only when the owner asks. Running `/ship:ship` on a spec, or `/piloter-taches` with or without `--auto`, is that request for the spec's branch: commit and push each task there without asking again, and with `--auto`, open its pull request at the end. Never push `main`, create a remote or publish a release without an explicit request in the session. Otherwise leave the changes in the working tree and say what is ready.
- Before any push, `node scripts/public-check.mjs` passes: no `docs/` file, no path of this machine or term of `.git/info/private-terms` (untracked, one per line), and only GitHub `noreply` identities in the history, except the already public commits of `scripts/public-check-exempt.txt` (a hash goes there only with the owner's yes). The local `.git/hooks/pre-push` runs it on every commit the remote does not have; the CI runs it on the whole history on Linux, where only `docs/` and the identities are checked, since this machine's paths and `.git/info/private-terms` exist only here. Never override the local `user.name` or `user.email`.
- Ship only permissively licensed dependencies: MIT, Apache-2.0, BSD, ISC, 0BSD, Zlib, Unicode-3.0, CC0-1.0, BSL-1.0, and MPL-2.0 if unmodified. No GPL, LGPL or AGPL. Build-only tools are exempt.
- Original work only: never reuse another product's assets, text or UI copy, and never name a competing app in code, UI strings or public docs. Naming dependencies and platforms is fine.
- At runtime, the app makes no network request except the daily update check (`updates.rs`), which the `updates` setting turns off. Never add another.
- Every user-facing string exists in `src/i18n/en.json` and `fr.json`. Never hardcode one.
- Before editing or reviewing README.md, USAGE.md, AUTOMATION.md or FORMAT.md, load and follow [keenshot-docs](.agents/skills/keenshot-docs/SKILL.md). Update the relevant document in the same commit: current user tasks and shortcuts in USAGE.md, link commands, CLI and MCP reference in AUTOMATION.md, project format in FORMAT.md. Keep release history in the website changelog and GitHub release notes. This repo has no CHANGELOG.md.
- A change to a user-facing feature, a shortcut or a release also needs the private site (`../../keenshot-site`) updated: end the task by asking the owner, with what to change page by page (`.agents/rules/release.md`, "Website"), and edit the site only after that yes. Read `../../keenshot-site/AGENTS.md` before editing it.

## Change → required check

The table lists mandatory evidence by milestone. During each task check the affected contracts and record any outstanding milestone checks. `pnpm check` runs in the CI's `lint` and `test` jobs on every pull request; "PC only" means no CI job replays it, so the result is reported with its evidence. "The dev app" is a debug build launched and driven as the local verify rule says.

| Change | Required check | Scope | Where |
| --- | --- | --- | --- |
| Rust core (`src-tauri/src/`) | `pnpm check`; exercise changed behaviour at its owning boundary, applying the gate below | Whole crate; the test targets the behaviour | CI |
| `#[tauri::command]` or capability | `pnpm check`; the command listed in `build.rs`; the capability no wider than the surface needs; the command called from the dev app | Command and the surfaces that call it | CI, the dev app PC only |
| UI and user-facing strings (`src/`) | `pnpm check`, `pnpm build`; the string in `en.json` and `fr.json`; `USAGE.md` for changed tasks or shortcuts; the surface seen in the dev app | Changed surfaces | CI, the dev app PC only |
| `.keenshot` format | `FORMAT.md` in the same commit; a test that reads a file written before the change | Format reader and writer | CI |
| History and user data | A Rust test of the path (clear, remove, restart, retention); never run against the installed app's data | History, settings, captures, projects | CI |
| Privacy and public files | `node scripts/public-check.mjs`; the diff read for absolute paths, personal names and `docs/` content | Every tracked file and the history | `docs/` and identities CI; paths of this machine and private terms PC only (pre-push hook); diff reading PC only |
| Build scripts and deliverable (`scripts/`, `pnpm pack:msix`) | The script run in a throwaway worktree, never in the working copy; the output folder holds only files from that run | Script and its output | PC only |
| CI and checks (`.github/workflows/`, `pnpm check` scripts) | A push to a `ci/**` branch before `main`; the check shown failing on a planted defect | Changed jobs | CI |
| Dependency | Licence in the allowed list; `cargo audit` with no vulnerability for a `Cargo.lock` change | Added or updated packages | `cargo audit` PC only; `cargo-deny`, `pnpm audit`, `pnpm licenses:check` CI |

- Apply the `audit-test` gate before adding or changing any permanent test. Name the observable contract, a credible regression, why the strongest existing owner misses it and how to exercise it without test-only production code. Extend the single owner first. Another layer needs a distinct failure mode. Use disposable measurements for internal optimizations.
- Keep approved regressions beside their owner (Rust `tests` module, `src/**/*.test.mjs` or `scripts/*.test.mjs`). Demonstrate failure for the intended reason before the fix and success after it.
- **Never weaken a contract.** No disabled or narrower assertions, copied results, wider tolerances, timeouts or retries, or lost CI coverage. Consolidate duplicates or replace proven weak checks only with at least as strong coverage. Record the original failure mode, remaining owner and proof.
- Fix intermittent tests at the cause. If inherently unreliable, document the evidence and replacement coverage before removal. Never mask a failure with sleeps, reruns or `RUST_TEST_THREADS`.
- A build that carries the installed identifier (`app.keenshot`: release exes, the installer, the `.msix`) is never launched without an isolated profile. Only a debug build, which keeps its own data folder, is launched to check a change.

## Rules

Detailed rules live in `.agents/rules/` (local, not published); read the relevant file before acting. Link each new file here.

- **Tauri** - [.agents/rules/tauri.md](.agents/rules/tauri.md) - Official doc page to check before auditing or changing the Tauri layer, plus its security constraints
- **Rust** - [.agents/rules/rust.md](.agents/rules/rust.md) - Panics in commands, panic strategy, Win32 resource ownership and WebView input in `src-tauri/`
- **Verify** - [.agents/rules/verify.md](.agents/rules/verify.md) - Local safety rules, debug launch and index of on-demand domain guides
- **Release** - [.agents/rules/release.md](.agents/rules/release.md) - Where the version number lives, patch or minor, how a release is prepared, and which site pages to bring up to date
