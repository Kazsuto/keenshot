// Where annotations, crop edges and strip edges snap: the lines they line up with, and how far they go to meet one.

import type { Box, Point } from "./annotations";

/** The nearest line within `reach`, or `v` itself. */
export function snapTo(v: number, lines: number[], reach: number) {
  let [best, gap] = [v, reach];
  for (const line of lines) {
    if (Math.abs(line - v) <= gap) [best, gap] = [line, Math.abs(line - v)];
  }
  return best;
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

/** The lines a moved or resized annotation lines up with: the canvas's edges and middle, and those of `boxes`. */
export function guideLines(width: number, height: number, boxes: Box[]) {
  const across = (start: number, size: number) => [start, start + size / 2, start + size];
  return {
    xs: [...across(0, width), ...boxes.flatMap((f) => across(f.x, f.w))],
    ys: [...across(0, height), ...boxes.flatMap((f) => across(f.y, f.h))],
  };
}

/** Where a side, a corner or a line's end dragged to `p` lands: its outer edge, `pad` past the handle (a stroke's
 * half), on the nearest line within `reach` along each axis it moves, with the lines it then lies on. A line's end
 * itself snaps. Other handles keep `p`. */
export function snappedHandle(p: Point, key: string, lines: { xs: number[]; ys: number[] }, reach: number, pad = 0) {
  const end = key === "a" || key === "b";
  if (!end && !/^[ns]?[ew]?$/.test(key)) return { p, xs: [], ys: [] };
  const snap = (v: number, side: number, all: number[]) => {
    if (!side && !end) return { v, on: [] };
    const edge = snapTo(v + side * pad, all, reach);
    return { v: edge - side * pad, on: all.includes(edge) ? [edge] : [] };
  };
  const x = snap(p.x, key.includes("e") ? 1 : key.includes("w") ? -1 : 0, lines.xs);
  const y = snap(p.y, key.includes("s") ? 1 : key.includes("n") ? -1 : 0, lines.ys);
  return { p: { x: x.v, y: y.v }, xs: x.on, ys: y.on };
}

/** Where a measure's end pointed at `p` lands, its other end at `o`: held level or upright with `lock` (Shift), then on
 * the image's nearest lines within `reach` (`cols` along x, `rows` along y), the held axis left where it is. */
export function measureEnd(o: Point, p: Point, lock: boolean, lines: { cols: number[]; rows: number[] } | null, reach: number): Point {
  const level = Math.abs(p.x - o.x) >= Math.abs(p.y - o.y);
  const q = lock ? (level ? { x: p.x, y: o.y } : { x: o.x, y: p.y }) : p;
  if (!lines) return q;
  return { x: lock && !level ? q.x : snapTo(q.x, lines.cols, reach), y: lock && level ? q.y : snapTo(q.y, lines.rows, reach) };
}
