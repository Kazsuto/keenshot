// The spotlight's veil: a rectangle or an ellipse cut per spotlight, in one veil: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

// annotations.ts measures text on a canvas it makes when loaded; these checks need none.
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return {};
  }
};
const { make, render } = await import("./annotations.ts");

/** A context that records the path calls `render` makes, and does nothing else. */
function recorder() {
  const calls = [];
  const ctx = new Proxy(
    {},
    {
      get: (target, name) => (name in target ? target[name] : (...args) => calls.push([name, ...args])),
      set: (target, name, value) => ((target[name] = value), true),
    },
  );
  return { ctx, calls: () => calls.filter(([name]) => ["rect", "roundRect", "moveTo", "ellipse", "fill"].includes(name)) };
}

const spot = (id, x1, y1, x2, y2, settings) => ({ ...make("spot", id, "#000", settings, { x: x1, y: y1 }), x2, y2 });
const scene = { base: { width: 400, height: 300 }, pixels: null, scale: 1, pictures: new Map() };

test("a new spotlight is a rectangle unless its tool remembers the ellipse", () => {
  assert.equal(make("spot", 1, "#000", {}, { x: 0, y: 0 }).style, "rect");
  assert.equal(make("spot", 1, "#000", { style: "ellipse" }, { x: 0, y: 0 }).style, "ellipse");
});

test("one veil cuts a rectangle, an ellipse, and a rectangle for a spotlight from before shapes", () => {
  const { ctx, calls } = recorder();
  const old = { ...spot(3, 300, 200, 380, 280, {}), style: "" };
  render(ctx, scene, [spot(1, 10, 20, 110, 80, {}), spot(2, 200, 40, 300, 100, { style: "ellipse" }), old]);
  assert.deepEqual(calls(), [
    ["rect", 0, 0, 400, 300],
    ["roundRect", 10, 20, 100, 60, 4],
    ["moveTo", 300, 70],
    ["ellipse", 250, 70, 50, 30, 0, 0, 2 * Math.PI],
    ["roundRect", 300, 200, 80, 80, 4],
    ["fill", "evenodd"],
  ]);
});
