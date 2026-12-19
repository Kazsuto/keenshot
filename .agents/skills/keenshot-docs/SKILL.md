---
name: keenshot-docs
description: Use before editing or reviewing README.md, USAGE.md, AUTOMATION.md or FORMAT.md, including feature work and release checks.
---

1. Read [the editorial guide](references/editorial-guide.md). Identify the task that changes for the reader. Check current behaviour, defaults, shortcuts and English labels against the implementation.
2. Read the whole affected section and its incoming links. Correct, merge or replace existing instructions first. Remove obsolete steps. If the task is unchanged, leave the guide alone.
3. Keep the walkthrough in USAGE.md. Move command syntax, options, responses, exit codes and MCP tool specifications to AUTOMATION.md. Link both ways. Preserve existing public anchors, including the entry points for agents, link commands and the Store.
4. Run `node --test scripts/docs.test.mjs` and review each warning. Preview changed Markdown, check images and expandable sections, and report any unavailable check. Follow the repository's other required checks.
5. For a release, review the entire guide against the candidate and the last published version. Check for duplicate steps, obsolete exceptions, buried warnings and misplaced reference material. Record findings and the reason for any substantial growth.
