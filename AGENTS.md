# KeenShot

Screen capture, annotation and recording app for Windows 11. Open source, offline, no account, no telemetry.

## Stack

- Shell: Tauri 2 (Rust core, system WebView2). Target: Windows 11 only.
- UI: React 19, TypeScript, Vite, Tailwind CSS 4, pnpm.
- Core: Rust. It is the only layer that calls Windows APIs; the UI sends typed commands and renders.

## Commands

None yet: the project is not scaffolded. Add build, dev and test commands here with the scaffold.

## Universal Rules

- This repository is public. Write code, comments, commit messages, `README.md`, this file and rule files in English.
- `docs/` is private, gitignored, and has its own nested Git repository. Its documents are written in French.
- **NEVER** run `git add -f` on anything under `docs/`, and never copy its content into a tracked file.
- **NEVER** write an absolute local path, a personal name or a personal email address into a tracked file.
- Commit spec progress (ticked checkboxes, trace rows) with `git -C docs`, never in this repository.
- Do not delete a finished spec folder, and do not run a spec in a Git worktree: a worktree has no `docs/`.
- Commit with the repository's local Git identity. Never override `user.name` or `user.email`, never add `Co-Authored-By` or AI attribution.
- Before any push, `git ls-files docs` must print nothing and `git log --format="%an %ae"` must show only the handle and the GitHub `noreply` address.
- **NEVER** create a remote, push or publish a release without the owner's explicit request.
- Embed only permissively licensed dependencies (MIT, Apache-2.0, BSD). No GPL or AGPL code.
- Original work only: no third-party product name, asset, text or UI copy in code, UI strings or public docs.
- No network request except the update check, which the user can turn off.
- Every user-facing string exists in French and English. Never hardcode one.

## Rules

Detailed rules live in `.agents/rules/`. Read the relevant file before acting. None yet: add each new rule file there and link it here.
