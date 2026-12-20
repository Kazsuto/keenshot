// The 3D tilt: the strips of a perspective tilt follow one another without a gap, stay in the frame's box, read the
// whole box, and shrink towards the side that goes away; the isometric one fits the box; a project cannot ask for an
// unknown tilt. `node --test`.
import assert from "node:assert/strict";
import { registerHooks } from "node:module";
import { test } from "node:test";

// style.ts reaches the core through modules node cannot load; the tilt uses none of them.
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
const { paintTilt, sanitizeStyle } = await import("./style.ts");

/** A context that keeps its transform and records each `drawImage`, its destination in canvas pixels. */
function recorder() {
  let m = [1, 0, 0, 1, 0, 0];
  const saved = [];
  const apply = ([a, b, c, d, e, f]) => (m = [m[0] * a + m[2] * b, m[1] * a + m[3] * b, m[0] * c + m[2] * d, m[1] * c + m[3] * d, m[0] * e + m[2] * f + m[4], m[1] * e + m[3] * f + m[5]]);
  const at = (x, y) => [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]];
  const draws = [];
  return {
    draws,
    save: () => saved.push(m),
    restore: () => (m = saved.pop()),
    translate: (x, y) => apply([1, 0, 0, 1, x, y]),
    scale: (x, y) => apply([x, 0, 0, y, 0, 0]),
    transform: (...t) => apply(t),
    drawImage(_, sx, sy, sw, sh, dx, dy, dw, dh) {
      draws.push({ sx, sy, sw, sh, corners: [at(dx, dy), at(dx + dw, dy), at(dx + dw, dy + dh), at(dx, dy + dh)], dx, dy, dw, dh });
    },
  };
}

const box = { x: 40, y: 30, w: 800, h: 500 };
const near = (a, b) => Math.abs(a - b) < 1e-6;

for (const tilt of ["left", "right", "back"]) {
  test(`${tilt}: strips side by side, inside the box, reading all of it`, () => {
    const ctx = recorder();
    paintTilt(ctx, null, box, tilt);
    const rows = tilt === "back";
    const [start, along, across] = rows ? [box.y, box.h, box.w] : [box.x, box.w, box.h];
    const d = ctx.draws.map((s) => (rows ? { d0: s.dy, d1: s.dy + s.dh, s0: s.sy, s1: s.sy + s.sh, from: s.dx, span: s.dw } : { d0: s.dx, d1: s.dx + s.dw, s0: s.sx, s1: s.sx + s.sw, from: s.dy, span: s.dh }));
    for (let i = 1; i < d.length; i++) {
      assert.ok(near(d[i].d0, d[i - 1].d1), "no gap between two strips");
      assert.ok(near(d[i].s0, d[i - 1].s1), "the source goes on where it stopped");
    }
    assert.ok(near(d[0].s0, start) && near(d.at(-1).s1, start + along), "the whole box is read");
    assert.ok(d[0].d0 >= start - 1e-6 && d.at(-1).d1 <= start + along + 1e-6, "inside the box");
    const edge = rows ? box.x : box.y;
    for (const s of d) {
      assert.ok(s.span > 0 && s.span <= across + 1e-6);
      assert.ok(s.from >= edge - 1e-6 && s.from + s.span <= edge + across + 1e-6);
    }
    for (const s of ctx.draws) {
      assert.ok(near(rows ? s.sx : s.sy, edge) && near(rows ? s.sw : s.sh, across));
    }
    // The side that goes away is the shorter one; the near edge keeps the box's size.
    const [first, last] = [d[0].span, d.at(-1).span];
    if (tilt === "right") assert.ok(last < first && first > across - 2);
    else assert.ok(first < last && last > across - 2);
    assert.ok(Math.min(first, last) < across * 0.9, "the far side is clearly smaller");
  });
}

test("iso: the turned box fits the box", () => {
  const ctx = recorder();
  paintTilt(ctx, null, box, "iso");
  const [draw] = ctx.draws;
  const xs = draw.corners.map(([x]) => x);
  const ys = draw.corners.map(([, y]) => y);
  assert.ok(Math.min(...xs) >= box.x - 1e-6 && Math.max(...xs) <= box.x + box.w + 1e-6);
  assert.ok(Math.min(...ys) >= box.y - 1e-6 && Math.max(...ys) <= box.y + box.h + 1e-6);
  // A diamond as wide as the box, its top edge rising to the right: the top-left corner at the left, the top-right one on top.
  assert.ok(near(Math.max(...xs) - Math.min(...xs), box.w));
  assert.ok(near(draw.corners[0][0], Math.min(...xs)) && near(draw.corners[1][1], Math.min(...ys)));
});

test("a project keeps a known tilt and drops an unknown one", () => {
  assert.equal(sanitizeStyle({ tilt: "iso" }).tilt, "iso");
  assert.equal(sanitizeStyle({ tilt: "spin" }).tilt, "none");
  assert.equal(sanitizeStyle({}).tilt, "none");
});
