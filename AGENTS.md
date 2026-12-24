# KeenShot

Screen capture, annotation and recording app for Windows 11. Source available under FSL-1.1-MIT, offline, no account; only the update check is counted, anonymously.

**Stack:** Tauri 2, Windows 11 only. The Rust core is the only layer that calls Windows APIs; the React UI sends typed commands and renders.

## Read before acting

Read the matching file in full before the task it covers. `.agents/rules/` and `.agents/styles/` are local, not published. Link each new rule file here.

| Before you… | Read |
| --- | --- |
| Audit or change the Tauri layer (command, capability, window, CSP, installer) | [tauri.md](.agents/rules/tauri.md) |
| Write or review Rust in `src-tauri/` | [rust.md](.agents/rules/rust.md) |
| Check a change on screen or launch a debug build | [verify.md](.agents/rules/verify.md) |
| Create, move or close a brief, proposal, review or trial tool | [documents.md](.agents/rules/documents.md) |
| Change how a surface looks | [glass-capture.md](.agents/styles/glass-capture.md) |
| Choose a version, prepare a release or a Store package, list site changes | [release.md](.agents/rules/release.md) |
| Edit or review `README.md`, `USAGE.md`, `AUTOMATION.md` or `FORMAT.md` | [keenshot-docs](.agents/skills/keenshot-docs/SKILL.md) |
| Review code | [REVIEW.md](REVIEW.md) |

## Commands

| Goal | Command |
| --- | --- |
| Lint, types and tests | `pnpm check` |
| Real codecs, exports and privacy | `pnpm check:media` |
| Built UI | `pnpm build` |
| Dev app | `pnpm tauri dev`; from Git Bash, where the UI server may not start: `pnpm dev`, and `cargo run` in `src-tauri/` |
| Built UI under the production CSP, debug traces kept | `pnpm build`, then `cargo run --features tauri/custom-protocol` in `src-tauri/` |
| Public content check | `node scripts/public-check.mjs` |

- The video studio exists only in debug builds with the `studio` feature: add `--features studio` to see it in the app. Tests compile it without the feature.
- `pnpm check`, `pnpm check:test` and a `cargo test` that includes the desktop tests open a few windows on the primary screen for a short time.
- Never run all ignored tests together: some need manual input or private fixtures.

## Always

### Privacy and originality

- This repository is public. Code, comments, commits, public docs and rule files are in English. Never write an absolute local path, a personal name or a personal email into a tracked file.
- `docs/` is private, gitignored, in no Git repository and written in French. Never `git add -f` it or copy its content into a tracked file.
- Original work only: never reuse another product's assets, text or UI copy. Never name a competing app in code, UI strings or public docs; dependencies and platforms are fine.

### Product

- The app makes no network request at runtime except the daily update check (`updates.rs`), which the `updates` setting turns off. Never add another.
- Every user-facing string exists in `src/i18n/en.json` and `fr.json`. Never hardcode one.
- Ship only permissively licensed dependencies, from the list in `src-tauri/deny.toml` and `scripts/licenses.mjs`; MPL-2.0 only if unmodified. Never widen that list. Build-only tools are exempt.

### User data

- Never launch a build that carries the installed identifier (`app.keenshot`: release exes, the installer, the `.msix`) without an isolated profile. To check a change, launch a debug build: it keeps its own data folder.
- Never clean user data or a whole working directory.

### Git and publication

- Commit and push only when the owner asks. Running `/skilva:build` on a spec is that request for the spec's branch: commit and push each task there without asking again. Otherwise leave the changes in the working tree and say what is ready.
- Never push `main`, create a remote or publish a release without an explicit request in the session.
- Before any push, `node scripts/public-check.mjs` passes on this machine. A green CI does not replace it: the CI cannot see local paths or private terms. A hash goes into `scripts/public-check-exempt.txt` only with the owner's yes.
- Never override the local `user.name` or `user.email`.

### Docs and website

- Update the public guide in the same commit as the change: tasks and shortcuts in `USAGE.md`, link commands, CLI and MCP in `AUTOMATION.md`, project format in `FORMAT.md`. There is no CHANGELOG.md: release history lives in the website changelog and the GitHub release notes.
- After a change to a user-facing feature or a shortcut, or a release, end by asking the owner about the private site (`../../keenshot-site`), with what to change page by page. Edit it only after that yes, and read its `AGENTS.md` first.

## Checks

**During a task**, run the affected tests or a warm `pnpm check` (target: under 15 seconds for the default Rust suite). Run a heavy check early when its contract changes. Reuse evidence only for identical inputs. Note the checks still owed.

**At the end of a task, before its commit**, prove the changed behaviour once on its real surface: the app itself for what shows on screen, on the surfaces the task touched only. When a client or a skill asks for a verification before the commit, this evidence answers it: rerun only what the code changed since.

**At a milestone** (the end of a brief, or of a lot or stage of a proposal, and before any push or release), run `pnpm check`, `pnpm build` and `pnpm check:media`, plus the row of every kind of change made:

| Change | Also required | Replayed by CI |
| --- | --- | --- |
| Rust core (`src-tauri/src/`) | The changed behaviour exercised at its owning boundary | Yes |
| `#[tauri::command]` or capability | Listed in `build.rs`; capability no wider than the surface needs; called from the dev app | All but the dev app |
| UI and strings (`src/`) | Both languages; the surface seen in the dev app | All but the dev app |
| `.keenshot` format | `FORMAT.md` in the same commit; a test that reads a file written before the change | Yes |
| History and user data | A Rust test of the path (clear, remove, restart, retention), never against the installed app's data | Yes |
| Any tracked file | `node scripts/public-check.mjs`; the diff read for paths, names and `docs/` content | Only `docs/` files and identities |
| Build scripts, `pnpm pack:msix` | Run in a throwaway worktree, never in the working copy; the output holds only that run's files | No |
| CI workflows, `pnpm check` scripts | A push to a `ci/**` branch before `main`, once the owner asked for it; the check shown failing on a planted defect | Yes |
| Dependency | Allowed licence; `cargo audit` in `src-tauri/` without vulnerability when `Cargo.lock` changes | All but `cargo audit` |

The CI runs the three commands on every pull request. Report what it does not replay with its evidence. "The dev app" is a debug build launched and driven as [verify.md](.agents/rules/verify.md) says.

## Tests

- **Before adding or changing a permanent test**, apply the `audit-test` gate: name the observable contract, a credible regression, why the strongest existing owner misses it, and how to exercise it without test-only production code. Extend the single owner first; another layer needs a distinct failure mode. Measure internal optimizations with disposable tools.
- **Place** it beside its owner: Rust `tests` module, `src/**/*.test.mjs` or `scripts/*.test.mjs`. Show it failing for the intended reason before the fix and passing after.
- **Codec tests** are named `media_e2e_*` and marked `#[ignore = "run with pnpm check:media"]`: that command selects them by this prefix.
- **Never weaken a contract**: no disabled or narrower assertion, copied result, wider tolerance, timeout or retry, or lost CI coverage. Replace or merge a check only with coverage at least as strong, and record the original failure mode, the remaining owner and the proof.
- **Fix an intermittent test at its cause**, never with a sleep, a rerun or `RUST_TEST_THREADS`. Before removing an inherently unreliable one, document the evidence and its replacement.
