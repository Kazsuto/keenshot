# Review guide

What a reviewer of this repository looks for, and what it leaves alone. Every finding gives a file, a line and the evidence from the code; a guess from a name is not a finding.

## Serious here

- A panic path in a sync `#[tauri::command]`: `unwrap`, `expect` or indexing a value that can be absent. It aborts the app (`.agents/rules/rust.md`).
- A value from the WebView (path, size, index, color) reaching a Win32 or file call without the existing checks (`settings::bound`, `editor::open_path`, `shell::has_extension`).
- A Win32 handle, GDI object or allocation not freed on every path, `?` included.
- A capability, permission or CSP entry wider than the surface needs, a path in `assetProtocol.scope`, or a command missing from `build.rs`. Cite the tauri.app page checked.
- A way around a limit in the threat model of [SECURITY.md](SECURITY.md), or a change that makes one of its statements false. Its accepted risks are not findings.
- Any new network request. The daily update check is the only one allowed.
- Lost or corrupted user data: a capture, a `.keenshot` file or the settings file overwritten or misread, or a format change without `FORMAT.md`.
- A leak into this public repository: an absolute local path, a personal name or email, content from `docs/`.
- Code that contradicts the brief or proposal in scope, or a feature half wired: a user-facing string missing from `en.json` or `fr.json`, a changed task or shortcut missing from `USAGE.md`, or a changed link, CLI or MCP command missing from `AUTOMATION.md`.
- For guide changes, follow [keenshot-docs](.agents/skills/keenshot-docs/SKILL.md). Flag duplicate steps, obsolete advice, misplaced release notes or command reference, and hidden safety warnings. Cite what a reader would miss.
- A weakened contract. Inspect the test and CI diff separately against the base. For a consolidation, identify the stronger surviving assertion and the failure it still catches. Reject hidden skips, widened limits, copied expectations or lost coverage.
- Extra code: a duplicate of an existing helper, an abstraction with a single use, dead code, a new dependency for what a few lines do.

## Test debt

- Apply the `audit-test` gate in AGENTS.md. Flag duplicate proof, tests of private fields or allocation addresses (`as_ptr()`), wording checks unrelated to a public contract, and false positives from an earlier guard.
- Trace each test-only hook or intrusive `#[cfg(test)]` branch to its callers. Flag production behaviour altered solely for a test. An assertion-free `#[ignore]` generator needs a named external verifier and a retirement condition. Check that heavy regressions actually run in CI.

## Skip

- Formatting, lint, types, whether the tests pass, dependency audits and licences: `pnpm check` and the CI already enforce them. What a test still detects is reviewed (see above).
- Style preferences and naming taste.
- Code the change did not touch, unless the change breaks it.

## Report

Start with the count of findings, most severe first. Five minor findings at most. When there is nothing to fix, say so plainly.
