import assert from "node:assert/strict";
import { test } from "node:test";
import { fitArea, handleDrag, recordingFrame, outputSize } from "./selection.ts";

const screen = { width: 1920, height: 1080 };
const from = { x: 100, y: 120, width: 640, height: 360 };
const start = { from, edges: "se", x: 740, y: 480 };

test("a preset moves before shrinking, and a portrait fits the short screen", () => {
  assert.deepEqual(fitArea(screen, from, 1920, 1080), { x: 0, y: 0, ...screen });
  assert.deepEqual(fitArea(screen, undefined, 1080, 1920), { x: 656, y: 0, width: 608, height: 1080 });
  assert.deepEqual(fitArea(screen, from, 1300, 1500, false), { x: 100, y: 0, width: 1300, height: 1080 });
});

test("the frame loses only its last odd row and column, leaving the photo intact", () => {
  const photo = { ...from, width: 641, height: 361 };
  assert.deepEqual(recordingFrame(photo), from);
  assert.equal(photo.width, 641);
  assert.equal(photo.height, 361);
});

test("the size follows record::output_size and the GIF conversion follows the MP4", () => {
  const settings = { videoMax: "origin", videoDownscale: false, recGif: false, gifWidth: 480 };
  const large = { width: 3840, height: 2160 };
  assert.deepEqual(outputSize(large, 1.5, settings), large);
  settings.videoMax = "p1080";
  assert.deepEqual(outputSize(large, 1.5, settings), screen);
  assert.deepEqual(outputSize({ width: 1000, height: 2000 }, 1, settings), { width: 960, height: 1920 });
  settings.videoMax = "origin";
  settings.videoDownscale = true;
  assert.deepEqual(outputSize({ width: 1200, height: 900 }, 1.5, settings), { width: 800, height: 600 });
  settings.videoMax = "p720";
  assert.deepEqual(outputSize(screen, 1, settings), { width: 1280, height: 720 });
  settings.recGif = true;
  assert.deepEqual(outputSize(screen, 1, settings), { width: 480, height: 270 });
  assert.deepEqual(outputSize(from, 2, settings), { width: 320, height: 180 });
});

test("Shift uses the original proportions and releasing it resumes free movement at the displayed corner", () => {
  const drag = handleDrag(start, null, screen);
  const locked = { ...from, width: 800, height: 450 };
  assert.deepEqual(drag(900, 482, true, false), locked);
  assert.deepEqual(drag(900, 482, false, false), locked);
  assert.deepEqual(drag(902, 484, false, false), { ...locked, width: 802, height: 452 });
});

test("Ctrl steps on each free axis, including from the top left", () => {
  const drag = handleDrag({ from, edges: "nw", x: 100, y: 120 }, null, screen);
  const stepped = { x: 90, y: 140, width: 650, height: 340 };
  assert.deepEqual(drag(93, 141, false, true), stepped);
  assert.deepEqual(drag(93, 141, false, false), stepped);
  assert.deepEqual(drag(92, 141, false, false), { ...stepped, x: 89, width: 651 });
});

test("Ctrl and Shift step the leading dimension only and restore the previous lock", () => {
  const drag = handleDrag(start, 16 / 9, screen);
  const stepped = { ...from, width: 670, height: 377 };
  assert.deepEqual(drag(767, 481, true, true), stepped);
  assert.deepEqual(drag(767, 481, true, false), stepped);
  assert.deepEqual(drag(767, 481, false, false), stepped);
  assert.deepEqual(drag(787, 481, false, false), { ...from, width: 690, height: 388 });
  const reverse = handleDrag(start, null, screen);
  assert.deepEqual(reverse(767, 481, true, true), stepped);
  assert.deepEqual(reverse(767, 481, false, true), stepped);
  assert.deepEqual(reverse(777, 481, false, true), { ...stepped, width: 680 });
  const vertical = handleDrag({ ...start, edges: "s" }, null, screen);
  assert.deepEqual(vertical(748, 489, true, true), { ...from, width: 658, height: 370 });
  assert.deepEqual(vertical(748, 2000, true, true), { ...from, width: 1707, height: 960 });
});

test("a corner keeps its leading axis, and rounding video does not move the opposite edge", () => {
  const corner = handleDrag(start, null, screen);
  corner(760, 490, true, false);
  assert.deepEqual(corner(761, 502, true, false), { ...from, width: 661, height: 372 });
  const west = handleDrag({ from, edges: "w", x: 100, y: 120 }, null, screen, true);
  assert.deepEqual(west(91, 120, false, false), { ...from, x: 92, width: 648 });
});
