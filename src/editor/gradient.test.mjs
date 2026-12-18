// Custom gradients: where each shape puts its colours, that the canvas and the CSS swatch draw the same thing,
// and that a project cannot ask for a broken one. `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// style.ts reaches the core through modules node cannot load; the gradient code uses none of them.
const STUB = "data:text/javascript,export const call=0,styleResult=0,rawBitmap=0,rawPixels=0,borderColor=0,cssColor=0,words=0;";
registerHooks({
  resolve(specifier, context, next) {
    if (specifier === "./annotations" || specifier === "./devices") return next(`${specifier}.ts`, context);
    if (["../commands", "../files", "./transform"].includes(specifier)) return { url: STUB, shortCircuit: true };
    return next(specifier, context);
  },
});
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return {};
  }
};
const { DEFAULT_STYLE, KEPT_GRADIENTS, SHAPES, geometryOf, gradientCss, loadSaved, paintGradient, sanitizeStyle } = await import("./style.ts");

const custom = (shape, stops) => ({ kind: "custom", shape, stops });

test("each shape places the colours where the spec says", () => {
  const stops = ["#111111", "#222222", "#333333"];
  assert.deepEqual(geometryOf(custom("vertical", stops)), { type: "linear", angle: 180, stops });
  assert.deepEqual(geometryOf(custom("diagonal", stops)), { type: "linear", angle: 135, stops });
  assert.deepEqual(geometryOf(custom("radial", stops)), { type: "radial", at: [0.5, 0.5], stops });
  assert.deepEqual(geometryOf(custom("corner", stops)), { type: "radial", at: [0.2, 0.15], stops });
  assert.deepEqual(geometryOf(custom("conic", stops)).stops, [...stops, "#111111"], "the first colour closes the circle");
  assert.deepEqual(geometryOf(custom("mesh", stops)), {
    type: "mesh",
    base: "#111111",
    spots: [{ at: [0.15, 0.2], color: "#222222" }, { at: [0.85, 0.25], color: "#333333" }],
  });
  assert.equal(geometryOf(custom("mesh", ["#000000", "#1", "#2", "#3", "#4"])).spots.at(-1).at.join(), "0.2,0.85");
});

test("the CSS swatch fades each mesh spot to its own colour at alpha 0, top spot first, base colour last", () => {
  const css = gradientCss(geometryOf(custom("mesh", ["#101010", "#ff0000", "#00ff0080"])));
  assert.equal(
    css,
    "radial-gradient(circle farthest-corner at 85% 25%, #00ff0080 0%, #00ff0000 55%), " +
      "radial-gradient(circle farthest-corner at 15% 20%, #ff0000 0%, #ff000000 55%), #101010",
  );
  assert.equal(gradientCss(geometryOf(custom("corner", ["#000000", "#ffffff"]))), "radial-gradient(circle farthest-corner at 20% 15%, #000000, #ffffff)");
});

test("the canvas paints the mesh as the CSS layers it: base, then each spot to the farthest corner", () => {
  const calls = [];
  const ctx = {
    set fillStyle(value) {
      calls.push(["fill", value]);
    },
    fillRect: (...args) => calls.push(["rect", ...args]),
    createRadialGradient: (...args) => {
      const g = { args, stops: [], addColorStop: (at, color) => g.stops.push([at, color]) };
      return g;
    },
  };
  paintGradient(ctx, geometryOf(custom("mesh", ["#101010", "#ff0000"])), 200, 100);
  assert.deepEqual(calls[0], ["fill", "#101010"]);
  const spot = calls[2][1];
  assert.deepEqual(spot.args, [30, 20, 0, 30, 20, Math.hypot(170, 80)]);
  assert.deepEqual(spot.stops, [[0, "#ff0000"], [0.55, "#ff000000"]]);
  assert.equal(calls.filter(([kind]) => kind === "rect").length, 2);
});

test("a project keeps a valid custom gradient and drops a broken one for the default", () => {
  const fill = custom("conic", ["#0d44e8", "#ff7a7a80"]);
  assert.deepEqual(sanitizeStyle({ fill }).fill, fill);
  for (const shape of SHAPES) assert.equal(sanitizeStyle({ fill: custom(shape, ["#000000", "#ffffff"]) }).fill.shape, shape);
  for (const broken of [
    custom("spiral", ["#000000", "#ffffff"]),
    custom("mesh", ["#000000"]),
    custom("mesh", ["#000000", "#111111", "#222222", "#333333", "#444444", "#555555"]),
    custom("radial", ["#000000", "red"]),
    { kind: "custom", shape: "radial" },
  ])
    assert.deepEqual(sanitizeStyle({ fill: broken }).fill, DEFAULT_STYLE.fill, JSON.stringify(broken));
});

test("my gradients read back from storage keep only valid custom ones, 24 at most", () => {
  const good = custom("mesh", ["#101010", "#ff0000"]);
  const stored = { presets: [], gradients: [good, custom("spiral", ["#000000", "#ffffff"]), { kind: "gradient", index: 2 }, ...Array(30).fill(good)] };
  globalThis.localStorage = { getItem: () => JSON.stringify(stored) };
  const { gradients } = loadSaved();
  assert.equal(gradients.length, KEPT_GRADIENTS);
  assert.ok(gradients.every((fill) => JSON.stringify(fill) === JSON.stringify(good)));
  globalThis.localStorage = { getItem: () => null };
  assert.deepEqual(loadSaved().gradients, []);
});
