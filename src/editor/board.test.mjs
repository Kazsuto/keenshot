// What a hand draws over a film, Shift included, and the record that keeps it: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

registerHooks({
  resolve: (specifier, context, next) => next(specifier === "./annotations" ? "./annotations.ts" : specifier, context),
});
globalThis.OffscreenCanvas ??= class { getContext() { return {}; } };
const { control, make } = await import("./annotations.ts");
const { encoded, followed, pack, place, pulled, rotated, started, stretched, unpack } = await import("./board.ts");

const from = { x: 100, y: 100 };
/** Follows `[x, y, shift]` places, and gives the shape after each. */
const draw = (kind, places) => {
  let stroke = started(make(kind, 1, "#ff453a", {}, from), from);
  return places.map(([x, y, shift]) => (stroke = followed(stroke, { x, y }, !!shift)).item);
};
const path = (item) => item.points.map(({ x, y }) => [x, y]);

test("Shift straightens the end of a freehand stroke, and letting go keeps all that was drawn", () => {
  for (const kind of ["pencil", "hl"]) {
    const [, , held, further, free] = draw(kind, [[110, 100], [120, 110], [150, 140, true], [200, 110, true], [205, 120]]);
    assert.deepEqual(path(held), [[100, 100], [110, 100], [120, 110], [150, 140]], kind);
    assert.deepEqual(path(further), [[100, 100], [110, 100], [120, 110], [200, 110]], kind);
    assert.deepEqual(path(free), [[100, 100], [110, 100], [120, 110], [200, 110], [205, 120]], kind);
  }
});

test("Shift squares a box while it is held", () => {
  for (const kind of ["rect", "rectf", "ell", "ellf", "spot", "mask"]) {
    const [held, free] = draw(kind, [[180, 130, true], [180, 130]]);
    assert.deepEqual([held.x2, held.y2], [180, 180], kind);
    assert.deepEqual([free.x2, free.y2], [180, 130], kind);
  }
});

test("Shift keeps the direction an arrow has, whatever the hand does next", () => {
  const [, longer, back, free] = draw("arrow", [[130, 140], [200, 100, true], [0, 0, true], [180, 90]]);
  // The direction (3, 4): the pointer's place falls on it.
  assert.deepEqual([longer.x2, longer.y2].map(Math.round), [136, 148]);
  assert.deepEqual([back.x2, back.y2], [100, 100]);
  assert.deepEqual([free.x2, free.y2], [180, 90]);
  // Held from the start, there is no direction to keep: steps of 45°, as in the editor.
  const [step] = draw("arrow", [[200, 110, true]]);
  assert.equal(Math.round(step.y2), 100);
});

test("a drawing turns, and the keyboard or a corner resizes it", () => {
  const near = (value, expected) => assert.ok(Math.abs(value - expected) < 1e-9, `${value} for ${expected}`);
  const arrow = rotated({ ...make("arrow", 1, "#fff", {}, from), x2: 200 }, 1, Math.PI / 2);
  [[arrow.x1, 150], [arrow.y1, 50], [arrow.x2, 150], [arrow.y2, 150]].forEach(([value, expected]) => near(value, expected));
  const box = { ...make("rect", 1, "#fff", {}, from), x2: 200, y2: 150 };
  near(rotated(box, 1, 1).rot, 1);
  const larger = stretched(box, 10, 0, 1);
  assert.deepEqual([larger.x1, larger.y1, larger.x2, larger.y2], [100, 100, 210, 150]);
  const stroke = { ...make("pencil", 1, "#fff", {}, from), points: [from, { x: 200, y: 150 }] };
  const double = pulled(stroke, "se", { x: 200, y: 150 }, { x: 300, y: 200 }, false, 1);
  assert.deepEqual(path(double), [[100, 100], [300, 200]]);
});

test("a loupe stays round and a counter keeps its place, however they are sized", () => {
  const [free] = draw("zoom", [[180, 130]]);
  assert.deepEqual([free.x2, free.y2], [180, 180]);
  const larger = stretched(free, 10, 0, 1);
  assert.equal(larger.x2 - larger.x1, larger.y2 - larger.y1);
  assert.ok(larger.x2 > free.x2);
  const counter = make("count", 1, "#fff", {}, from);
  const { size, x1, y1 } = stretched(counter, 10, 0, 1);
  assert.deepEqual([size > counter.size, x1, y1], [true, 100, 100]);
  // They have no side to turn.
  for (const one of [free, counter, make("spot", 1, "#fff", {}, from), make("mask", 1, "#fff", {}, from)]) assert.equal(rotated(one, 1, 1), one);
});

test("a record gives back what was packed, and its place stays in the film", () => {
  const item = make("image", 7, "#ffffff", {}, from);
  const [picture, source] = [Uint8Array.of(1, 2, 3), Uint8Array.of(4, 5)];
  /** The answer of the core: a record, then the picture it was pasted from. */
  const answer = (shape) => {
    const record = pack(shape, picture);
    return Uint8Array.of(...new Uint8Array(Uint32Array.of(record.length).buffer), ...record, ...source).buffer;
  };
  const shape = { at: [1, 2, 3, 4], scale: 1.5, item, pasted: "ab" };
  const read = unpack(answer(shape));
  assert.deepEqual({ ...read, picture: [...read.picture], source: [...read.source] }, { ...shape, picture: [1, 2, 3], source: [4, 5] });
  assert.throws(() => unpack(answer({ ...shape, item: { ...item, kind: "script" } })));
  const box = (x1, y1) => ({ ...item, x1, y1, x2: x1 + 60, y2: y1 + 40 });
  assert.deepEqual(place(box(-20, 90.5), 1, [320, 120]), [0, 89, 41, 31]);
  assert.equal(place(box(400, 0), 1, [320, 120]), null);
});

test("a very curved arrow keeps its whole curve", () => {
  // Leaning, its curve goes further than its ends and its middle.
  const arrow = { ...make("arrow", 1, "#fff", {}, { x: 700, y: 200 }), x2: 1260, y2: 760, bend: 400 };
  const c = control(arrow);
  const curve = (t) => ["x", "y"].map((side) => (1 - t) ** 2 * arrow[side + 1] + 2 * t * (1 - t) * c[side] + t ** 2 * arrow[side + 2]);
  const [x, y, w, h] = place(arrow, 1, [1920, 1080]);
  for (let t = 0; t <= 1; t += 0.001) {
    const [px, py] = curve(t);
    assert.ok(px - 2 >= x && px + 2 <= x + w && py - 2 >= y && py + 2 <= y + h, `${t}: ${px}, ${py} outside ${[x, y, w, h]}`);
  }
});

test("a picture is a PNG any reader opens, with its transparency", async () => {
  const { crc32, inflateSync } = await import("node:zlib");
  const data = Uint8ClampedArray.of(255, 0, 0, 255, 1, 2, 3, 0, 0, 0, 255, 128, 9, 8, 7, 6);
  const file = Buffer.from(await encoded({ width: 1, height: 4, data }));
  assert.equal(file.subarray(0, 8).toString("latin1"), "\x89PNG\r\n\x1a\n");
  const chunks = {};
  for (let at = 8; at < file.length; at += 12 + file.readUInt32BE(at)) {
    const end = at + 8 + file.readUInt32BE(at);
    assert.equal(file.readUInt32BE(end), crc32(file.subarray(at + 4, end)));
    chunks[file.toString("latin1", at + 4, at + 8)] = file.subarray(at + 8, end);
  }
  assert.deepEqual([...chunks.IHDR], [0, 0, 0, 1, 0, 0, 0, 4, 8, 6, 0, 0, 0]);
  assert.deepEqual([...inflateSync(chunks.IDAT)], [0, 255, 0, 0, 255, 0, 1, 2, 3, 0, 0, 0, 0, 255, 128, 0, 9, 8, 7, 6]);
  assert.equal(chunks.IEND.length, 0);
});
