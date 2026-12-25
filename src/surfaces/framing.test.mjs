import assert from "node:assert/strict";
import { test } from "node:test";
import { around, cropOf, drawn, flipped, gap, moved, nearest, recorded, retimed, room, sourceAt, stacked, turnedLeft, zoomOf, zoomRect } from "./framing.ts";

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

test("drawings that show together never share a row, and one that follows takes the row back", () => {
  const span = (start, end) => ({ start, end });
  assert.deepEqual(stacked([span(0, 10), span(5, 20), null, span(10, 12), span(11, 30), span(20, 25)]), [0, 1, 0, 0, 2, 0]);
  // Whatever the order they were drawn in.
  assert.deepEqual(stacked([span(20, 30), span(0, 20)]), [0, 0]);
  assert.deepEqual(stacked([]), []);
});

test("a zoom stretched against its neighbours stays between them", () => {
  const spans = [{ start: 0, end: 10 }, { start: 15, end: 20 }, { start: 30, end: 35 }];
  assert.deepEqual(room(spans, 1, 40), { start: 10, end: 30 });
  assert.deepEqual(room(spans, 2, 40), { start: 20, end: 40 });
  const shared = [{ start: 0, end: 11 }, { start: 10, end: 20 }];
  assert.deepEqual([room(shared, 0, 40).end, room(shared, 1, 40).start], [10, 11]);
});

test("a time of the film finds its place in the source, through cuts and speeds", () => {
  const span = (start, end) => ({ start, end });
  const parts = [[span(0, 100), span(0, 100)], [span(200, 300), span(100, 150)], [span(300, 310), span(150, 190)]];
  assert.deepEqual([0, 99, 100, 125, 150, 169, 170, 190].map((at) => sourceAt(parts, at)), [0, 99, 200, 250, 300, 304, 305, 310]);
  // Going faster, a tick of the film that falls between two of the source takes the later one, as the engine does.
  assert.deepEqual([0, 1, 2, 3, 4].map((at) => sourceAt([[span(0, 6), span(0, 4)]], at)), [0, 2, 3, 5, 6]);
  assert.equal(nearest([span(0, 5), null, span(9, 20), span(20, 30)], 10), 2);
});

test("a crop has whole pixels and even sides, inside the picture, and is none over all of it", () => {
  for (const from of [[0, 0], [1919.6, 1079.7], [3.4, 5.5], [960, 540]])
    for (const to of [[0, 0], [1920, 1080], [100.2, 99.9], [1850.5, 1013.3], from]) {
      const crop = cropOf(film, drawn(film, from, to, false, 96));
      if (!crop) continue;
      assert.ok(inside(crop) && crop.every(Number.isInteger), String(crop));
      const [w, h] = [crop[2] - crop[0], crop[3] - crop[1]];
      assert.ok(w >= 96 && h >= 96 && w % 2 === 0 && h % 2 === 0, String(crop));
    }
  assert.equal(cropOf(film, [0.2, 0, 1920, 1080]), null);
  // An odd or small side is kept whole.
  assert.deepEqual(cropOf([321, 60], [100, 0, 220, 60]), [100, 0, 220, 60]);
  assert.equal(cropOf([321, 60], [0, 10, 321, 50]), null);
});

test("each turn and flip acts on the film as it is shown", () => {
  // As `Reframe::turn`: the exchange of left and right first, then the turns.
  const turn = (rows) => rows[0].map((_, x) => rows.map((row) => row[x]).reverse());
  const mirror = (rows) => rows.map((row) => [...row].reverse());
  const shown = ({ mirror: on, turns }) => Array.from({ length: turns }).reduce(turn, on ? mirror(picture) : picture);
  const picture = [[0, 1, 2], [3, 4, 5]];
  for (const on of [false, true])
    for (let turns = 0; turns < 4; turns++) {
      const now = { mirror: on, turns };
      assert.deepEqual(shown(flipped(now)), mirror(shown(now)), JSON.stringify(now));
      assert.deepEqual(turn(shown(turnedLeft(now))), shown(now), JSON.stringify(now));
    }
});

test("a passage played in several steps lasts what each of them took from the take", () => {
  const span = (start, end) => ({ start, end });
  // A cut from 100 to 200, then two steps, twice and four times faster.
  const parts = [[span(0, 100), span(0, 100)], [span(200, 300), span(100, 150)], [span(300, 500), span(150, 200)], [span(500, 600), span(200, 300)]];
  assert.equal(recorded(parts, span(100, 200)), 300);
  assert.equal(recorded(parts, span(0, 300)), 500);
});

test("an edge of a sound changes the part that plays, and the whole block only its place", () => {
  // Twenty of a hundred are left before it, and the film ends before it does.
  const clip = { total: 100, start: 20, length: 60, percent: 50 };
  const span = (start, end) => ({ start, end });
  const shown = span(10, 50);
  const played = (next, side) => { const { start, length } = retimed(clip, shown, next, side); return [start, length]; };
  assert.deepEqual(played(span(40, 50), "all"), [20, 60]);
  // Its end stays where it was, even past the end of the film.
  assert.deepEqual(played(span(15, 50), "start"), [25, 55]);
  assert.deepEqual(played(span(0, 50), "start"), [10, 70]);
  assert.deepEqual(played(span(10, 30), "end"), [20, 20]);
  assert.deepEqual(played(span(10, 500), "end"), [20, 80]);
});
