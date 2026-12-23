// The annotations of the editor: their model, their geometry and how they are drawn.
// The canvas on screen and every output draw through `render`, so what leaves is what was shown.

import type { CSSProperties } from "react";
import type { AfterArea } from "../commands";

export type Point = { x: number; y: number };
export type Kind =
  | "rect"
  | "rectf"
  | "ell"
  | "ellf"
  | "line"
  | "arrow"
  | "path"
  | "pencil"
  | "hl"
  | "text"
  | "bubble"
  | "count"
  | "emoji"
  | "mask"
  | "spot"
  | "zoom"
  | "image"
  | "note"
  | "measure";

/**
 * One annotation. Positions are in pixels of the image; `size` (a stroke width or a font size) is in logical
 * pixels, drawn at the scale of the screen the editor opened on, so an annotation looks the same on any screen.
 * Every kind carries every field; the ones it does not use keep their defaults.
 */
export type Item = {
  kind: Kind;
  id: number;
  color: string;
  /** Two corners of a box, or the two ends of a line; the top-left of a text; the centre of a bubble or a counter. */
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  /** Explicit callout frame width in image pixels. Older callouts always fit their text. */
  bubbleWidth?: number;
  /** Turn about the centre, in radians: rectangles, ellipses, texts, emojis and images. */
  rot: number;
  size: number;
  /** Strength of a mask, darkness of a spotlight, magnification of a loupe, border of a bubble, first number of a counter. */
  value: number;
  /** Arrow style, text style, mask mode or spotlight shape. */
  style: string;
  /** Corners of a rectangle or a bubble: 0 sharp, 1 rounded, 2 round. */
  corner: number;
  /** How far the middle of an arrow is pushed sideways. */
  bend: number;
  /** Where a bubble points. */
  tx: number;
  ty: number;
  points: Point[];
  text: string;
  /** A path joins its last point to its first, and is filled. A counter shows letters. */
  closed: boolean;
  fill: boolean;
  letters: boolean;
  /** The picture of an image item: a key of `Scene.pictures`. */
  src: number;
  /** How a text or a bubble is written, the whole block at once. */
  bold: boolean;
  italic: boolean;
  underline: boolean;
  strike: boolean;
  align: Align;
  /** The typeface of a text or a bubble, one of `FONTS`; the mono styles keep their own. */
  font: string;
  /** A drop shadow under the annotation, when it is `shadowable`. */
  shadow: boolean;
  /** A note: open, or done once its problem is fixed; the agent's reply; the id of the capture taken after the fix, 0 for none,
   * and where the fix shows in it, `null` when the agent did not say. */
  state: "open" | "done";
  reply: string;
  after: number;
  afterArea: AfterArea | null;
};

export const ALIGNS = ["left", "center", "right"] as const;
export type Align = (typeof ALIGNS)[number];
/** The typefaces a text or a bubble can take: fonts every Windows 11 has, so a project looks the same on another PC. */
export const FONTS = ["Segoe UI", "Arial", "Georgia", "Times New Roman", "Consolas", "Segoe Print", "Ink Free", "Comic Sans MS", "Impact"];
/** The item's typeface, the default one for a name that is not in `FONTS` (a project written by hand). */
export const fontOf = (item: Pick<Item, "font">) => (FONTS.includes(item.font) ? item.font : FONTS[0]);

/** The settings each tool remembers for its next annotation. */
export const SETTINGS = ["size", "value", "style", "corner", "closed", "fill", "letters", "bold", "italic", "underline", "strike", "align", "font", "shadow"] as const;
export type Settings = Partial<Pick<Item, (typeof SETTINGS)[number] | "color">>;

export const DEFAULTS: Record<Kind, Settings> = {
  rect: { size: 4, corner: 1 },
  rectf: { corner: 1 },
  ell: { size: 4 },
  ellf: {},
  line: { size: 4 },
  arrow: { size: 4, style: "straight" },
  path: { size: 4 },
  pencil: { size: 4 },
  hl: { size: 20 },
  text: { size: 32, style: "standard" },
  bubble: { size: 18, value: 3, corner: 1 },
  count: { size: 28, value: 1 },
  emoji: { size: 64 },
  mask: { style: "pixels", value: 5 },
  spot: { value: 55, style: "rect" },
  zoom: { size: 120, value: 2, color: "#ffffff" },
  image: {},
  note: { size: 24 },
  measure: { size: 2 },
};

export const ARROW_STYLES = ["straight", "curved", "double", "thin"] as const;
export const TEXT_STYLES = ["standard", "mono", "outline", "box", "pill", "monobox", "fill"] as const;
export const MASK_MODES = ["pixels", "blur", "safe", "black"] as const;
/** A spotlight clears a rectangle or an ellipse; any other style, a project from before shapes, reads as a rectangle. */
export const SPOT_SHAPES = ["rect", "ellipse"] as const;

/** Kinds drawn in the current colour; the loupe keeps a ring colour of its own. */
export const COLORED: Kind[] = ["rect", "rectf", "ell", "ellf", "line", "arrow", "path", "pencil", "hl", "text", "bubble", "count", "note", "measure"];
/** Whether an annotation can take a drop shadow: the loupe and a mono box text keep a shadow of their own. */
export const shadowable = (item: Pick<Item, "kind" | "style">) =>
  [...COLORED, "emoji", "image"].includes(item.kind) && !(item.kind === "text" && item.style === "monobox");
/** Kinds that keep two corners and resize by eight handles. */
const BOXED: Kind[] = ["rect", "rectf", "ell", "ellf", "mask", "spot", "zoom", "emoji", "image"];
/** Kinds that turn by a handle; a point kind turns its points. */
export const ROTATES: Kind[] = ["rect", "rectf", "ell", "ellf", "text", "emoji", "image"];
const POINTS: Kind[] = ["path", "pencil", "hl"];
/** Kinds that stay square: the loupe is round, an emoji keeps its shape. */
const SQUARE: Kind[] = ["zoom", "emoji"];

/**
 * What the keys 1 to 6 set on an annotation: the field and its six values.
 * Emojis and loupes take a box side in logical pixels.
 */
export const STEPS: Partial<Record<Kind, { field: "size" | "value"; values: number[] }>> = {
  rect: { field: "size", values: [1, 2, 4, 6, 10, 16] },
  ell: { field: "size", values: [1, 2, 4, 6, 10, 16] },
  line: { field: "size", values: [1, 2, 4, 6, 10, 16] },
  measure: { field: "size", values: [1, 2, 4, 6, 10, 16] },
  arrow: { field: "size", values: [1, 2, 4, 6, 10, 16] },
  path: { field: "size", values: [1, 2, 4, 6, 10, 16] },
  pencil: { field: "size", values: [1, 2, 4, 6, 10, 16] },
  hl: { field: "size", values: [8, 12, 20, 28, 40, 56] },
  text: { field: "size", values: [12, 16, 24, 32, 48, 72] },
  bubble: { field: "size", values: [12, 14, 18, 24, 32, 48] },
  count: { field: "size", values: [16, 20, 28, 36, 48, 64] },
  emoji: { field: "size", values: [24, 32, 48, 64, 96, 128] },
  zoom: { field: "size", values: [60, 90, 120, 160, 220, 300] },
  mask: { field: "value", values: [1, 3, 5, 7, 9, 10] },
  spot: { field: "value", values: [20, 35, 50, 65, 80, 90] },
};

export function make(kind: Kind, id: number, color: string, settings: Settings, p: Point): Item {
  return {
    kind,
    id,
    color,
    x1: p.x,
    y1: p.y,
    x2: p.x,
    y2: p.y,
    rot: 0,
    size: 4,
    value: 0,
    style: "",
    corner: 0,
    bend: 0,
    tx: p.x,
    ty: p.y,
    points: [],
    text: "",
    closed: false,
    fill: false,
    letters: false,
    src: 0,
    bold: true,
    italic: false,
    underline: false,
    strike: false,
    align: "left",
    font: FONTS[0],
    shadow: false,
    state: "open",
    reply: "",
    after: 0,
    afterArea: null,
    ...DEFAULTS[kind],
    ...settings,
  };
}

/** What a drawing reads besides the annotations. */
export type Scene = {
  /** The image; a crop, a cut, a turn or a resize gives a new one. */
  base: ImageBitmap | OffscreenCanvas;
  /** The image's own pixels, read by masks and by the colour picker. */
  pixels: ImageData;
  /** The scale of the screen the editor opened on. */
  scale: number;
  pictures: Map<number, ImageBitmap>;
};

export type Box = { x: number; y: number; w: number; h: number };

const FONT = '"Segoe UI", sans-serif';
const MONO = '"Cascadia Mono", Consolas, monospace';
const EMOJI = '"Segoe UI Emoji", sans-serif';
export const LINE = 1.25;
const BOXES = ["box", "pill", "monobox", "fill"];

export const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);
/** Bold is the look texts always had: 700, or 500 in mono. */
export const font = (size: number, mono = false, bold = true, italic = false, family = FONTS[0]) =>
  `${italic ? "italic " : ""}${bold ? (mono ? 500 : 700) : 400} ${size}px ${mono ? MONO : `"${family}", ${FONT}`}`;
const measurer = new OffscreenCanvas(1, 1).getContext("2d")!;
export const isMono = (item: Item) => item.kind === "text" && (item.style === "mono" || item.style === "monobox");

/** A legacy bubble's x2, y2 are the start of the drag, even when it was horizontal. */
const wrapWidth = (item: Item) => {
  if (item.kind === "text") return Math.max(0, item.x2 - item.x1);
  const width = item.bubbleWidth;
  return item.kind === "bubble" && width && Number.isFinite(width) && width > 0 ? width : 0;
};

/** A line cut to fit `max`: at the spaces, or between letters for a word wider than `max`. The spaces that start the
 * line stay, as in the field it is typed in. */
function wrapped(line: string, max: number) {
  const fits = (part: string) => measurer.measureText(part).width <= max;
  const out: string[] = [];
  // Null until a word, even an empty one between two spaces, starts the line being filled.
  let current: string | null = null;
  for (const word of line.split(" ")) {
    const tried: string = current === null ? word : `${current} ${word}`;
    if (fits(tried)) {
      current = tried;
      continue;
    }
    if (current?.trim()) out.push(current);
    // Whole characters, so an emoji is never cut in two; the most that fit, found by halves.
    let chars = Array.from(word);
    while (chars.length > 1 && !fits(chars.join(""))) {
      let [n, most] = [1, chars.length - 1];
      while (n < most) {
        const mid = Math.ceil((n + most) / 2);
        if (fits(chars.slice(0, mid).join(""))) n = mid;
        else most = mid - 1;
      }
      out.push(chars.slice(0, n).join(""));
      chars = chars.slice(n);
    }
    current = chars.join("");
  }
  out.push(current ?? "");
  return out;
}

/** Where each line of a text or a bubble starts and how tall it is: its box hugs the lines written, or keeps the width
 * it was given, its lines cut to fit. */
export function textLayout(item: Item, scale: number) {
  const size = item.size * scale;
  const mono = isMono(item);
  const family = fontOf(item);
  measurer.font = font(size, mono, item.bold, item.italic, family);
  const metrics = measurer.measureText("Hg");
  const pad =
    item.kind === "bubble" ? { x: size * 0.6, y: size * 0.4 }
    : item.style === "pill" ? { x: size * 0.55, y: size * 0.15 }
    : BOXES.includes(item.style) ? { x: size * 0.35, y: size * 0.15 }
    : { x: 0, y: 0 };
  // A frame never narrower than one letter of the size.
  const given = wrapWidth(item);
  const wrap = given && Math.max(size, given - 2 * pad.x);
  const lines = item.text.split("\n").flatMap((line) => (wrap ? wrapped(line, wrap) : [line]));
  const widths = lines.map((line) => measurer.measureText(line).width);
  const width = wrap || Math.max(size / 3, ...widths);
  // The baseline sits where a text field puts it: the font's height centred in the line.
  const baseline = (size * LINE - metrics.fontBoundingBoxAscent - metrics.fontBoundingBoxDescent) / 2 + metrics.fontBoundingBoxAscent;
  const [w, h] = [width + 2 * pad.x, lines.length * size * LINE + 2 * pad.y];
  const [x, y] = item.kind === "bubble" ? [item.x1 - w / 2, item.y1 - h / 2] : [item.x1, item.y1];
  return { lines, widths, width, size, baseline, mono, family, wrap, pad, box: { x, y, w, h } };
}

export const extent = (points: Point[]): Box => {
  const xs = points.map((p) => p.x);
  const ys = points.map((p) => p.y);
  const [x, y] = [Math.min(...xs), Math.min(...ys)];
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
};

/** The control point of an arrow's curve: its middle pushed sideways by `bend`, doubled for a quadratic curve. */
export function control(item: Item): Point {
  const length = Math.hypot(item.x2 - item.x1, item.y2 - item.y1) || 1;
  const [nx, ny] = [-(item.y2 - item.y1) / length, (item.x2 - item.x1) / length];
  return { x: (item.x1 + item.x2) / 2 + nx * item.bend * 2, y: (item.y1 + item.y2) / 2 + ny * item.bend * 2 };
}

/** The middle of an arrow's curve, where its bending handle sits. */
export function curveMiddle(item: Item): Point {
  const c = control(item);
  return { x: (item.x1 + 2 * c.x + item.x2) / 4, y: (item.y1 + 2 * c.y + item.y2) / 4 };
}

/** A note marks a point when its two corners meet, an area otherwise. */
export const isPoint = (item: Pick<Item, "x1" | "y1" | "x2" | "y2">) => item.x1 === item.x2 && item.y1 === item.y2;

/** A note's numbered disc: on its point, or on the top-left corner of its area. */
export function badge(item: Item, scale: number) {
  return { x: Math.min(item.x1, item.x2), y: Math.min(item.y1, item.y2), r: (item.size * scale) / 2 };
}

/** The box an annotation turns about and resizes by, before its turn and without its stroke. */
export function frame(item: Item, scale: number): Box {
  if (item.kind === "text" || item.kind === "bubble") return textLayout(item, scale).box;
  if (item.kind === "count" || (item.kind === "note" && isPoint(item))) {
    const r = (item.size * scale) / 2;
    return { x: item.x1 - r, y: item.y1 - r, w: 2 * r, h: 2 * r };
  }
  if (POINTS.includes(item.kind)) return extent(item.points);
  const ends = [{ x: item.x1, y: item.y1 }, { x: item.x2, y: item.y2 }];
  if (item.kind === "arrow") ends.push(curveMiddle(item));
  return extent(ends);
}

export const centre = (box: Box): Point => ({ x: box.x + box.w / 2, y: box.y + box.h / 2 });
export const turn = (p: Point, o: Point, angle: number): Point => {
  const [c, s] = [Math.cos(angle), Math.sin(angle)];
  return { x: o.x + (p.x - o.x) * c - (p.y - o.y) * s, y: o.y + (p.x - o.x) * s + (p.y - o.y) * c };
};

/** Where the text field sits over a text or a bubble being typed, and how it looks. `k`: pixels of the page for one of the image. */
export function fieldStyle(item: Item, scale: number, k: number): CSSProperties {
  const layout = textLayout(item, scale);
  const c = centre(layout.box);
  const [left, top] = [(layout.box.x + layout.pad.x) * k, (layout.box.y + layout.pad.y) * k];
  const color = item.kind === "bubble" ? "#161618" : item.style === "fill" ? "#ffffff" : item.color;
  return {
    left,
    top,
    minWidth: item.size * scale * k * 0.34,
    // Given a width, the field wraps its lines as the canvas does: at the spaces, or inside a word too long.
    ...(layout.wrap ? { width: layout.wrap * k, whiteSpace: "pre-wrap", overflowWrap: "anywhere" } : {}),
    color,
    caretColor: color,
    font: font(layout.size * k, layout.mono, item.bold, item.italic, layout.family),
    textAlign: item.align,
    textDecorationLine: [item.underline && "underline", item.strike && "line-through"].filter(Boolean).join(" ") || "none",
    lineHeight: LINE,
    transform: item.rot ? `rotate(${item.rot}rad)` : undefined,
    transformOrigin: `${c.x * k - left}px ${c.y * k - top}px`,
  };
}

/** The rectangle an annotation covers on the image, its stroke, its turn and a bubble's tail included. */
export function bounds(item: Item, scale: number): Box {
  const box = frame(item, scale);
  if (item.kind === "note") {
    const b = badge(item, scale);
    const out = extent([{ x: box.x, y: box.y }, { x: box.x + box.w, y: box.y + box.h }, { x: b.x - b.r, y: b.y - b.r }, { x: b.x + b.r, y: b.y + b.r }]);
    return { x: out.x - scale, y: out.y - scale, w: out.w + 2 * scale, h: out.h + 2 * scale };
  }
  const c = centre(box);
  const corners = [
    { x: box.x, y: box.y },
    { x: box.x + box.w, y: box.y },
    { x: box.x, y: box.y + box.h },
    { x: box.x + box.w, y: box.y + box.h },
  ].map((p) => turn(p, c, item.rot));
  if (item.kind === "bubble") corners.push({ x: item.tx, y: item.ty });
  if (item.kind === "measure") {
    const { box: label } = measureLabel(item, scale);
    const t = tickOf(item, scale);
    return extent([
      { x: box.x - t, y: box.y - t },
      { x: box.x + box.w + t, y: box.y + box.h + t },
      { x: label.x, y: label.y },
      { x: label.x + label.w, y: label.y + label.h },
    ]);
  }
  const stroked = ["rect", "ell", "line", "arrow", "path", "pencil", "hl"].includes(item.kind);
  const half = stroked ? item.size * scale * (item.kind === "arrow" ? 2 : 0.5) : 0;
  const out = extent(corners);
  return { x: out.x - half, y: out.y - half, w: out.w + 2 * half, h: out.h + 2 * half };
}

const segmentDistance = (p: Point, a: Point, b: Point) => {
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const along = clamp(((p.x - a.x) * dx + (p.y - a.y) * dy) / (dx * dx + dy * dy || 1), 0, 1);
  return Math.hypot(p.x - a.x - along * dx, p.y - a.y - along * dy);
};
const polylineDistance = (p: Point, points: Point[], closed: boolean) => {
  const all = closed ? [...points, points[0]] : points;
  if (all.length === 1) return Math.hypot(p.x - all[0].x, p.y - all[0].y);
  let best = Infinity;
  for (let i = 1; i < all.length; i++) best = Math.min(best, segmentDistance(p, all[i - 1], all[i]));
  return best;
};
const insidePolygon = (p: Point, points: Point[]) => {
  let inside = false;
  for (let i = 0, j = points.length - 1; i < points.length; j = i++) {
    const [a, b] = [points[i], points[j]];
    if (a.y > p.y !== b.y > p.y && p.x < ((b.x - a.x) * (p.y - a.y)) / (b.y - a.y) + a.x) inside = !inside;
  }
  return inside;
};
/** The points of an arrow's curve, close enough to stand for it. */
export const curvePoints = (item: Item) => {
  const c = control(item);
  return Array.from({ length: 21 }, (_, i) => {
    const t = i / 20;
    const [a, b, d] = [(1 - t) * (1 - t), 2 * t * (1 - t), t * t];
    return { x: a * item.x1 + b * c.x + d * item.x2, y: a * item.y1 + b * c.y + d * item.y2 };
  });
};

/** True when point `p` is on the item, `reach` image pixels around it counted. */
export function hits(item: Item, p: Point, scale: number, reach: number) {
  const box = frame(item, scale);
  const q = item.rot ? turn(p, centre(box), -item.rot) : p;
  const half = (item.size * scale) / 2 + reach;
  const inBox = q.x >= box.x - reach && q.x <= box.x + box.w + reach && q.y >= box.y - reach && q.y <= box.y + box.h + reach;
  switch (item.kind) {
    case "rect": {
      // A rectangle is taken by its outline only, so another one can be drawn inside it.
      const outside = q.x < box.x - half || q.x > box.x + box.w + half || q.y < box.y - half || q.y > box.y + box.h + half;
      const inside = q.x > box.x + half && q.x < box.x + box.w - half && q.y > box.y + half && q.y < box.y + box.h - half;
      return !outside && !inside;
    }
    case "ell":
    case "ellf":
    case "zoom":
    case "count": {
      const [a, b] = [box.w / 2 || 1, box.h / 2 || 1];
      const c = centre(box);
      const d = Math.hypot((q.x - c.x) / a, (q.y - c.y) / b);
      if (item.kind !== "ell") return d <= 1 + reach / Math.min(a, b);
      return Math.abs(d - 1) * Math.min(a, b) <= half;
    }
    case "line":
      return segmentDistance(q, { x: item.x1, y: item.y1 }, { x: item.x2, y: item.y2 }) <= half;
    case "measure": {
      // Its line, a tick, or its label.
      const label = measureLabel(item, scale).box;
      const onLabel = q.x >= label.x - reach && q.x <= label.x + label.w + reach && q.y >= label.y - reach && q.y <= label.y + label.h + reach;
      return onLabel || segmentDistance(q, { x: item.x1, y: item.y1 }, { x: item.x2, y: item.y2 }) <= Math.max(half, tickOf(item, scale) / 2 + reach);
    }
    case "arrow":
      return polylineDistance(q, curvePoints(item), false) <= half;
    case "path":
      return polylineDistance(q, item.points, item.closed) <= half || (item.fill && item.closed && insidePolygon(q, item.points));
    case "pencil":
    case "hl":
      return polylineDistance(q, item.points, false) <= half;
    case "bubble":
      return inBox || segmentDistance(q, centre(box), { x: item.tx, y: item.ty }) <= reach + 4 * scale;
    case "note": {
      // Its disc, or the outline of its area: another note can go inside the area.
      const b = badge(item, scale);
      if (Math.hypot(q.x - b.x, q.y - b.y) <= b.r + reach) return true;
      const edge = scale + reach;
      const near = q.x >= box.x - edge && q.x <= box.x + box.w + edge && q.y >= box.y - edge && q.y <= box.y + box.h + edge;
      return !isPoint(item) && near && !(q.x > box.x + edge && q.x < box.x + box.w - edge && q.y > box.y + edge && q.y < box.y + box.h - edge);
    }
    default:
      return inBox;
  }
}

/** True when the item lies inside the rectangle, or when it touches it with `touching`. */
export function inside(item: Item, area: Box, scale: number, touching: boolean) {
  const b = bounds(item, scale);
  if (touching) return b.x <= area.x + area.w && b.x + b.w >= area.x && b.y <= area.y + area.h && b.y + b.h >= area.y;
  return b.x >= area.x && b.y >= area.y && b.x + b.w <= area.x + area.w && b.y + b.h <= area.y + area.h;
}

/** A handle: a box side or corner, an end, the bend of an arrow, a bubble's tail, the turn, or a path's point. */
export type HandleKey = "nw" | "n" | "ne" | "e" | "se" | "s" | "sw" | "w" | "a" | "b" | "bend" | "tail" | "rot" | `v${number}`;
const SIDES: HandleKey[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/** The handles of an item and where they are on the image; the turning handle sits `lift` image pixels above it. */
export function handlesOf(item: Item, scale: number, lift: number): { key: HandleKey; p: Point }[] {
  const box = frame(item, scale);
  const c = centre(box);
  const at = (key: HandleKey): Point => {
    const x = key.includes("w") ? box.x : key.includes("e") ? box.x + box.w : c.x;
    const y = key.includes("n") ? box.y : key.includes("s") ? box.y + box.h : c.y;
    return turn({ x, y }, c, item.rot);
  };
  const out: { key: HandleKey; p: Point }[] = [];
  if (BOXED.includes(item.kind) || (item.kind === "note" && !isPoint(item))) {
    const keys = SQUARE.includes(item.kind) ? SIDES.filter((key) => key.length === 2) : SIDES;
    out.push(...keys.map((key) => ({ key, p: at(key) })));
  }
  // A text or a bubble is given a width by its sides: its lines then wrap.
  if (item.kind === "text" || item.kind === "bubble") out.push({ key: "w", p: at("w") }, { key: "e", p: at("e") });
  if (item.kind === "line" || item.kind === "arrow" || item.kind === "measure") {
    out.push({ key: "a", p: { x: item.x1, y: item.y1 } }, { key: "b", p: { x: item.x2, y: item.y2 } });
  }
  if (item.kind === "arrow") out.push({ key: "bend", p: curveMiddle(item) });
  if (item.kind === "bubble") out.push({ key: "tail", p: { x: item.tx, y: item.ty } });
  if (item.kind === "path") out.push(...item.points.map((p, i) => ({ key: `v${i}` as HandleKey, p })));
  if (ROTATES.includes(item.kind) || POINTS.includes(item.kind)) {
    out.push({ key: "rot", p: turn({ x: c.x, y: box.y - lift }, c, item.rot) });
  }
  return out;
}

/** Point `p` held from the fixed point `o`: by steps of 45°, or square for a box. */
export function held(o: Point, p: Point, square: boolean): Point {
  const [dx, dy] = [p.x - o.x, p.y - o.y];
  if (square) {
    const side = Math.max(Math.abs(dx), Math.abs(dy));
    return { x: o.x + Math.sign(dx || 1) * side, y: o.y + Math.sign(dy || 1) * side };
  }
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
  const length = Math.hypot(dx, dy);
  return { x: o.x + Math.cos(angle) * length, y: o.y + Math.sin(angle) * length };
}

export function moved(item: Item, dx: number, dy: number): Item {
  return {
    ...item,
    x1: item.x1 + dx,
    y1: item.y1 + dy,
    x2: item.x2 + dx,
    y2: item.y2 + dy,
    tx: item.tx + dx,
    ty: item.ty + dy,
    points: item.points.map((p) => ({ x: p.x + dx, y: p.y + dy })),
  };
}

/** The item while it is drawn from `from` to `p`; Shift (or a square kind) holds the shape. */
export function drawn(start: Item, from: Point, p: Point, shift: boolean): Item {
  if (start.kind === "pencil") return start; // points are added as the pointer moves
  const square = BOXED.includes(start.kind) || start.kind === "note";
  const q = shift || SQUARE.includes(start.kind) ? held(from, p, square) : p;
  return { ...start, x2: q.x, y2: q.y };
}

const STEP15 = Math.PI / 12;

/** The item while its handle `key` is dragged from `from` to `p`. */
export function dragged(start: Item, key: HandleKey, from: Point, p: Point, shift: boolean, scale: number): Item {
  const box = frame(start, scale);
  const c = centre(box);
  if (key === "a" || key === "b") {
    const other = key === "a" ? { x: start.x2, y: start.y2 } : { x: start.x1, y: start.y1 };
    const q = shift ? held(other, p, false) : p;
    return key === "a" ? { ...start, x1: q.x, y1: q.y } : { ...start, x2: q.x, y2: q.y };
  }
  if (key === "bend") {
    const length = Math.hypot(start.x2 - start.x1, start.y2 - start.y1) || 1;
    const [nx, ny] = [-(start.y2 - start.y1) / length, (start.x2 - start.x1) / length];
    return { ...start, bend: (p.x - (start.x1 + start.x2) / 2) * nx + (p.y - (start.y1 + start.y2) / 2) * ny };
  }
  if (key === "tail") return { ...start, tx: p.x, ty: p.y };
  if (key.startsWith("v")) {
    const index = Number(key.slice(1));
    return { ...start, points: start.points.map((point, i) => (i === index ? p : point)) };
  }
  if (key === "rot") {
    const angleOf = (q: Point) => Math.atan2(q.y - c.y, q.x - c.x);
    if (POINTS.includes(start.kind)) {
      let delta = angleOf(p) - angleOf(from);
      if (shift) delta = Math.round(delta / STEP15) * STEP15;
      return { ...start, points: start.points.map((point) => turn(point, c, delta)) };
    }
    let angle = angleOf(p) + Math.PI / 2;
    if (shift) angle = Math.round(angle / STEP15) * STEP15;
    return { ...start, rot: angle };
  }
  const q = turn(p, c, -start.rot);
  if (start.kind === "text" || start.kind === "bubble") {
    // A side sets the width the lines wrap at, one letter of the size at least; the other side stays where it is.
    const least = start.size * scale + 2 * textLayout(start, scale).pad.x;
    const [l, r] = key === "w" ? [Math.min(q.x, box.x + box.w - least), box.x + box.w] : [box.x, Math.max(q.x, box.x + least)];
    const at = turn({ x: (l + r) / 2, y: c.y }, c, start.rot);
    if (start.kind === "bubble") return { ...start, x1: at.x, y1: at.y, bubbleWidth: r - l };
    const text = { ...start, x1: at.x - (r - l) / 2, x2: at.x + (r - l) / 2 };
    const y = start.rot ? at.y - textLayout(text, scale).box.h / 2 : box.y;
    return { ...text, y1: y, y2: y };
  }
  // A side or a corner: the opposite one stays where it is on the image, whatever the turn.
  const [left, right, top, bottom] = [box.x - c.x, box.x + box.w - c.x, box.y - c.y, box.y + box.h - c.y];
  let [fx, mx] = key.includes("w") ? [right, q.x - c.x] : key.includes("e") ? [left, q.x - c.x] : [left, right];
  let [fy, my] = key.includes("n") ? [bottom, q.y - c.y] : key.includes("s") ? [top, q.y - c.y] : [top, bottom];
  if (SQUARE.includes(start.kind) || (shift && key.length === 2)) {
    const side = Math.max(Math.abs(mx - fx), Math.abs(my - fy));
    mx = fx + Math.sign(mx - fx || 1) * side;
    my = fy + Math.sign(my - fy || 1) * side;
  }
  const middle = turn({ x: c.x + (fx + mx) / 2, y: c.y + (fy + my) / 2 }, c, start.rot);
  const [w, h] = [Math.abs(mx - fx), Math.abs(my - fy)];
  return { ...start, x1: middle.x - w / 2, y1: middle.y - h / 2, x2: middle.x + w / 2, y2: middle.y + h / 2 };
}

/** The box of each word of the image, `[x, y, width, height]`, line by line, as the OCR reads them. */
export type Words = [number, number, number, number][][];
/** The words taken on one line: its index among the lines read, and its first and last word taken. */
export type Run = { line: number; first: number; last: number };

/**
 * The words a drag from `from` to `to` takes, as a text selection does: from the word pressed to the word reached,
 * in reading order, one run per line. A press counts on a line within a quarter of its height above and below and a
 * height past its ends; elsewhere it takes nothing (null), or, with `anywhere`, starts on the nearest line.
 */
export function runs(lines: Words, from: Point, to: Point, anywhere = false): Run[] | null {
  const rows = lines.flatMap((words, line) => {
    if (!words.length) return [];
    const [top, bottom] = [Math.min(...words.map((w) => w[1])), Math.max(...words.map((w) => w[1] + w[3]))];
    const [left, right] = [Math.min(...words.map((w) => w[0])), Math.max(...words.map((w) => w[0] + w[2]))];
    return [{ line, words, top, bottom, left, right, h: bottom - top }];
  });
  const off = (r: (typeof rows)[number], q: Point) => (q.y < r.top ? r.top - q.y : Math.max(0, q.y - r.bottom));
  const nearest = (q: Point, first: number) => rows.reduce((best, r, i) => (off(r, q) < off(rows[best], q) ? i : best), first);
  let start = rows.findIndex((r) => from.y >= r.top - r.h / 4 && from.y <= r.bottom + r.h / 4 && from.x >= r.left - r.h && from.x <= r.right + r.h);
  if (start < 0 && anywhere && rows.length) start = nearest(from, 0);
  if (start < 0) return null;
  const end = nearest(to, start);
  const wordAt = (words: Words[number], x: number) => {
    const gap = (w: Words[number][number]) => (x < w[0] ? w[0] - x : Math.max(0, x - w[0] - w[2]));
    return words.reduce((best, w, i) => (gap(w) < gap(words[best]) ? i : best), 0);
  };
  let [a, b] = [
    { row: start, word: wordAt(rows[start].words, from.x) },
    { row: end, word: wordAt(rows[end].words, to.x) },
  ];
  if (b.row < a.row || (b.row === a.row && b.word < a.word)) [a, b] = [b, a];
  return rows.slice(a.row, b.row + 1).map((r, i) => ({
    line: r.line,
    first: i === 0 ? a.word : 0,
    last: a.row + i === b.row ? b.word : r.words.length - 1,
  }));
}

/**
 * The words and their text without those whose box touches one of `hidden`: what a mask covers is neither taken nor
 * copied. `texts` holds each word's text, line by line, as `lines` holds its box.
 */
export function unmasked(lines: Words, texts: string[][], hidden: Box[]): { words: Words; texts: string[][] } {
  const touches = (w: Words[number][number]) => hidden.some((b) => w[0] <= b.x + b.w && w[0] + w[2] >= b.x && w[1] <= b.y + b.h && w[1] + w[3] >= b.y);
  const kept = lines.map((words) => words.flatMap((w, i) => (touches(w) ? [] : [i])));
  return { words: kept.map((ids, line) => ids.map((i) => lines[line][i])), texts: kept.map((ids, line) => ids.map((i) => texts[line]?.[i] ?? "")) };
}

/** Every word read, line by line. */
export const everything = (lines: Words): Run[] => lines.flatMap((words, line) => (words.length ? [{ line, first: 0, last: words.length - 1 }] : []));

/** One band per run: the height of its line, from its first word to its last, `pad` heights of the line around. */
export const bands = (lines: Words, taken: Run[], pad: number): Box[] =>
  taken.map(({ line, first, last }) => {
    const words = lines[line];
    const [top, bottom] = [Math.min(...words.map((w) => w[1])), Math.max(...words.map((w) => w[1] + w[3]))];
    const [a, b, room] = [words[first], words[last], (bottom - top) * pad];
    return { x: a[0] - room, y: top - room, w: b[0] + b[2] - a[0] + 2 * room, h: bottom - top + 2 * room };
  });

/** The text of the words taken, `texts` being each word's text line by line: one line of text per run. */
export const textOf = (texts: string[][], taken: Run[]) => taken.map(({ line, first, last }) => texts[line].slice(first, last + 1).join(" ")).join("\n");

/** Room a highlighted band leaves around its words, in heights of its line. */
const HL_PAD = 0.15;

/**
 * What a highlighter dragged from `from` to `to` covers, as a text selection does: from the word pressed to the
 * word reached, one band per line. Null when `from` is on no line of text.
 */
export function passage(lines: Words, from: Point, to: Point): Box[] | null {
  const taken = runs(lines, from, to);
  return taken && bands(lines, taken, HL_PAD);
}

/** A highlighter band as the highlighter draws it: a stroke through its middle, as thick as the band. */
export const highlightBand = (item: Item, box: Box, scale: number): Item => ({
  ...item,
  points: [{ x: box.x, y: box.y + box.h / 2 }, { x: box.x + box.w, y: box.y + box.h / 2 }],
  size: box.h / scale,
});

/** Too small to keep: a click that drew nothing. */
export function tiny(item: Item) {
  if (item.kind === "pencil" || item.kind === "hl") return item.points.length < 2;
  if (["text", "bubble", "count", "path", "emoji", "image"].includes(item.kind)) return false;
  return Math.abs(item.x2 - item.x1) < 3 && Math.abs(item.y2 - item.y1) < 3;
}

/** The label of the `index`-th counter: from the first number, in digits or in letters (A, B... Z, AA). */
export function counterLabel(first: Item, index: number) {
  if (!first.letters) return String(first.value + index);
  let n = Math.max(0, first.value - 1) + index;
  let label = "";
  do {
    label = String.fromCharCode(65 + (n % 26)) + label;
    n = Math.floor(n / 26) - 1;
  } while (n >= 0);
  return label;
}

type Context = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

/** A pseudo-random sequence from a seed: masks draw the same noise on screen and in every output. */
export function random(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** The image's pixels in `area`, in blocks of `block` pixels, each the block's mean colour shifted by noise. */
function pixelate(pixels: ImageData, area: Box, block: number, noise: number, seed: number) {
  const out = new ImageData(area.w, area.h);
  const next = random(seed);
  for (let by = 0; by < area.h; by += block) {
    for (let bx = 0; bx < area.w; bx += block) {
      const sum = [0, 0, 0, 0];
      let count = 0;
      for (let y = by; y < Math.min(by + block, area.h); y++) {
        const sy = area.y + y;
        if (sy < 0 || sy >= pixels.height) continue;
        for (let x = bx; x < Math.min(bx + block, area.w); x++) {
          const sx = area.x + x;
          if (sx < 0 || sx >= pixels.width) continue;
          const i = (sy * pixels.width + sx) * 4;
          for (let ch = 0; ch < 4; ch++) sum[ch] += pixels.data[i + ch];
          count++;
        }
      }
      const shift = [0, 1, 2].map(() => (next() * 2 - 1) * noise);
      const colour = sum.map((value, ch) => clamp(Math.round(value / (count || 1) + (ch < 3 ? shift[ch] : 0)), 0, 255));
      for (let y = by; y < Math.min(by + block, area.h); y++) {
        for (let x = bx; x < Math.min(bx + block, area.w); x++) out.data.set(colour, (y * area.w + x) * 4);
      }
    }
  }
  return out;
}

/** One computed mask per annotation, with what it was computed for: a mask that moves replaces its own entry. */
const masks = new Map<number, { key: string; canvas: OffscreenCanvas }>();
/** The pixels the cached masks were computed from: another image empties the cache. */
let masked: ImageData | undefined;

/**
 * What a mask puts over its area, computed from the image and the added pictures under it. Each mode adds noise
 * or takes everything out, so the masked content cannot be rebuilt from the image that leaves.
 */
function maskImage(item: Item, scene: Scene): { canvas: OffscreenCanvas; area: Box } | null {
  const box = frame(item, scene.scale);
  const [x, y] = [Math.max(0, Math.floor(box.x)), Math.max(0, Math.floor(box.y))];
  const [w, h] = [Math.min(scene.pixels.width, Math.ceil(box.x + box.w)) - x, Math.min(scene.pixels.height, Math.ceil(box.y + box.h)) - y];
  if (w < 1 || h < 1) return null;
  const area = { x, y, w, h };
  if (scene.pixels !== masked) {
    masks.clear();
    masked = scene.pixels;
  }
  const key = `${item.style}|${item.value}|${x},${y},${w},${h}`;
  const cached = masks.get(item.id);
  if (cached?.key === key) return { canvas: cached.canvas, area };
  const canvas = new OffscreenCanvas(w, h);
  const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
  const s = scene.scale;
  const radius = (4 + 2 * item.value) * s;
  const margin = Math.ceil(radius * 3);
  if (item.style === "black") {
    ctx.fillStyle = "#000";
    ctx.fillRect(0, 0, w, h);
  } else if (item.style === "pixels") {
    ctx.putImageData(pixelate(scene.pixels, area, Math.max(3, Math.round((3 + 3 * item.value) * s)), 40, item.id), 0, 0);
  } else {
    // The blurs read beyond the area, so its edges blur like its middle.
    const wide = { x: x - margin, y: y - margin, w: w + 2 * margin, h: h + 2 * margin };
    let source: CanvasImageSource = scene.base;
    let [sx, sy] = [wide.x, wide.y];
    if (item.style === "safe") {
      // Scrambled blocks first: the blur then spreads noise, not the original pixels.
      const scrambled = new OffscreenCanvas(wide.w, wide.h);
      scrambled.getContext("2d")!.putImageData(pixelate(scene.pixels, wide, Math.max(2, Math.round((2 + item.value) * s)), 56, item.id), 0, 0);
      [source, sx, sy] = [scrambled, 0, 0];
    }
    ctx.filter = `blur(${radius}px)`;
    ctx.drawImage(source, sx, sy, wide.w, wide.h, -margin, -margin, wide.w, wide.h);
    ctx.filter = "none";
    // Fine noise over the blur: a blur alone could be undone.
    const data = ctx.getImageData(0, 0, w, h);
    const next = random(item.id ^ 0x5bd1e995);
    for (let i = 0, py = 0; py < h; py++) {
      for (let px = 0; px < w; px++, i += 4) {
        for (let ch = 0; ch < 3; ch++) data.data[i + ch] = clamp(data.data[i + ch] + Math.round((next() * 2 - 1) * 12), 0, 255);
        // Past the image's edge the blur reads transparency, which would let the original show through the mask.
        // The colours read back are those of the image's pixels alone; the image's own opacity is put back.
        data.data[i + 3] = scene.pixels.data[((y + py) * scene.pixels.width + x + px) * 4 + 3];
      }
    }
    ctx.putImageData(data, 0, 0);
  }
  masks.set(item.id, { key, canvas });
  return { canvas, area };
}

const corners = (corner: number, w: number, h: number, scale: number) => Math.min([0, 6 * scale, 16 * scale][corner] ?? 0, w / 2, h / 2);

/** An arrow: its shaft, curved by its bend, and a head (or two) along the curve's ends. */
function paintArrow(ctx: Context, item: Item, width: number, scale: number) {
  const c = control(item);
  const thin = item.style === "thin";
  const head = (tip: Point, from: Point) => {
    const length = Math.hypot(tip.x - from.x, tip.y - from.y) || 1;
    const [ux, uy] = [(tip.x - from.x) / length, (tip.y - from.y) / length];
    const size = Math.min(Math.hypot(item.x2 - item.x1, item.y2 - item.y1) / 2, thin ? width * 3 + 8 * scale : width * 3 + 6 * scale);
    const [bx, by, spread] = [tip.x - ux * size, tip.y - uy * size, size * 0.6];
    ctx.beginPath();
    ctx.moveTo(bx - uy * spread, by + ux * spread);
    ctx.lineTo(tip.x, tip.y);
    ctx.lineTo(bx + uy * spread, by - ux * spread);
    if (thin) return ctx.stroke();
    ctx.closePath();
    ctx.fill();
    ctx.lineWidth = Math.min(width, size / 4);
    ctx.stroke();
    ctx.lineWidth = width;
    return { x: bx + ux * width * 0.5, y: by + uy * width * 0.5 };
  };
  // The shaft stops under a filled head, so its round end does not show past the tip.
  const shorten = (tip: Point) => {
    if (thin) return tip;
    const length = Math.hypot(tip.x - c.x, tip.y - c.y) || 1;
    const back = Math.min(width * 1.5, length / 2);
    return { x: tip.x - ((tip.x - c.x) / length) * back, y: tip.y - ((tip.y - c.y) / length) * back };
  };
  const both = item.style === "double";
  const [start, end] = [both ? shorten({ x: item.x1, y: item.y1 }) : { x: item.x1, y: item.y1 }, shorten({ x: item.x2, y: item.y2 })];
  ctx.beginPath();
  ctx.moveTo(start.x, start.y);
  ctx.quadraticCurveTo(c.x, c.y, end.x, end.y);
  ctx.stroke();
  head({ x: item.x2, y: item.y2 }, c);
  if (both) head({ x: item.x1, y: item.y1 }, c);
}

/** How far a measure's ticks reach on each side of its line, in image pixels. */
const tickOf = (item: Item, scale: number) => 4 * scale + 1.5 * item.size * scale;

/** A measure's length in pixels of the image, as its label says it. */
export const measured = (item: Pick<Item, "x1" | "y1" | "x2" | "y2">) => Math.round(Math.hypot(item.x2 - item.x1, item.y2 - item.y1));

/** A measure's label: its text, its font and the pill it sits on, level, over the middle of the line. */
function measureLabel(item: Item, scale: number) {
  const text = `${measured(item)} px`;
  const size = (11 + item.size) * scale;
  const style = font(size);
  measurer.font = style;
  const [w, h] = [measurer.measureText(text).width + size, size * 1.6];
  const [x, y] = [(item.x1 + item.x2) / 2, (item.y1 + item.y2) / 2];
  return { text, style, box: { x: x - w / 2, y: y - h / 2, w, h } };
}

/** Dark letters on a light colour, white ones on a dark colour. */
const inkOn = (color: string) => {
  const hex = /^#([0-9a-f]{6})/i.exec(color)?.[1];
  if (!hex) return "#ffffff";
  const [r, g, b] = [0, 2, 4].map((at) => parseInt(hex.slice(at, at + 2), 16));
  return r * 0.299 + g * 0.587 + b * 0.114 > 160 ? "#161618" : "#ffffff";
};

/** A measure: its line, a tick across each end, and its length on a pill in the middle. */
function paintMeasure(ctx: Context, item: Item, width: number, scale: number) {
  const length = Math.hypot(item.x2 - item.x1, item.y2 - item.y1) || 1;
  const t = tickOf(item, scale);
  const [nx, ny] = [(-(item.y2 - item.y1) / length) * t, ((item.x2 - item.x1) / length) * t];
  ctx.lineCap = "butt";
  ctx.beginPath();
  ctx.moveTo(item.x1, item.y1);
  ctx.lineTo(item.x2, item.y2);
  for (const [x, y] of [[item.x1, item.y1], [item.x2, item.y2]]) {
    ctx.moveTo(x - nx, y - ny);
    ctx.lineTo(x + nx, y + ny);
  }
  ctx.lineWidth = width;
  ctx.stroke();
  const { text, style, box } = measureLabel(item, scale);
  ctx.beginPath();
  ctx.roundRect(box.x, box.y, box.w, box.h, box.h / 2);
  ctx.fill();
  ctx.font = style;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillStyle = inkOn(item.color);
  ctx.fillText(text, box.x + box.w / 2, box.y + box.h / 2 + scale * 0.5);
}

/** The pencil's strokes are smoothed (a preference); the highlighter's always are. */
let smoothPencil = true;
export const setSmoothPencil = (on: boolean) => void (smoothPencil = on);

/** A smooth line through freehand points: each point bends the line towards it; `straight` joins them as they are. */
function smooth(ctx: Context, points: Point[], straight = false) {
  ctx.beginPath();
  ctx.moveTo(points[0].x, points[0].y);
  if (straight) points.slice(1).forEach((point) => ctx.lineTo(point.x, point.y));
  else for (let i = 1; i < points.length - 1; i++) {
    const [p, q] = [points[i], points[i + 1]];
    ctx.quadraticCurveTo(p.x, p.y, (p.x + q.x) / 2, (p.y + q.y) / 2);
  }
  const last = points[points.length - 1];
  ctx.lineTo(last.x, last.y);
}

function paintText(ctx: Context, item: Item, scale: number, glyphs: boolean) {
  const { lines, widths, width, size, baseline, mono, family, pad, box } = textLayout(item, scale);
  let ink = item.color;
  if (item.kind === "bubble") {
    const tail = { x: item.tx, y: item.ty };
    const c = centre(box);
    const outside = tail.x < box.x || tail.x > box.x + box.w || tail.y < box.y || tail.y > box.y + box.h;
    const round = Math.min(corners(item.corner, box.w, box.h, scale) * 1.5, box.w / 2, box.h / 2);
    // The tail leaves the side that faces the point it aims at, level with that point as far as the straight part of
    // the side goes, else from its middle. Its base sits inside the body, past the outline, so the fill covers the join.
    const across = Math.abs(tail.x - c.x) / box.w > Math.abs(tail.y - c.y) / box.h;
    const [start, length] = across ? [box.y, box.h] : [box.x, box.w];
    const spread = Math.min(box.w, box.h) * 0.22;
    const end = Math.min(round + spread, length / 2);
    const along = clamp(across ? tail.y : tail.x, start + end, start + length - end);
    const inset = (item.value + 3) * scale;
    const base =
      across ? (tail.x > c.x ? box.x + box.w - inset : box.x + inset)
      : tail.y > c.y ? box.y + box.h - inset : box.y + inset;
    const [a, b] = across ? [{ x: base, y: along - spread }, { x: base, y: along + spread }] : [{ x: along - spread, y: base }, { x: along + spread, y: base }];
    // Body and tail each on their own: filled together, their overlap would cancel out.
    const shapes = (draw: () => void) => {
      ctx.beginPath();
      ctx.roundRect(box.x, box.y, box.w, box.h, round);
      draw();
      if (!outside) return;
      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(tail.x, tail.y);
      ctx.lineTo(b.x, b.y);
      ctx.closePath();
      draw();
    };
    // A stroke twice as wide, then the white fill over its inner half: body and tail share one outline.
    ctx.lineWidth = item.value * scale * 2;
    shapes(() => ctx.stroke());
    ctx.fillStyle = "#ffffff";
    shapes(() => ctx.fill());
    ink = "#161618";
  } else if (BOXES.includes(item.style)) {
    ctx.fillStyle = item.style === "fill" ? item.color : item.style === "monobox" ? "#ffffff" : "#ececf1";
    if (item.style === "monobox") {
      ctx.shadowColor = "rgba(0, 0, 0, .3)";
      ctx.shadowBlur = 4 * scale;
      ctx.shadowOffsetY = scale;
    }
    ctx.beginPath();
    ctx.roundRect(box.x, box.y, box.w, box.h, item.style === "pill" ? box.h / 2 : (item.style === "monobox" ? 3 : 5) * scale);
    ctx.fill();
    ctx.shadowColor = "transparent";
    if (item.style === "fill") ink = "#ffffff";
  }
  if (!glyphs) return;
  ctx.font = font(size, mono, item.bold, item.italic, family);
  ctx.textBaseline = "alphabetic";
  ctx.fillStyle = ink;
  const shift = { left: 0, center: 0.5, right: 1 }[item.align] ?? 0;
  const thick = Math.max(scale, size * 0.06);
  lines.forEach((line, index) => {
    const [x, y] = [box.x + pad.x + (width - widths[index]) * shift, box.y + pad.y + index * size * LINE + baseline];
    if (item.style === "outline") {
      ctx.lineWidth = size * 0.2;
      ctx.strokeStyle = "#ffffff";
      ctx.strokeText(line, x, y);
    }
    ctx.fillText(line, x, y);
    if (item.underline) ctx.fillRect(x, y + size * 0.1, widths[index], thick);
    if (item.strike) ctx.fillRect(x, y - size * 0.3 - thick / 2, widths[index], thick);
  });
}

/** A numbered disc in the current fill colour, ringed in white: a counter, or a note's number. */
function disc(ctx: Context, c: Point, r: number, label: string, scale: number) {
  ctx.beginPath();
  ctx.arc(c.x, c.y, r, 0, 2 * Math.PI);
  ctx.fill();
  ctx.lineWidth = 1.5 * scale;
  ctx.strokeStyle = "rgba(255, 255, 255, .9)";
  ctx.stroke();
  ctx.fillStyle = "#ffffff";
  ctx.font = font(2 * r * (label.length > 2 ? 0.38 : label.length > 1 ? 0.48 : 0.56));
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(label, c.x, c.y + 2 * r * 0.03);
}

/** Keep two shapes (e.g. wide and tall), most recently used first, within 64 MiB of RGBA. */
const SHADOW_SIDE = 4096;
const shadowLayers: OffscreenCanvasRenderingContext2D[] = [];

function shadowLayer(w: number, h: number) {
  const index = shadowLayers.findIndex(({ canvas }) => canvas.width >= w && canvas.height >= h);
  if (index >= 0) {
    if (index === 1) shadowLayers.reverse();
    const layer = shadowLayers[0];
    layer.setTransform(1, 0, 0, 1, 0, 0);
    layer.clearRect(0, 0, w, h);
    return layer;
  }
  // Leave room for the visible part to grow as an annotation moves back onto the image.
  const width = Math.ceil(w / 256) * 256;
  const height = Math.ceil(h / 256) * 256;
  if (width * height <= SHADOW_SIDE ** 2) {
    w = width;
    h = height;
  }
  const kept = shadowLayers[0]?.canvas;
  const keep = kept && kept.width * kept.height + w * h <= SHADOW_SIDE ** 2 ? 1 : 0;
  for (const layer of shadowLayers.splice(keep)) layer.canvas.width = 0;
  const layer = new OffscreenCanvas(w, h).getContext("2d")!;
  shadowLayers.unshift(layer);
  return layer;
}

/** Draws one annotation; `glyphs` false leaves out the letters of a text being typed. */
function paint(ctx: Context, item: Item, scene: Scene, glyphs: boolean, label = "") {
  if (!item.shadow || !shadowable(item)) return paintItem(ctx, item, scene, glyphs, label);
  // Drawn whole on a layer first, then laid down with the one shadow: an annotation of several passes (a callout,
  // an outlined text, an arrow's head over its shaft) casts a single shadow, not one per pass.
  const scale = scene.scale;
  const pad = (item.size + 16) * scale;
  const b = bounds(item, scale);
  // Only ink close enough to cast a shadow onto the image matters. Large images use overlapping
  // tiles: draw the blur from both sides of each seam, but composite each output pixel only once.
  // Bound the overlap even for a hand-written project with an extreme scale.
  const bleed = Math.min(256, Math.ceil(24 * scale));
  const left = Math.floor(b.x - pad);
  const top = Math.floor(b.y - pad);
  const right = left + Math.ceil(b.w + 2 * pad);
  const bottom = top + Math.ceil(b.h + 2 * pad);
  if (!(right > left && bottom > top)) return;
  const x0 = Math.max(0, left - bleed);
  const y0 = Math.max(0, top - bleed);
  const x1 = Math.min(scene.base.width, right + bleed);
  const y1 = Math.min(scene.base.height, bottom + bleed);
  if (x1 <= x0 || y1 <= y0) return;
  const tiled = (x1 - x0 + 2 * bleed) * (y1 - y0 + 2 * bleed) > SHADOW_SIDE ** 2;
  const step = tiled ? SHADOW_SIDE - 2 * bleed : Infinity;
  for (let row = y0; row < y1; row += step) {
    for (let col = x0; col < x1; col += step) {
      const x = Math.max(left, col - bleed);
      const y = Math.max(top, row - bleed);
      const w = Math.min(right, col + step + bleed, x1 + bleed) - x;
      const h = Math.min(bottom, row + step + bleed, y1 + bleed) - y;
      const layer = shadowLayer(w, h);
      layer.translate(-x, -y);
      paintItem(layer, item, scene, glyphs, label);
      ctx.save();
      if (tiled) {
        ctx.beginPath();
        ctx.rect(col, row, step, step);
        ctx.clip();
      }
      ctx.shadowColor = "rgba(0, 0, 0, .35)";
      ctx.shadowBlur = 8 * scale;
      ctx.shadowOffsetY = 3 * scale;
      ctx.drawImage(layer.canvas, 0, 0, w, h, x, y, w, h);
      ctx.restore();
    }
  }
}

function paintItem(ctx: Context, item: Item, scene: Scene, glyphs: boolean, label: string) {
  const scale = scene.scale;
  const box = frame(item, scale);
  ctx.save();
  if (item.rot) {
    const c = centre(box);
    ctx.translate(c.x, c.y);
    ctx.rotate(item.rot);
    ctx.translate(-c.x, -c.y);
  }
  ctx.fillStyle = ctx.strokeStyle = item.color;
  ctx.lineCap = ctx.lineJoin = "round";
  const width = item.size * scale;
  ctx.lineWidth = width;
  switch (item.kind) {
    case "rect":
    case "rectf":
      ctx.beginPath();
      ctx.roundRect(box.x, box.y, box.w, box.h, corners(item.corner, box.w, box.h, scale));
      if (item.kind === "rect") ctx.stroke();
      else ctx.fill();
      break;
    case "ell":
    case "ellf":
      ctx.beginPath();
      ctx.ellipse(box.x + box.w / 2, box.y + box.h / 2, box.w / 2, box.h / 2, 0, 0, 2 * Math.PI);
      if (item.kind === "ell") ctx.stroke();
      else ctx.fill();
      break;
    case "line":
      ctx.beginPath();
      ctx.moveTo(item.x1, item.y1);
      ctx.lineTo(item.x2, item.y2);
      ctx.stroke();
      break;
    case "arrow":
      paintArrow(ctx, item, width, scale);
      break;
    case "measure":
      paintMeasure(ctx, item, width, scale);
      break;
    case "path":
      if (item.points.length < 2) break;
      ctx.beginPath();
      item.points.forEach((p, i) => (i ? ctx.lineTo(p.x, p.y) : ctx.moveTo(p.x, p.y)));
      if (item.closed) ctx.closePath();
      if (item.fill && item.closed) {
        ctx.globalAlpha = 0.25;
        ctx.fill();
        ctx.globalAlpha = 1;
      }
      ctx.stroke();
      break;
    case "pencil":
    case "hl":
      if (!item.points.length) break;
      if (item.kind === "hl") {
        ctx.globalAlpha = 0.42;
        ctx.lineCap = "butt";
      }
      smooth(ctx, item.points.length === 1 ? [item.points[0], item.points[0]] : item.points, item.kind === "pencil" && !smoothPencil);
      ctx.stroke();
      break;
    case "text":
    case "bubble":
      paintText(ctx, item, scale, glyphs);
      break;
    case "count":
      disc(ctx, centre(box), box.w / 2, label, scale);
      break;
    case "note": {
      // The note's text is not drawn: it goes to the agent beside the image.
      if (!isPoint(item)) {
        ctx.lineWidth = 2 * scale;
        ctx.beginPath();
        ctx.roundRect(box.x, box.y, box.w, box.h, 3 * scale);
        ctx.stroke();
      }
      const b = badge(item, scale);
      disc(ctx, b, b.r, label, scale);
      break;
    }
    case "emoji":
      ctx.font = `${box.h * 0.82}px ${EMOJI}`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(item.text, box.x + box.w / 2, box.y + box.h * 0.54);
      break;
    case "image": {
      const picture = scene.pictures.get(item.src);
      if (picture) ctx.drawImage(picture, box.x, box.y, box.w, box.h);
      break;
    }
    case "zoom": {
      // The loupe shows the image and its pictures as they are, whatever mask lies under it, unless sealed (`render`).
      const c = centre(box);
      const r = box.w / 2;
      const seen = r / item.value;
      ctx.save();
      ctx.beginPath();
      ctx.arc(c.x, c.y, r, 0, 2 * Math.PI);
      ctx.clip();
      ctx.drawImage(scene.base, c.x - seen, c.y - seen, 2 * seen, 2 * seen, c.x - r, c.y - r, 2 * r, 2 * r);
      ctx.restore();
      ctx.shadowColor = "rgba(0, 0, 0, .35)";
      ctx.shadowBlur = 10 * scale;
      ctx.shadowOffsetY = 2 * scale;
      ctx.lineWidth = 3 * scale;
      ctx.beginPath();
      ctx.arc(c.x, c.y, r, 0, 2 * Math.PI);
      ctx.stroke();
      break;
    }
    case "mask": {
      const out = maskImage(item, scene);
      if (out) ctx.drawImage(out.canvas, out.area.x, out.area.y);
      break;
    }
  }
  ctx.restore();
}

/** The last image drawn with its added pictures, what it was drawn from, and whether its pixels were read. */
let composed: { key: string; from: Scene["base"]; pictures: Scene["pictures"]; ctx: OffscreenCanvasRenderingContext2D; read: boolean; scene: Scene } | undefined;

/** The scene masks and loupes read: the image with its added pictures, so a mask hides a picture it covers. Its pixels
 * are read only when `read` (a mask needs them; a loupe reads the canvas): otherwise they are the image's. */
function withPictures(scene: Scene, images: Item[], read: boolean): Scene {
  const key = JSON.stringify(images.map(({ id, x1, y1, x2, y2, rot, src, shadow }) => [id, x1, y1, x2, y2, rot, src, shadow, scene.pictures.has(src)]));
  if (!composed || composed.key !== key || composed.from !== scene.base || composed.pictures !== scene.pictures) {
    const base = new OffscreenCanvas(scene.base.width, scene.base.height);
    const ctx = base.getContext("2d", { willReadFrequently: true })!;
    ctx.drawImage(scene.base, 0, 0);
    for (const item of images) paint(ctx, item, scene, true);
    composed = { key, from: scene.base, pictures: scene.pictures, ctx, read: false, scene: { ...scene, base } };
  }
  if (read && !composed.read) {
    const { width, height } = composed.ctx.canvas;
    composed.scene = { ...composed.scene, pixels: composed.ctx.getImageData(0, 0, width, height) };
    composed.read = true;
  }
  return composed.scene;
}

/**
 * The image and its annotations, from the back: the image, the added pictures, the masks (which hide both), the
 * loupes (which show both as they are, unmasked, unless `sealed`: then they show the masked image, so nothing
 * masked leaves for an agent), the spotlight's veil, the other annotations in the order drawn, then the counters
 * and the notes, always on top.
 */
export function render(ctx: Context, scene: Scene, items: Item[], typing?: number, sealed = false) {
  const { base } = scene;
  ctx.clearRect(0, 0, base.width, base.height);
  ctx.drawImage(base, 0, 0);
  const images = items.filter((item) => item.kind === "image");
  for (const item of images) paint(ctx, item, scene, true);
  // ponytail: every picture redraws the masks' source when one moves; only the pictures under a mask if dragging lags.
  const reads = images.length && items.some((item) => item.kind === "mask" || item.kind === "zoom");
  const under = reads ? withPictures(scene, images, items.some((item) => item.kind === "mask")) : scene;
  for (const item of items) if (item.kind === "mask") paint(ctx, item, under, true);
  // A mask gone (deleted, or a copy dragged off with an id of its own) leaves the cache with it.
  for (const id of masks.keys()) if (!items.some((item) => item.id === id && item.kind === "mask")) masks.delete(id);
  const loupes = items.filter((item) => item.kind === "zoom");
  // Sealed, a loupe reads what is drawn so far: the image, its pictures and its masks.
  const lens = sealed && loupes.length ? { ...scene, base: copyOf(ctx.canvas) } : under;
  for (const item of loupes) paint(ctx, item, lens, true);
  const spots = items.filter((item) => item.kind === "spot");
  if (spots.length) {
    // One veil for every spotlight: its areas stay clear, the rest darkens once.
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 0, base.width, base.height);
    for (const spot of spots) {
      const box = frame(spot, scene.scale);
      if (spot.style === "ellipse") {
        // A subpath of its own, so no line joins it to the one before.
        ctx.moveTo(box.x + box.w, box.y + box.h / 2);
        ctx.ellipse(box.x + box.w / 2, box.y + box.h / 2, box.w / 2, box.h / 2, 0, 0, 2 * Math.PI);
      } else ctx.roundRect(box.x, box.y, box.w, box.h, 4 * scene.scale);
    }
    ctx.fillStyle = `rgba(0, 0, 0, ${spots[spots.length - 1].value / 100})`;
    ctx.fill("evenodd");
    ctx.restore();
  }
  const counters = items.filter((item) => item.kind === "count");
  for (const item of items) {
    if (layerOf(item) === "ink") paint(ctx, item, scene, item.id !== typing);
  }
  counters.forEach((item, index) => paint(ctx, item, scene, true, counterLabel(counters[0], index)));
  notesOf(items).forEach((item, index) => paint(ctx, item, scene, true, String(index + 1)));
}

/** The layer `render` draws an annotation in; the others stay where `render` puts them, whatever their order. */
const layerOf = (item: Item) => (["image", "mask", "zoom", "spot", "count", "note"].includes(item.kind) ? item.kind : "ink");

export type Stack = "forward" | "backward" | "front" | "back";

/**
 * The items with the annotations of `ids` one step up or down, or to the top or the bottom, of their own layer:
 * a counter stays above an arrow, a mask below it. Each layer keeps the places it had in `items`. A counter's or a
 * note's number is its rank in its layer, so moving one renumbers it.
 */
export function restacked(items: Item[], ids: number[], how: Stack): Item[] {
  const out = [...items];
  const picked = (item: Item) => ids.includes(item.id);
  for (const layer of new Set(items.map(layerOf))) {
    const places = items.flatMap((item, i) => (layerOf(item) === layer ? [i] : []));
    let row = places.map((i) => items[i]);
    if (how === "front" || how === "back") {
      const rest = row.filter((item) => !picked(item));
      const chosen = row.filter(picked);
      row = how === "front" ? [...rest, ...chosen] : [...chosen, ...rest];
    } else {
      // From the end it moves towards, each picked item swaps with an unpicked neighbour: a group moves as one.
      if (how === "forward") row.reverse();
      for (let i = 1; i < row.length; i++) if (picked(row[i]) && !picked(row[i - 1])) [row[i - 1], row[i]] = [row[i], row[i - 1]];
      if (how === "forward") row.reverse();
    }
    places.forEach((place, i) => (out[place] = row[i]));
  }
  return out;
}

/** The notes in their order: a note's number is its rank here, so deleting one keeps the numbering continuous. */
export const notesOf = (items: Item[]) => items.filter((item) => item.kind === "note");

const copyOf = (canvas: HTMLCanvasElement | OffscreenCanvas) => {
  const copy = new OffscreenCanvas(canvas.width, canvas.height);
  copy.getContext("2d")!.drawImage(canvas, 0, 0);
  return copy;
};

/** The image and its annotations on a canvas of the image's size, without the look; `sealed` as `render` says. */
export function flatten(scene: Scene, items: Item[], sealed = false) {
  const ctx = new OffscreenCanvas(scene.base.width, scene.base.height).getContext("2d")!;
  render(ctx, scene, items, undefined, sealed);
  return ctx;
}
