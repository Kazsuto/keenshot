// The words a text selection takes and the text it copies: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

// annotations.ts measures text on a canvas it makes when loaded; the words need none.
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return {};
  }
};
const { bands, everything, runs, textOf } = await import("./annotations.ts");

// Two lines of three words, 10 high, and an empty line the OCR gave between them.
const lines = [
  [[10, 10, 30, 10], [50, 10, 30, 10], [90, 10, 30, 10]],
  [],
  [[10, 40, 30, 10], [50, 40, 30, 10], [90, 40, 30, 10]],
];
const texts = [["One", "two", "three"], [], ["four", "five", "six"]];

test("a drag takes the words from the one pressed to the one reached, in reading order", () => {
  const taken = runs(lines, { x: 60, y: 15 }, { x: 60, y: 45 });
  assert.deepEqual(taken, [{ line: 0, first: 1, last: 2 }, { line: 2, first: 0, last: 1 }]);
  assert.equal(textOf(texts, taken), "two three\nfour five");
});

test("a drag backwards takes the same words", () => {
  assert.deepEqual(runs(lines, { x: 60, y: 45 }, { x: 60, y: 15 }), runs(lines, { x: 60, y: 15 }, { x: 60, y: 45 }));
});

test("a press away from the text takes nothing, unless it may start on the nearest line", () => {
  assert.equal(runs(lines, { x: 60, y: 80 }, { x: 60, y: 15 }), null);
  assert.deepEqual(runs(lines, { x: 60, y: 80 }, { x: 60, y: 15 }, true), [{ line: 0, first: 1, last: 2 }, { line: 2, first: 0, last: 1 }]);
  assert.equal(runs([], { x: 0, y: 0 }, { x: 0, y: 0 }, true), null);
});

test("everything is every word, a line of text per line read", () => {
  assert.equal(textOf(texts, everything(lines)), "One two three\nfour five six");
});

test("a band spans its words and the height of its line, padded", () => {
  assert.deepEqual(bands(lines, [{ line: 0, first: 1, last: 2 }], 0.5), [{ x: 45, y: 5, w: 80, h: 20 }]);
});
