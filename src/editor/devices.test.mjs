// Device frames: where the screen sits in each frame, that the capture is shown whole in its middle, that a frame
// replaces the band, the corners and the trim, and that a project cannot ask for an unknown one. `node --test`.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// style.ts reaches the core through modules node cannot load; the layout uses none of them.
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
const { DEVICES, chromeOf } = await import("./devices.ts");
const { DEFAULT_STYLE, layout, sanitizeStyle } = await import("./style.ts");

const inside = (box, outer) => box.x >= outer.x && box.y >= outer.y && box.x + box.w <= outer.x + outer.w && box.y + box.h <= outer.y + outer.h;

test("a window's screen is the capture, under a title bar sized by the scale", () => {
  const chrome = chromeOf("windows", { w: 800, h: 500 }, 1.5);
  assert.deepEqual(chrome.screen, { x: 0, y: 48, w: 800, h: 500 });
  assert.deepEqual([chrome.w, chrome.h], [800, 548]);
  for (const device of ["macos", "browser"]) {
    const { screen } = chromeOf(device, { w: 800, h: 500 }, 1);
    assert.deepEqual([screen.w, screen.h], [800, 500], device);
  }
});

test("a fixed screen is the smallest of its proportions that holds the capture; phone and tablet turn with it", () => {
  const ratio = ({ screen }) => screen.w / screen.h;
  const near = (a, b) => Math.abs(a - b) < 0.01;
  assert.ok(near(ratio(chromeOf("laptop", { w: 1000, h: 400 }, 1)), 16 / 10));
  assert.equal(chromeOf("laptop", { w: 1000, h: 400 }, 1).screen.w, 1000);
  assert.equal(chromeOf("monitor", { w: 400, h: 1000 }, 1).screen.h, 1000);
  assert.ok(near(ratio(chromeOf("monitor", { w: 400, h: 1000 }, 1)), 16 / 9));
  assert.ok(near(ratio(chromeOf("phone", { w: 400, h: 1000 }, 1)), 9 / 19.5));
  assert.ok(near(ratio(chromeOf("phone", { w: 1000, h: 400 }, 1)), 19.5 / 9), "a wide capture lays the phone down");
  assert.ok(near(ratio(chromeOf("tablet", { w: 300, h: 1000 }, 1)), 3 / 4));
  assert.ok(near(ratio(chromeOf("tablet", { w: 1000, h: 300 }, 1)), 4 / 3));
  assert.equal(chromeOf("none", { w: 10, h: 10 }, 1), null);
});

test("with a device, the capture sits whole in the middle of the screen, and the band, corners and trim are ignored", () => {
  const trim = { x: 10, y: 10, w: 100, h: 100 };
  for (const device of DEVICES.filter((d) => d !== "none")) {
    for (const [w, h] of [[1200, 500], [500, 1200]]) {
      const style = { ...DEFAULT_STYLE, device, inset: 40, radius: 30, balance: true };
      const at = layout(w, h, style, 1.25, trim);
      const d = at.device;
      const screen = { x: d.x + d.screen.x, y: d.y + d.screen.y, w: d.screen.w, h: d.screen.h };
      assert.deepEqual(at.trim, { x: 0, y: 0, w, h }, device);
      assert.deepEqual([at.content.w, at.content.h], [w, h], device);
      assert.ok(inside(at.content, screen), `${device} ${w}x${h}: the capture is inside the screen`);
      assert.ok(Math.abs(at.content.x - screen.x - (screen.x + screen.w - at.content.x - w)) <= 1, `${device}: centred across`);
      assert.ok(Math.abs(at.content.y - screen.y - (screen.y + screen.h - at.content.y - h)) <= 1, `${device}: centred down`);
      assert.ok(Number.isInteger(at.content.x) && Number.isInteger(at.content.y), `${device}: on whole pixels`);
      assert.deepEqual([at.frame.w, at.frame.h], [d.w, d.h], device);
      assert.equal(at.radius, 0, device);
      const pad = Math.round(style.padding * 1.25);
      assert.deepEqual([at.w, at.h], [d.w + 2 * pad, d.h + 2 * pad], `${device}: the margin goes around the device`);
    }
  }
  assert.equal(layout(100, 100, DEFAULT_STYLE, 1).device, null);
});

test("a project's device and finish are read with their defaults", () => {
  assert.equal(DEFAULT_STYLE.device, "none");
  assert.deepEqual([sanitizeStyle({}).device, sanitizeStyle({}).deviceTheme], ["none", "light"]);
  assert.deepEqual([sanitizeStyle({ device: "phone", deviceTheme: "dark" }).device, sanitizeStyle({ device: "phone", deviceTheme: "dark" }).deviceTheme], ["phone", "dark"]);
  assert.deepEqual([sanitizeStyle({ device: "toaster", deviceTheme: "blue" }).device, sanitizeStyle({ device: "toaster", deviceTheme: "blue" }).deviceTheme], ["none", "light"]);
  // A look written before devices existed, read without sanitizing, draws no frame.
  const { device, deviceTheme, ...old } = DEFAULT_STYLE;
  assert.equal(layout(100, 100, { ...old, padding: 10 }, 1).device, null);
});
