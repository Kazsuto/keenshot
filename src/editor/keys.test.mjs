// The editor's tools are the same in the page and in the core, which alone holds their factory letters: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const page = [...read("../surfaces/Editor.tsx").matchAll(/\{ tool: "(\w+)", label:/g)].map(([, tool]) => tool);
const core = [...read("../../src-tauri/src/settings.rs").matchAll(/\("(\w+)", '([A-Z])'\),/g)].map(([, tool, key]) => [tool, key]);

test("every tool of the editor is in Editor.tsx and settings.rs, in the same order", () => {
  assert.equal(page.length, 25);
  assert.deepEqual(page, core.map(([tool]) => tool));
});

test("no two tools share a factory letter", () => {
  assert.equal(new Set(core.map(([, key]) => key)).size, core.length);
});
