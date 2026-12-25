// The geometry of the zooms, the masks and the crop of a video project. It imports only types, so `node --test` reads it.
import type { Clip, Rect, Reframe, Span } from "../commands";

export type Size = [number, number];
const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

/** The zoom factors `timeline.rs` accepts. */
export const FACTOR = { min: 1.01, max: 8 };
/** The speeds it accepts, as factors. */
export const SPEED = { min: 0.25, max: 16 };
const SMALLEST = 4;
/** The smallest side of a crop, as in `reframe.rs`. */
export const CROP = 96;

/** The part of the picture a zoom holds: it stays inside, as in `Zoom::crop`. */
export function zoomRect([w, h]: Size, [x, y]: [number, number], factor: number): Rect {
  const [width, height] = [w / factor, h / factor];
  const left = clamp(x - width / 2, 0, w - width);
  const top = clamp(y - height / 2, 0, h - height);
  return [left, top, left + width, top + height];
}

export const zoomOf = ([w]: Size, [left, top, right, bottom]: Rect) => ({
  center: [(left + right) / 2, (top + bottom) / 2] as [number, number],
  factor: clamp(w / (right - left), FACTOR.min, FACTOR.max),
});

/** The rectangle from a fixed corner to a dragged one. `zoom` keeps the film's proportions and its limits; else no side is under `least`. */
export function drawn([w, h]: Size, [ax, ay]: [number, number], [bx, by]: [number, number], zoom: boolean, least = SMALLEST): Rect {
  const [right, down] = [bx >= ax, by >= ay];
  const room = [right ? w - ax : ax, down ? h - ay : ay];
  let [width, height] = [Math.abs(bx - ax), Math.abs(by - ay)];
  if (zoom) {
    const narrow = w / FACTOR.max;
    const most = Math.min(room[0], (room[1] * w) / h, w / FACTOR.min);
    width = clamp(Math.max(width, (height * w) / h), narrow, Math.max(narrow, most));
    height = (width * h) / w;
  } else {
    width = clamp(width, Math.min(least, w), Math.max(least, room[0]));
    height = clamp(height, Math.min(least, h), Math.max(least, room[1]));
  }
  // Too near an edge for the smallest size, it slides back inside.
  return moved([w, h], [right ? ax : ax - width, down ? ay : ay - height, right ? ax + width : ax, down ? ay + height : ay], 0, 0);
}

export function moved([w, h]: Size, [left, top, right, bottom]: Rect, dx: number, dy: number): Rect {
  const [width, height] = [right - left, bottom - top];
  const x = clamp(left + dx, 0, Math.max(0, w - width));
  const y = clamp(top + dy, 0, Math.max(0, h - height));
  return [x, y, Math.min(w, x + width), Math.min(h, y + height)];
}

/** A drawn rectangle as a crop: whole pixels and the even sides a video needs. Null for the whole picture. */
export function cropOf([w, h]: Size, [left, top, right, bottom]: Rect): Rect | null {
  const side = (from: number, to: number, whole: number) => {
    const drawn = Math.round(to - from);
    const length = drawn >= whole ? whole : Math.max(drawn - (drawn % 2), Math.min(CROP, whole));
    const start = clamp(Math.round(from), 0, whole - length);
    return [start, start + length];
  };
  const [[x, r], [y, b]] = [side(left, right, w), side(top, bottom, h)];
  return r - x === w && b - y === h ? null : [x, y, r, b];
}

/** Turned once to the left, then flipped left to right, whatever the film already went through. */
export const turnedLeft = (now: Reframe): Reframe => ({ ...now, turns: (now.turns + 3) % 4 });
export const flipped = (now: Reframe): Reframe => ({ ...now, mirror: !now.mirror, turns: (4 - now.turns) % 4 });

/** Room for a copy of `length` after `from`, between the spans already there. */
export function gap(spans: Span[], from: number, length: number, duration: number) {
  const starts = [from, ...spans.map((s) => s.end)].filter((s) => s >= from).sort((a, b) => a - b);
  return starts.find((start) => start + length <= duration && spans.every((s) => start + length <= s.start || start >= s.end));
}

/** The free room around span `index`, which its neighbours limit. Going faster, two that touch can share a tick. */
export function room(spans: Span[], index: number, duration: number): Span {
  const { start, end } = spans[index];
  const others = spans.filter((_, i) => i !== index);
  return {
    start: Math.max(0, ...others.filter((s) => s.end <= start + 1).map((s) => s.end)),
    end: Math.min(duration, ...others.filter((s) => s.start >= end - 1).map((s) => s.start)),
  };
}

/** A passage for a zoom at `at`, from just before to a little after, or nothing inside another zoom. */
export function around(spans: Span[], at: number, duration: number, second: number): Span | undefined {
  if (at >= duration || spans.some((s) => s.start <= at && at < s.end)) return;
  return {
    start: Math.max(0, at - 0.8 * second, ...spans.filter((s) => s.end <= at).map((s) => s.end)),
    end: Math.min(duration, at + 2 * second, ...spans.filter((s) => s.start > at).map((s) => s.start)),
  };
}

/** The span that starts nearest to `at`: a source passage can start between two ticks of the film. */
export function nearest(spans: (Span | null)[], at: number): number {
  const far = (i: number) => Math.abs((spans[i]?.start ?? Infinity) - at);
  return spans.reduce((best, _, i) => (far(i) < far(best) ? i : best), 0);
}

/** The time in the source of what the film shows at `at`, rounded like `Segment::source_of`: up where it plays faster. */
export function sourceAt(parts: [Span, Span][], at: number): number {
  const [source, shown] = parts.find(([, shown]) => at < shown.end) ?? parts[parts.length - 1];
  const [far, length, wanted] = [at - shown.start, shown.end - shown.start, source.end - source.start].map(BigInt);
  const up = length < wanted ? length - 1n : 0n;
  return source.start + Number((far * wanted + up) / length);
}

/** How long the part of the source that shows in `span` is, without what is cut. */
export const recorded = (parts: [Span, Span][], span: Span): number =>
  parts.reduce((sum, [source, shown]) => shown.start < span.end && span.start < shown.end ? sum + source.end - source.start : sum, 0);

/**
 * The clip of a sound shown over `shown`, once its block is taken to `span`: moved whole, it plays the same part; an edge
 * changes that part, whose first moment stays where it was in the film. The end of the film can hide its own.
 */
export function retimed(clip: Clip, shown: Span, span: Span, side: keyof Span | "all"): Clip {
  const { total, start, length } = clip;
  if (side === "all") return clip;
  if (side === "end") return { ...clip, length: Math.min(total - start, span.end - shown.start) };
  const by = Math.max(-start, span.start - shown.start);
  return { ...clip, start: start + by, length: length - by };
}

/** The row of each span, so that none covers another: the first one that is free, in the order they start. */
export function stacked(spans: (Span | null)[]): number[] {
  const free: number[] = [];
  const rows = spans.map(() => 0);
  const order = spans.flatMap((span, index) => (span ? [{ span, index }] : [])).sort((a, b) => a.span.start - b.span.start);
  for (const { span, index } of order) {
    const row = free.findIndex((end) => end <= span.start);
    rows[index] = row < 0 ? free.length : row;
    free[rows[index]] = span.end;
  }
  return rows;
}
