// The stacking order of the annotations: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

// annotations.ts measures text on a canvas it makes when loaded; the order needs none.
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return {};
  }
};
const { restacked } = await import("./annotations.ts");

const items = (kinds) => kinds.map((kind, id) => ({ id, kind }));
const order = (list) => list.map((item) => item.id).join(" ");

test("one step moves past the next annotation of the same layer only", () => {
  // 0 arrow, 1 counter, 2 rect, 3 mask, 4 text
  const start = items(["arrow", "count", "rect", "mask", "text"]);
  assert.equal(order(restacked(start, [0], "forward")), "2 1 0 3 4");
  assert.equal(order(restacked(start, [4], "backward")), "0 1 4 3 2");
  assert.equal(order(restacked(start, [4], "forward")), "0 1 2 3 4"); // already on top of its layer
  assert.equal(order(restacked(start, [3], "front")), "0 1 2 3 4"); // alone in its layer
});

test("front and back keep the other layers in place", () => {
  const start = items(["arrow", "rect", "count", "text", "count"]);
  assert.equal(order(restacked(start, [0], "front")), "1 3 2 0 4");
  assert.equal(order(restacked(start, [3], "back")), "3 0 2 1 4");
  assert.equal(order(restacked(start, [4], "back")), "0 1 4 3 2");
});

test("a selection moves as one group, in its own order", () => {
  const start = items(["arrow", "rect", "text", "line"]);
  assert.equal(order(restacked(start, [0, 1], "forward")), "2 0 1 3");
  assert.equal(order(restacked(start, [0, 2], "forward")), "1 0 3 2");
  assert.equal(order(restacked(start, [1, 3], "backward")), "1 0 3 2");
  assert.equal(order(restacked(start, [0, 2], "front")), "1 3 0 2");
});
