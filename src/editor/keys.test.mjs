// The editor's tools and their factory letters are the same in the page and in the core: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const page = [...read("../surfaces/Editor.tsx").matchAll(/\{ tool: "(\w+)", key: "([A-Z])"/g)].map(([, tool, key]) => [tool, key]);
const core = [...read("../../src-tauri/src/settings.rs").matchAll(/\("(\w+)", '([A-Z])'\),/g)].map(([, tool, key]) => [tool, key]);

test("every tool of the editor has the same factory letter in Editor.tsx and settings.rs", () => {
  assert.equal(page.length, 25);
  assert.deepEqual(page, core);
});

test("no two tools share a factory letter", () => {
  assert.equal(new Set(page.map(([, key]) => key)).size, page.length);
});
