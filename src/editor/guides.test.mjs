// The alignment guides of a moved or resized annotation: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

import { aligned, guideLines, snappedHandle } from "./guides.ts";

// A 200 x 100 canvas and one annotation at x 50 to 90, y 20 to 40.
const lines = guideLines(200, 100, [{ x: 50, y: 20, w: 40, h: 20 }]);

test("the lines are the canvas's and each annotation's edges and middle", () => {
  assert.deepEqual(lines.xs, [0, 100, 200, 50, 70, 90]);
  assert.deepEqual(lines.ys, [0, 50, 100, 20, 30, 40]);
});

test("a moved box snaps its nearest edge or middle onto a line within reach", () => {
  // A 10 x 10 box at 0, 0 moved by 43, 3: its middle lands 2 short of 50, nearer than its right edge, 3 past it;
  // its top edge lands 3 under the canvas's top.
  const fit = aligned({ x: 0, y: 0, w: 10, h: 10 }, { x: 43, y: 3 }, lines, 4);
  assert.deepEqual(fit.d, { x: 45, y: 0 });
  assert.deepEqual(fit.xs, [50]);
  assert.deepEqual(fit.ys, [0]);
});

test("a side moves along its own axis only, a corner along both, a line's end along both", () => {
  const p = { x: 48, y: 22 };
  assert.deepEqual(snappedHandle(p, "e", lines, 4), { p: { x: 50, y: 22 }, xs: [50], ys: [] });
  assert.deepEqual(snappedHandle(p, "s", lines, 4), { p: { x: 48, y: 20 }, xs: [], ys: [20] });
  assert.deepEqual(snappedHandle(p, "nw", lines, 4), { p: { x: 50, y: 20 }, xs: [50], ys: [20] });
  assert.deepEqual(snappedHandle(p, "a", lines, 4), { p: { x: 50, y: 20 }, xs: [50], ys: [20] });
});

test("a stroked side brings its outer edge onto the line, half the stroke past the handle", () => {
  // A side with a 4-pixel stroke dragged to 45: its outer edge, at 47, meets 50, so the handle stops at 48.
  assert.deepEqual(snappedHandle({ x: 45, y: 0 }, "e", lines, 4, 2), { p: { x: 48, y: 0 }, xs: [50], ys: [] });
  assert.deepEqual(snappedHandle({ x: 53, y: 0 }, "w", lines, 4, 2), { p: { x: 52, y: 0 }, xs: [50], ys: [] });
});

test("out of reach, or a handle that does not resize, keeps the pointer", () => {
  assert.deepEqual(snappedHandle({ x: 30, y: 12 }, "se", lines, 4), { p: { x: 30, y: 12 }, xs: [], ys: [] });
  for (const key of ["rot", "bend", "tail", "v2"]) assert.deepEqual(snappedHandle({ x: 48, y: 22 }, key, lines, 4).p, { x: 48, y: 22 });
});
