// Which annotations take the drop shadow, and that a tool remembers it: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

// annotations.ts measures text on a canvas it makes when loaded; these checks need none.
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return {};
  }
};
const { SETTINGS, make, shadowable } = await import("./annotations.ts");

test("coloured annotations, emojis and pictures take a shadow; the loupe, masks, spotlights and a mono box do not", () => {
  for (const kind of ["rect", "arrow", "text", "bubble", "count", "note", "emoji", "image"]) assert.ok(shadowable({ kind, style: "" }), kind);
  for (const kind of ["mask", "spot", "zoom"]) assert.ok(!shadowable({ kind, style: "" }), kind);
  assert.ok(!shadowable({ kind: "text", style: "monobox" }));
  assert.ok(shadowable({ kind: "text", style: "outline" }));
});

test("a new annotation has no shadow unless its tool remembers one", () => {
  assert.ok(SETTINGS.includes("shadow"));
  assert.equal(make("arrow", 1, "#000", {}, { x: 0, y: 0 }).shadow, false);
  assert.equal(make("arrow", 1, "#000", { shadow: true }, { x: 0, y: 0 }).shadow, true);
});
