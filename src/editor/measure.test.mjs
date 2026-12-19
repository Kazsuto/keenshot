// The measure: where its ends land and what it covers. `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

// annotations.ts measures text on a canvas it makes when loaded: a stand-in gives each letter 10 pixels.
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return { measureText: (text) => ({ width: text.length * 10 }) };
  }
};
const { bounds, handlesOf, hits, make, measured } = await import("./annotations.ts");
const { measureEnd } = await import("./guides.ts");

// The image's lines, as the cropper finds them: columns at 0, 40 and 100, rows at 0, 30 and 60.
const lines = { cols: [0, 40, 100], rows: [0, 30, 60] };

test("an end lands on the image's nearest lines within reach, each axis on its own", () => {
  assert.deepEqual(measureEnd({ x: 0, y: 0 }, { x: 97, y: 33 }, false, lines, 4), { x: 100, y: 30 });
  assert.deepEqual(measureEnd({ x: 0, y: 0 }, { x: 70, y: 45 }, false, lines, 4), { x: 70, y: 45 });
  assert.deepEqual(measureEnd({ x: 0, y: 0 }, { x: 97, y: 33 }, false, null, 4), { x: 97, y: 33 });
});

test("Shift holds the measure level or upright, and the held axis does not snap", () => {
  // Wider than tall: level, at the other end's height, even with a row within reach of the pointer.
  assert.deepEqual(measureEnd({ x: 40, y: 28 }, { x: 98, y: 50 }, true, lines, 4), { x: 100, y: 28 });
  // Taller than wide: upright, at the other end's column.
  assert.deepEqual(measureEnd({ x: 42, y: 0 }, { x: 70, y: 58 }, true, lines, 4), { x: 42, y: 60 });
});

test("a measure reads its length in pixels of the image, whatever the screen's scale", () => {
  const item = { ...make("measure", 1, "#ff4f8b", {}, { x: 40, y: 0 }), x2: 100, y2: 80 };
  assert.equal(measured(item), 100);
  assert.equal(measured({ x1: 0, y1: 0, x2: 0.4, y2: 127.6 }), 128);
});

test("a measure is taken by its line or its label, and its bounds hold its ticks and its label", () => {
  // A level measure of 200 pixels at y 100, its label "200 px" over x 100.
  const item = { ...make("measure", 1, "#ff4f8b", {}, { x: 0, y: 100 }), x2: 200, y2: 100 };
  assert.ok(hits(item, { x: 20, y: 101 }, 1, 2));
  assert.ok(hits(item, { x: 100, y: 108 }, 1, 2), "on the label");
  assert.ok(!hits(item, { x: 20, y: 120 }, 1, 2));
  const b = bounds(item, 1);
  assert.ok(b.x < 0 && b.x + b.w > 200, "the ticks past the ends");
  assert.ok(b.y < 100 - 6 && b.y + b.h > 100 + 6, "the ticks and the label across the line");
  assert.deepEqual(handlesOf(item, 1, 20).map((handle) => handle.key), ["a", "b"]);
});
