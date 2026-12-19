// How a text with a width cuts its lines: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

// Every character 10 px wide, whatever the font.
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return { measureText: (text) => ({ width: 10 * Array.from(text).length, fontBoundingBoxAscent: 8, fontBoundingBoxDescent: 2 }) };
  }
};
const { make, textLayout } = await import("./annotations.ts");

/** The lines of a plain text `width` px wide (its size, 10 px, is the narrowest it can be). */
const lines = (text, width) => textLayout({ ...make("text", 1, "#000000", { size: 10 }, { x: 0, y: 0 }), x2: width, text }, 1).lines;

test("the spaces that start a line stay when the text has a width", () => {
  assert.deepEqual(lines("  x", 100), ["  x"]);
  assert.deepEqual(lines("a\n    b c", 100), ["a", "    b c"]);
});

test("lines are cut at the spaces, and a word wider than the frame between its letters", () => {
  assert.deepEqual(lines("aaa bbb ccc", 70), ["aaa bbb", "ccc"]);
  assert.deepEqual(lines("abcdefghij", 40), ["abcd", "efgh", "ij"]);
  assert.deepEqual(lines("ab abcdefghij", 40), ["ab", "abcd", "efgh", "ij"]);
});

test("a line that is only spaces, or empty, stays one line", () => {
  assert.deepEqual(lines("", 100), [""]);
  assert.deepEqual(lines("   ", 100), ["   "]);
});
