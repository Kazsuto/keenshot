import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { registerHooks } from "node:module";
import { test } from "node:test";

// Load the editor's decoder without a WebView. This project has no background.
registerHooks({
  resolve(specifier, context, next) {
    if (specifier === "./annotations") return next("./annotations.ts", context);
    if (specifier === "./style") return { url: "data:text/javascript,export const sanitizeStyle=0", shortCircuit: true };
    return next(specifier, context);
  },
});
globalThis.OffscreenCanvas ??= class { getContext() { return {}; } };
globalThis.devicePixelRatio = 1;
globalThis.createImageBitmap = async (blob) => blob;
const { decode } = await import("./project.ts");

test("a project written by 0.3.1 keeps editable text without adding a shadow", async () => {
  const file = new URL("../../src-tauri/fixtures/editor-0.3.1.keenshot", import.meta.url);
  const { items, image, look } = await decode(await readFile(file));
  assert.equal(look, null);
  assert.ok(image.size > 0);
  assert.equal(items.length, 1);
  const [item] = items;
  assert.deepEqual([item.kind, item.text, item.x1, item.y1, item.bold, item.shadow], ["text", "Legacy", 50, 50, true, false]);
});
