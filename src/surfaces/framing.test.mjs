import assert from "node:assert/strict";
import { test } from "node:test";
import { around, drawn, gap, moved, ramps, room, zoomOf, zoomRect } from "./framing.ts";

const film = [1920, 1080];
const inside = ([left, top, right, bottom]) => left >= 0 && top >= 0 && right <= 1920 && bottom <= 1080 && right > left && bottom > top;

test("a target drawn from any point keeps the film's proportions, inside the picture", () => {
  for (const from of [[0, 0], [1920, 1080], [1900, 5], [960, 540], [3, 1079]])
    for (const to of [[0, 0], [1920, 1080], [961, 541], [1920, 0], [0, 1080], from]) {
      const rect = drawn(film, from, to, true);
      assert.ok(inside(rect), `${from} ${to} ${rect}`);
      assert.ok(Math.abs((rect[2] - rect[0]) / (rect[3] - rect[1]) - 16 / 9) < 1e-6, `${from} ${to} ${rect}`);
      const { center, factor } = zoomOf(film, rect);
      assert.ok(factor >= 1.01 && factor <= 8 + 1e-9, String(factor));
      zoomRect(film, center, factor).forEach((side, i) => assert.ok(Math.abs(side - rect[i]) < 1e-6));
      assert.ok(inside(drawn(film, from, to, false)), `mask ${from} ${to}`);
    }
});

test("a mask pushed past an edge stops there at its full size", () => {
  assert.deepEqual(moved(film, [100, 100, 300, 200], 9999, -9999), [1720, 0, 1920, 100]);
});

test("a copy goes to the first free room after the original, or nowhere", () => {
  const spans = [{ start: 0, end: 10 }, { start: 15, end: 20 }];
  assert.equal(gap(spans, 10, 5, 40), 10);
  assert.equal(gap(spans, 10, 6, 40), 20);
  assert.equal(gap(spans, 10, 6, 25), undefined);
});

test("a zoom placed at a mark stays between its neighbours", () => {
  const spans = [{ start: 0, end: 95 }, { start: 110, end: 120 }];
  assert.deepEqual(around(spans, 100, 200, 10), { start: 95, end: 110 });
  assert.deepEqual(around(spans, 195, 200, 10), { start: 187, end: 200 });
  assert.equal(around(spans, 110, 200, 10), undefined);
  assert.deepEqual(around(spans, 120, 200, 10), { start: 120, end: 140 });
  // One whose whole passage is removed holds the join.
  const hidden = [{ start: 130, end: 130 }];
  assert.deepEqual(around(hidden, 135, 200, 10), { start: 130, end: 155 });
  assert.deepEqual(around(hidden, 130, 200, 10), { start: 130, end: 150 });
  assert.deepEqual(around(hidden, 125, 200, 10), { start: 117, end: 130 });
});

test("a zoom stretched against its neighbours or shortened stays valid", () => {
  const spans = [{ start: 0, end: 10 }, { start: 15, end: 20 }, { start: 30, end: 35 }];
  assert.deepEqual(room(spans, 1, 40), { start: 10, end: 30 });
  assert.deepEqual(room(spans, 2, 40), { start: 20, end: 40 });
  assert.deepEqual(ramps(10, 4, 6), { enter: 4, exit: 6 });
  const { enter, exit } = ramps(7, 5, 5);
  assert.ok(enter + exit <= 7 && enter === exit);
});
