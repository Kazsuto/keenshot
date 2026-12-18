// Changes to the image itself: crop, cut out a strip, turn, flip, resize. Each gives a new image and the
// annotations that follow it; those the change cuts through are dropped and counted.
// Pixels are moved word by word, so a crop, a cut, a turn or a flip keeps every pixel exactly.

import { type Box, type Item, type Point, type Scene, bounds, centre, clamp, flatten, frame, make, moved } from "./annotations";

/** Rows (`h`) or columns (`v`) from `a` up to `b` to take out. */
export type Band = { dir: "h" | "v"; a: number; b: number };
export type Reshaped = { scene: Scene; items: Item[]; removed: number };
/** The smallest crop or strip, and the smallest piece a strip leaves on each side, in image pixels. */
export const MIN = 4;
/** A line of the image that a crop edge snaps to: an edge across this share of the image, at least. */
const LINE_SHARE = 0.2;
/** How different two neighbouring pixels must be (luma, 0 to 255) to make an edge. */
const CONTRAST = 24;
/** How many neighbours on each side a line must stand out from. */
const NEAR = 6;

export const words = (pixels: ImageData) => new Uint32Array(pixels.data.buffer, pixels.data.byteOffset, pixels.width * pixels.height);

function sceneOf(scene: Scene, pixels: ImageData): Scene {
  const base = new OffscreenCanvas(pixels.width, pixels.height);
  base.getContext("2d")!.putImageData(pixels, 0, 0);
  return { ...scene, base, pixels };
}

/** An annotation's area on the image; what lies outside the image is not seen, so it does not count. */
function seen(item: Item, scene: Scene): Box {
  const box = bounds(item, scene.scale);
  const [x, y] = [Math.max(0, box.x), Math.max(0, box.y)];
  return { x, y, w: Math.min(scene.pixels.width, box.x + box.w) - x, h: Math.min(scene.pixels.height, box.y + box.h) - y };
}

/** The most frequent colour of the image's outer ring of pixels, as a pixel word. */
export function borderColor(pixels: ImageData): number {
  const { width: w, height: h } = pixels;
  const all = words(pixels);
  const counts = new Map<number, number>();
  const add = (i: number) => counts.set(all[i], (counts.get(all[i]) ?? 0) + 1);
  for (let x = 0; x < w; x++) {
    add(x);
    add((h - 1) * w + x);
  }
  for (let y = 1; y < h - 1; y++) {
    add(y * w);
    add(y * w + w - 1);
  }
  return [...counts].reduce((best, next) => (next[1] > best[1] ? next : best))[0];
}
export const cssColor = (word: number) => `rgba(${word & 255}, ${(word >>> 8) & 255}, ${(word >>> 16) & 255}, ${(word >>> 24) / 255})`;

/** The image's long straight edges, where a crop edge snaps, with the image's own borders. */
export function edgeLines(pixels: ImageData): { cols: number[]; rows: number[] } {
  const { width: w, height: h, data } = pixels;
  const cols = new Uint32Array(w + 1);
  const rows = new Uint32Array(h + 1);
  let above = new Uint8Array(w);
  let line = new Uint8Array(w);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4;
      const luma = (data[i] * 77 + data[i + 1] * 150 + data[i + 2] * 29) >> 8;
      line[x] = luma;
      if (x && Math.abs(luma - line[x - 1]) > CONTRAST) cols[x]++;
      if (y && Math.abs(luma - above[x]) > CONTRAST) rows[y]++;
    }
    [above, line] = [line, above];
  }
  // A line is long enough to be a border, and stands out from its neighbours: texture or noise, edges
  // everywhere, makes none.
  const peaks = (counts: Uint32Array, across: number) => {
    const found = [0, counts.length - 1];
    for (let i = 1; i < counts.length - 1; i++) {
      if (counts[i] < across * LINE_SHARE) continue;
      let [top, sum, n] = [true, 0, 0];
      for (let j = Math.max(1, i - NEAR); j <= Math.min(counts.length - 2, i + NEAR); j++) {
        if (j === i) continue;
        if (counts[j] > counts[i] || (counts[j] === counts[i] && j < i)) top = false;
        [sum, n] = [sum + counts[j], n + 1];
      }
      if (top && counts[i] >= (2 * sum) / Math.max(n, 1)) found.push(i);
    }
    return found;
  };
  return { cols: peaks(cols, h), rows: peaks(rows, w) };
}

/** The nearest line within `reach`, or `v` itself. */
export function snapTo(v: number, lines: number[], reach: number) {
  let [best, gap] = [v, reach];
  for (const line of lines) {
    if (Math.abs(line - v) <= gap) [best, gap] = [line, Math.abs(line - v)];
  }
  return best;
}

/**
 * The crop box after its handle `key` moved by `d`. Moved edges snap; with a `ratio` (width / height), a corner
 * keeps it by its width, an edge by growing the other side about the middle. Never under `MIN`.
 */
export function reframed(start: Box, key: string, d: Point, ratio: number | null, snap: (v: number, vertical: boolean) => number): Box {
  let [l, t, r, b] = [start.x, start.y, start.x + start.w, start.y + start.h];
  if (key.includes("w")) l = Math.min(snap(l + d.x, true), r - MIN);
  if (key.includes("e")) r = Math.max(snap(r + d.x, true), l + MIN);
  if (key.includes("n")) t = Math.min(snap(t + d.y, false), b - MIN);
  if (key.includes("s")) b = Math.max(snap(b + d.y, false), t + MIN);
  if (ratio) {
    if (key.length === 2) {
      const h = Math.max((r - l) / ratio, MIN);
      if (key.includes("n")) t = b - h;
      else b = t + h;
    } else if (key === "e" || key === "w") {
      const [middle, h] = [(t + b) / 2, Math.max((r - l) / ratio, MIN)];
      [t, b] = [middle - h / 2, middle + h / 2];
    } else {
      const [middle, w] = [(l + r) / 2, Math.max((b - t) * ratio, MIN)];
      [l, r] = [middle - w / 2, middle + w / 2];
    }
  }
  return { x: l, y: t, w: r - l, h: b - t };
}

/** A new crop box drawn from `from` to `p`. */
export function spanned(from: Point, p: Point, ratio: number | null): Box {
  const w = Math.max(Math.abs(p.x - from.x), MIN);
  const h = ratio ? Math.max(w / ratio, MIN) : Math.max(Math.abs(p.y - from.y), MIN);
  return { x: p.x < from.x ? from.x - w : from.x, y: p.y < from.y ? from.y - h : from.y, w, h };
}

/** The first strip: across the middle, a tenth of the image thick; null when the image is too small to cut. */
export function middleBand(w: number, h: number, dir: "h" | "v" = "h"): Band | null {
  const length = dir === "h" ? h : w;
  if (length < 3 * MIN) return dir === "h" ? middleBand(w, h, "v") : null;
  const thick = Math.max(MIN, Math.round(length / 10));
  const a = Math.round((length - thick) / 2);
  return { dir, a, b: a + thick };
}

/**
 * Keeps the image inside `box`, which may reach past it: the added area takes `fill` (a pixel word), or stays
 * transparent. Annotations not wholly inside the box go.
 */
export function cropped(scene: Scene, items: Item[], box: Box, fill: number | null): Reshaped {
  const [x, y, w, h] = [Math.round(box.x), Math.round(box.y), Math.round(box.w), Math.round(box.h)];
  const source = scene.pixels;
  const out = new ImageData(w, h);
  const [from, to] = [words(source), words(out)];
  if (fill !== null) to.fill(fill);
  const [left, right] = [Math.max(0, -x), Math.min(w, source.width - x)];
  for (let row = Math.max(0, -y); row < h && y + row < source.height; row++) {
    const at = (y + row) * source.width + x;
    if (right > left) to.set(from.subarray(at + left, at + right), row * w + left);
  }
  const kept = items.filter((item) => {
    const area = seen(item, scene);
    return area.x >= x && area.y >= y && area.x + area.w <= x + w && area.y + area.h <= y + h;
  });
  return { scene: sceneOf(scene, out), items: kept.map((item) => moved(item, -x, -y)), removed: items.length - kept.length };
}

/** Takes the strip out and joins what was before and after it. Annotations touching the strip go; those after it follow. */
export function cutOut(scene: Scene, items: Item[], band: Band): Reshaped {
  const [a, b] = [Math.round(band.a), Math.round(band.b)];
  const gap = b - a;
  const source = scene.pixels;
  const { width: w, height: h } = source;
  const across = band.dir === "h";
  const out = across ? new ImageData(w, h - gap) : new ImageData(w - gap, h);
  const [from, to] = [words(source), words(out)];
  if (across) {
    to.set(from.subarray(0, a * w));
    to.set(from.subarray(b * w), a * w);
  } else {
    for (let row = 0; row < h; row++) {
      to.set(from.subarray(row * w, row * w + a), row * (w - gap));
      to.set(from.subarray(row * w + b, (row + 1) * w), row * (w - gap) + a);
    }
  }
  const next: Item[] = [];
  for (const item of items) {
    const area = seen(item, scene);
    const [start, end] = across ? [area.y, area.y + area.h] : [area.x, area.x + area.w];
    if (end <= a) next.push(item);
    else if (start >= b) next.push(across ? moved(item, 0, -gap) : moved(item, -gap, 0));
  }
  return { scene: sceneOf(scene, out), items: next, removed: items.length - next.length };
}

/** Kinds whose picture turns with the image; the others have their points carried. */
const UPRIGHT = ["text", "emoji", "image"];

/** An annotation after the image under it was turned or mirrored by `map`. */
function reoriented(item: Item, map: (p: Point) => Point, mirror: boolean, scale: number): Item {
  if (UPRIGHT.includes(item.kind)) {
    const c = centre(frame(item, scale));
    const to = map(c);
    return { ...moved(item, to.x - c.x, to.y - c.y), rot: mirror ? -item.rot : item.rot - Math.PI / 2 };
  }
  if (item.kind === "bubble") {
    // A bubble stays level: its centre and its tail are carried, its width kept.
    const [a, tail] = [map({ x: item.x1, y: item.y1 }), map({ x: item.tx, y: item.ty })];
    return { ...item, x1: a.x, y1: a.y, x2: a.x + item.x2 - item.x1, y2: a.y + item.y2 - item.y1, tx: tail.x, ty: tail.y };
  }
  const [a, b, tail] = [map({ x: item.x1, y: item.y1 }), map({ x: item.x2, y: item.y2 }), map({ x: item.tx, y: item.ty })];
  // A turned box keeps its turn (its sides swap); a mirrored one turns the other way, and so bends an arrow.
  return {
    ...item,
    x1: a.x,
    y1: a.y,
    x2: b.x,
    y2: b.y,
    tx: tail.x,
    ty: tail.y,
    points: item.points.map(map),
    rot: mirror ? -item.rot : item.rot,
    bend: mirror ? -item.bend : item.bend,
  };
}

/** Every pixel and annotation moved: a quarter turn to the left when `turn`, mirrored left to right otherwise. */
function rearranged(scene: Scene, items: Item[], turn: boolean): Reshaped {
  const source = scene.pixels;
  const { width: w, height: h } = source;
  const out = turn ? new ImageData(h, w) : new ImageData(w, h);
  const [from, to] = [words(source), words(out)];
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) to[turn ? (w - 1 - x) * h + y : y * w + w - 1 - x] = from[y * w + x];
  const map = (p: Point) => (turn ? { x: p.y, y: w - p.x } : { x: w - p.x, y: p.y });
  return { scene: sceneOf(scene, out), items: items.map((item) => reoriented(item, map, !turn, scene.scale)), removed: 0 };
}
export const turnedLeft = (scene: Scene, items: Item[]) => rearranged(scene, items, true);
export const flipped = (scene: Scene, items: Item[]) => rearranged(scene, items, false);

/** The largest side a resize gives, the WebView's canvas limit. */
export const MAX_SIDE = 16384;

/** The image at a new size; annotations scale with it, or melt into it when `flat`. */
export function resized(scene: Scene, items: Item[], width: number, height: number, flat: boolean): Reshaped {
  const [w, h] = [clamp(Math.round(width), 1, MAX_SIDE), clamp(Math.round(height), 1, MAX_SIDE)];
  const [fx, fy] = [w / scene.pixels.width, h / scene.pixels.height];
  const base = new OffscreenCanvas(w, h);
  const ctx = base.getContext("2d")!;
  ctx.imageSmoothingQuality = "high";
  ctx.drawImage(flat ? flatten(scene, items).canvas : scene.base, 0, 0, w, h);
  const f = Math.sqrt(fx * fy);
  const map = (p: Point) => ({ x: p.x * fx, y: p.y * fy });
  const scaled = (item: Item): Item => {
    const [a, b, tail] = [map({ x: item.x1, y: item.y1 }), map({ x: item.x2, y: item.y2 }), map({ x: item.tx, y: item.ty })];
    return { ...item, x1: a.x, y1: a.y, x2: b.x, y2: b.y, tx: tail.x, ty: tail.y, points: item.points.map(map), size: item.size * f, bend: item.bend * f };
  };
  return { scene: { ...scene, base, pixels: ctx.getImageData(0, 0, w, h) }, items: flat ? [] : items.map(scaled), removed: 0 };
}

/** A side of the image, where another one joins it. */
export type Side = "top" | "bottom" | "left" | "right";

/** The side of a `w` × `h` image nearest to `p`, measured as a share of the image across that side. */
export function sideOf(p: Point, w: number, h: number): Side {
  const shares: [Side, number][] = [["left", p.x / w], ["right", (w - p.x) / w], ["top", p.y / h], ["bottom", (h - p.y) / h]];
  return shares.reduce((best, next) => (next[1] < best[1] ? next : best))[0];
}

/**
 * Another image joined on `side`: the canvas grows by its size on that side, transparent where neither image lies,
 * and the picture `src` (`width` × `height`) becomes an image item `id` there, aligned on the top or left edge.
 * `null` when the canvas would pass `MAX_SIDE`.
 */
export function joined(scene: Scene, items: Item[], side: Side, width: number, height: number, id: number, src: number): (Reshaped & { added: Item }) | null {
  const { width: w, height: h } = scene.pixels;
  const across = side === "left" || side === "right";
  const [cw, ch] = across ? [w + width, Math.max(h, height)] : [Math.max(w, width), h + height];
  if (cw > MAX_SIDE || ch > MAX_SIDE) return null;
  // The image moves right of a picture joined on its left, down under one joined on its top.
  const [dx, dy] = [side === "left" ? width : 0, side === "top" ? height : 0];
  const grown = cropped(scene, items, { x: -dx, y: -dy, w: cw, h: ch }, null);
  const [x, y] = [side === "right" ? w : 0, side === "bottom" ? h : 0];
  const added = { ...make("image", id, "#000000", {}, { x, y }), src, x2: x + width, y2: y + height };
  return { ...grown, items: [...grown.items, added], added };
}

/** How far a box moved by `d` shifts to bring one of its edges or its middle onto a line within `reach`, per axis,
 * and the lines it then lies on. */
export function aligned(box: Box, d: Point, lines: { xs: number[]; ys: number[] }, reach: number) {
  const snap = (start: number, size: number, all: number[]) => {
    let [best, gap] = [0, reach];
    for (const edge of [start, start + size / 2, start + size]) {
      for (const line of all) if (Math.abs(line - edge) < gap) [best, gap] = [line - edge, Math.abs(line - edge)];
    }
    const at = [start, start + size / 2, start + size].map((edge) => edge + best);
    return { by: gap < reach ? best : 0, on: gap < reach ? [...new Set(all.filter((line) => at.some((edge) => Math.abs(line - edge) < 0.5)))] : [] };
  };
  const [x, y] = [snap(box.x + d.x, box.w, lines.xs), snap(box.y + d.y, box.h, lines.ys)];
  return { d: { x: d.x + x.by, y: d.y + y.by }, xs: x.on, ys: y.on };
}
