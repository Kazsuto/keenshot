// Video profiles: when a film is said to have changed since its profile, and what a change to the list leaves alone.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// style.ts reaches the core through modules node cannot load; the profiles use none of them.
const STUB = "data:text/javascript,export const call=0,styleResult=0,rawBitmap=0,rawPixels=0,borderColor=0,cssColor=0,words=0;";
registerHooks({
  resolve(specifier, context, next) {
    if (["./annotations", "./devices", "../editor/style"].includes(specifier)) return next(`${specifier}.ts`, context);
    if (["../commands", "../files", "./transform"].includes(specifier)) return { url: STUB, shortCircuit: true };
    return next(specifier, context);
  },
});
globalThis.OffscreenCanvas ??= class {
  getContext() {
    return {};
  }
};
// Unlike a browser, Node never gives back a lock whose holder threw.
Object.defineProperty(navigator, "locks", { value: undefined });
const { DEFAULT_STYLE, SAVED } = await import("../editor/style.ts");
const { alike, loadProfiles, PROFILES, updateProfiles } = await import("./profiles.ts");

const look = (style = {}, rest = {}) => ({ style: { ...DEFAULT_STYLE, ...style }, cover: false, blurred: false, ...rest });
const pointer = { light: false, size: 100, halo: true, color: [255, 214, 10] };

test("a film is only said to have changed for what it shows", () => {
  const profile = { look: look({ padding: 40 }), pointer };
  assert.ok(alike(profile, { look: look({ padding: 40 }), pointer: { ...pointer } }));
  assert.ok(!alike(profile, { look: look({ padding: 41 }), pointer }));
  assert.ok(!alike(profile, { look: null, pointer }));
  assert.ok(!alike(profile, { look: look({ padding: 40 }), pointer: { ...pointer, color: [255, 0, 0] } }));
  // No pointer to draw, in the film or in the one the profile came from: nothing to compare.
  assert.ok(alike(profile, { look: look({ padding: 40 }) }));
  assert.ok(alike({ look: null }, { look: null, pointer }));
  // Blurred, the film is its own background: the one it had before does not count.
  const red = { kind: "color", color: "#ff0000" };
  assert.ok(alike({ look: look({}, { blurred: true }) }, { look: look({ fill: red, effect: "grain" }, { blurred: true }) }));
  assert.ok(!alike({ look: look() }, { look: look({ fill: red }) }));
  // What an absent effect, shadow or band would have been does not show.
  const bare = { effect: "none", shadow: "none", inset: 0 };
  assert.ok(alike({ look: look(bare) }, { look: look({ ...bare, strength: 9, opacity: 90, insetColor: "#ff0000" }) }));
  for (const seen of [{ effect: "grain", strength: 9 }, { shadow: "hug", opacity: 90 }, { inset: 4, insetColor: "#ff0000" }])
    assert.ok(!alike({ look: look({ ...bare, ...seen, strength: 2, opacity: 30, insetColor: "#00ff00" }) }, { look: look({ ...bare, ...seen }) }), JSON.stringify(seen));
  // How it is exported counts too, unless the profile is older than that.
  const movie = { size: { lines: 720 }, rate: { quality: "high" }, fps: null };
  const gif = { fps: 15, width: 800, optimize: true, quality: 80 };
  assert.ok(alike({ look: null, movie, gif }, { look: null, movie: { ...movie, size: { lines: 720 } }, gif: { ...gif } }));
  assert.ok(!alike({ look: null, movie, gif }, { look: null, movie: { ...movie, rate: { kbps: 900 } }, gif }));
  assert.ok(!alike({ look: null, movie, gif }, { look: null, movie, gif: { ...gif, width: 0 } }));
  assert.ok(alike({ look: null }, { look: null, movie, gif }));
  // Without a format, there is no room to fill.
  assert.ok(alike({ look: look({}, { cover: true }) }, { look: look() }));
  assert.ok(!alike({ look: look({ format: "1:1" }, { cover: true }) }, { look: look({ format: "1:1" }) }));
});

test("a change keeps the presets of the images, and never replaces a list it cannot read", async () => {
  const stored = new Map([[SAVED, '{"presets":[{"id":"mine","name":"Photo","style":{}}]}']]);
  globalThis.localStorage = { getItem: (key) => stored.get(key) ?? null, setItem: (key, value) => stored.set(key, value) };
  const photo = stored.get(SAVED);
  await updateProfiles((all) => all.push({ id: "a", name: "Demo", look: look({ padding: 9 }), pointer }));
  assert.deepEqual(loadProfiles(), [{ id: "a", name: "Demo", look: look({ padding: 9 }), pointer }]);
  assert.equal(stored.get(SAVED), photo);
  for (const broken of ["{", '{"a":1}', '[{"id":3,"name":"x"}]', "[null]"]) {
    stored.set(PROFILES, broken);
    assert.deepEqual(loadProfiles(), []);
    await assert.rejects(updateProfiles((all) => all.push({ id: "b", name: "New", look: null })));
    assert.equal(stored.get(PROFILES), broken);
  }
});
