// The look around a capture: a background, a margin, an inset band, corners, a shadow, a position and a
// format. The editor's canvas and the captures a preset dresses are drawn by this same code.
// The capture's own pixels are never changed: they are drawn as they are, inside the look.

import { type StyleJob, call, styleResult } from "../commands";
import { rawBitmap, rawPixels } from "../files";
import { type Box, clamp, random } from "./annotations";
import { DEVICES, DEVICE_THEMES, type Device, type DeviceTheme, type Framed, chromeOf, paintDevice, traceDevice } from "./devices";
import { borderColor, cssColor, words } from "./transform";

export type Fill =
  | { kind: "gradient"; index: number }
  | { kind: "color"; color: string }
  | { kind: "transparent" }
  | { kind: "wallpaper" }
  | { kind: "picture"; id: string }
  /** A gradient the user composed: a shape and 2 to 5 colours; the shape places them. */
  | { kind: "custom"; shape: Shape; stops: string[] };

export const SHAPES = ["vertical", "diagonal", "radial", "corner", "conic", "mesh"] as const;
export type Shape = (typeof SHAPES)[number];
/** A gradient of the user's own has 2 to 5 colours. */
export const MIN_STOPS = 2;
export const MAX_STOPS = 5;

/** Lengths are logical pixels, multiplied by the scale of the capture's screen. */
export type Style = {
  fill: Fill;
  /** Room between the edge of the image and the capture, 0 to 200. */
  padding: number;
  /** A plain band around the capture, 0 to 200, of the colour found on the capture's edges or of `insetColor`. */
  inset: number;
  insetColor: string | null;
  /** Radius of the outer corners, 0 to 50; the capture keeps square corners inside an inset. */
  radius: number;
  shadow: "none" | "spread" | "hug";
  /** 20 to 100. */
  opacity: number;
  /** What happens to the background, and how much, 1 to 10. */
  effect: "none" | "blur" | "grain";
  strength: number;
  /** Where the capture sits when the format leaves room: 0 to 8, row by row, 4 in the middle. */
  align: number;
  /** Trims the capture's own plain border to the same width on every side. */
  balance: boolean;
  /** Width to height of the image, reached by adding background, never by cropping. */
  format: Format;
  /** A frame around the capture: a window, a computer or a mobile; with one, `inset`, `radius` and `balance` are ignored. */
  device: Device;
  deviceTheme: DeviceTheme;
  /** The frame and the capture turned in 3D: a side going away, the top going back, or laid flat seen from above. */
  tilt: Tilt;
};

export const TILTS = ["none", "left", "right", "back", "iso"] as const;
export type Tilt = (typeof TILTS)[number];

export const FORMATS = ["auto", "16:9", "4:3", "1:1", "4:5", "9:16", "1.91:1"] as const;
export type Format = (typeof FORMATS)[number];
/** The corner buttons and the radius each one sets. */
export const CORNERS = [0, 16, 40];

type Gradient =
  | { type: "linear"; angle: number; stops: string[] }
  | { type: "radial"; at: [number, number]; stops: string[] }
  | { type: "conic"; from: number; at: [number, number]; stops: string[] };
/** How a gradient is drawn: one gradient, or a mesh, a base colour under soft spots that fade out. */
export type Geometry = Gradient | { type: "mesh"; base: string; spots: { at: [number, number]; color: string }[] };

export const GRADIENTS: Gradient[] = [
  { type: "linear", angle: 135, stops: ["#8b5cf6", "#ff4f8b"] },
  { type: "linear", angle: 135, stops: ["#0d44e8", "#42aef7"] },
  { type: "linear", angle: 135, stops: ["#ff7a7a", "#ffe14d"] },
  { type: "linear", angle: 135, stops: ["#30d158", "#42aef7"] },
  { type: "linear", angle: 135, stops: ["#16161d", "#8b5cf6"] },
  { type: "linear", angle: 135, stops: ["#f6d5c5", "#c9d8ff"] },
  { type: "linear", angle: 160, stops: ["#1d2434", "#46618a"] },
  { type: "linear", angle: 180, stops: ["#ffe9f1", "#ffffff"] },
  { type: "linear", angle: 90, stops: ["#ff9500", "#ff3b6b", "#8b5cf6"] },
  { type: "linear", angle: 45, stops: ["#e0e3ea", "#f7f8fa"] },
  { type: "radial", at: [0.2, 0.15], stops: ["#42aef7", "#0d44e8", "#0a1a4d"] },
  { type: "radial", at: [0.8, 0.9], stops: ["#ffe14d", "#ff7a7a", "#5b2a86"] },
  { type: "conic", from: 200, at: [0.5, 0.5], stops: ["#0d44e8", "#d63bd6", "#ff7a7a", "#0d44e8"] },
  { type: "conic", from: 30, at: [0.3, 0.7], stops: ["#30d158", "#42aef7", "#8b5cf6", "#30d158"] },
];
export const COLORS = [
  "#ffffff", "#f4f6fb", "#e0e3ea", "#9aa0ad", "#4a4f5c", "#16161d", "#000000", "#f6d5c5",
  "#ff3b30", "#ff9500", "#ffe14d", "#30d158", "#42aef7", "#0d44e8", "#8b5cf6", "#ff4f8b",
];

export const DEFAULT_STYLE: Style = {
  fill: { kind: "gradient", index: 0 },
  padding: 64,
  inset: 0,
  insetColor: null,
  radius: 16,
  shadow: "spread",
  opacity: 25,
  effect: "none",
  strength: 5,
  align: 4,
  balance: false,
  format: "auto",
  device: "none",
  deviceTheme: "light",
  tilt: "none",
};

/** Where the mesh's spots sit, in order: the second colour first. */
const SPOTS: [number, number][] = [[0.15, 0.2], [0.85, 0.25], [0.7, 0.9], [0.2, 0.85]];
/** A mesh spot fades out over this share of the farthest-corner radius, in percent. */
const SPREAD = 55;

/** How a built-in or a custom gradient is drawn. The shape of a custom one fixes where its colours go. */
export function geometryOf(fill: Extract<Fill, { kind: "gradient" | "custom" }>): Geometry {
  if (fill.kind === "gradient") return GRADIENTS[fill.index] ?? GRADIENTS[0];
  const { stops } = fill;
  switch (fill.shape) {
    case "vertical":
      return { type: "linear", angle: 180, stops };
    case "diagonal":
      return { type: "linear", angle: 135, stops };
    case "radial":
      return { type: "radial", at: [0.5, 0.5], stops };
    case "corner":
      return { type: "radial", at: [0.2, 0.15], stops };
    case "conic":
      return { type: "conic", from: 200, at: [0.5, 0.5], stops: [...stops, stops[0]] };
    case "mesh":
      return { type: "mesh", base: stops[0], spots: stops.slice(1).map((color, i) => ({ at: SPOTS[i], color })) };
  }
}

/** The colour at alpha 0, so a spot fades in its own hue: the canvas and CSS then blend it alike. */
const clear = (color: string) => `${color.slice(0, 7)}00`;
const pct = (at: [number, number]) => `${at[0] * 100}% ${at[1] * 100}%`;

/** The gradient as CSS, for its swatch: the same drawing as the canvas, at any size. */
export function gradientCss(geometry: Geometry) {
  if (geometry.type === "mesh") {
    const spots = geometry.spots.map(({ at, color }) => `radial-gradient(circle farthest-corner at ${pct(at)}, ${color} 0%, ${clear(color)} ${SPREAD}%)`);
    return [...spots.reverse(), geometry.base].join(", ");
  }
  const stops = geometry.stops.join(", ");
  if (geometry.type === "linear") return `linear-gradient(${geometry.angle}deg, ${stops})`;
  return geometry.type === "radial"
    ? `radial-gradient(circle farthest-corner at ${pct(geometry.at)}, ${stops})`
    : `conic-gradient(from ${geometry.from}deg at ${pct(geometry.at)}, ${stops})`;
}

/** A circle centred at `at` that reaches the farthest corner of a `w` by `h` image, as CSS sizes it. */
function farthest(ctx: Context, at: [number, number], w: number, h: number) {
  const [x, y] = [at[0] * w, at[1] * h];
  return ctx.createRadialGradient(x, y, 0, x, y, Math.hypot(Math.max(x, w - x), Math.max(y, h - y)));
}

/** Paints the gradient over a `w` by `h` image from the origin, as CSS draws it. */
export function paintGradient(ctx: Context, geometry: Geometry, w: number, h: number) {
  if (geometry.type === "mesh") {
    ctx.fillStyle = geometry.base;
    ctx.fillRect(0, 0, w, h);
    for (const { at, color } of geometry.spots) {
      const g = farthest(ctx, at, w, h);
      g.addColorStop(0, color);
      g.addColorStop(SPREAD / 100, clear(color));
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
    }
    return;
  }
  let g: CanvasGradient;
  if (geometry.type === "linear") {
    const angle = (geometry.angle * Math.PI) / 180;
    const [dx, dy] = [Math.sin(angle), -Math.cos(angle)];
    const half = (Math.abs(w * dx) + Math.abs(h * dy)) / 2;
    g = ctx.createLinearGradient(w / 2 - dx * half, h / 2 - dy * half, w / 2 + dx * half, h / 2 + dy * half);
  } else if (geometry.type === "radial") g = farthest(ctx, geometry.at, w, h);
  else g = ctx.createConicGradient(((geometry.from - 90) * Math.PI) / 180, geometry.at[0] * w, geometry.at[1] * h);
  geometry.stops.forEach((color, i) => g.addColorStop(i / (geometry.stops.length - 1), color));
  ctx.fillStyle = g;
  ctx.fillRect(0, 0, w, h);
}

type Context = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

/**
 * Where everything goes: the image (`w` by `h`), the band or the device around the capture (`frame`), the capture
 * (`content`), the part of the capture shown (`trim`), and the device frame, `null` for none.
 */
export type Layout = { w: number; h: number; frame: Box; content: Box; trim: Box; radius: number; device: Framed | null };

/** The capture of `width` by `height` pixels, of which `trim` shows, laid out by `style` on a screen of `scale`. */
export function layout(width: number, height: number, style: Style, scale: number, trim: Box = { x: 0, y: 0, w: width, h: height }): Layout | null {
  // A device shows the whole capture, centred in its screen, and has its own corners.
  const chrome = chromeOf(style.device, { w: width, h: height }, scale);
  if (chrome) trim = { x: 0, y: 0, w: width, h: height };
  const [pad, inset] = [Math.round(style.padding * scale), chrome ? 0 : Math.round(style.inset * scale)];
  const frame = chrome ? { w: chrome.w, h: chrome.h } : { w: trim.w + 2 * inset, h: trim.h + 2 * inset };
  let [w, h] = [frame.w + 2 * pad, frame.h + 2 * pad];
  if (style.format !== "auto") {
    const [a, b] = style.format.split(":").map(Number);
    if (w / h < a / b) w = Math.round(h * (a / b));
    else h = Math.round(w / (a / b));
  }
  // Budget 512 MiB for the annotation layer, backdrop, canvas, separate export and readback.
  // A tilted export also needs its own backdrop and three layers. A blurred mesh needs an enlarged layer.
  const surfaces = style.tilt === "none" ? 4 : 8;
  const mesh = style.effect === "blur" && (style.fill.kind === "custom" || style.fill.kind === "gradient") && geometryOf(style.fill).type === "mesh";
  const margin = mesh ? Math.ceil(12 * style.strength * scale) : 0;
  const pixels = width * height + w * h * surfaces + (margin ? (w + 2 * margin) * (h + 2 * margin) : 0);
  if (!(w > 0 && h > 0 && pixels * 4 <= 512 * 1024 * 1024)) return null;
  const [col, row] = [style.align % 3, Math.floor(style.align / 3)];
  const x = Math.round(pad + ((w - frame.w - 2 * pad) * col) / 2);
  const y = Math.round(pad + ((h - frame.h - 2 * pad) * row) / 2);
  const screen = chrome?.screen ?? { x: inset, y: inset, w: trim.w, h: trim.h };
  return {
    w,
    h,
    frame: { x, y, ...frame },
    content: { x: x + screen.x + Math.round((screen.w - trim.w) / 2), y: y + screen.y + Math.round((screen.h - trim.h) / 2), w: trim.w, h: trim.h },
    trim,
    radius: chrome ? 0 : Math.min(style.radius * scale, frame.w / 2, frame.h / 2),
    device: chrome && { ...chrome, theme: style.deviceTheme, x, y },
  };
}

/** How far a pixel may differ from the border colour, per channel, and still be border. */
const NEAR = 8;
// Image edits replace the pixels. Validation, preview and undo can share a scan without retaining the image.
const trims = new WeakMap<ImageData, Box>();

/**
 * Balance: the capture's plain border, the colour most found on its edges, trimmed to the narrowest of its
 * four sides, so the content has the same room all around. A capture without a plain border stays whole.
 */
export function balanced(pixels: ImageData): Box {
  const cached = trims.get(pixels);
  if (cached) return cached;
  const { width: w, height: h } = pixels;
  const all = words(pixels);
  const bg = borderColor(pixels);
  const near = (word: number) =>
    Math.abs((word & 255) - (bg & 255)) <= NEAR &&
    Math.abs(((word >>> 8) & 255) - ((bg >>> 8) & 255)) <= NEAR &&
    Math.abs(((word >>> 16) & 255) - ((bg >>> 16) & 255)) <= NEAR &&
    Math.abs((word >>> 24) - (bg >>> 24)) <= NEAR;
  let [left, top, right, bottom] = [w, h, -1, -1];
  for (let y = 0; y < h; y++) {
    const row = y * w;
    for (let x = 0; x < w; x++) {
      if (all[row + x] === bg || near(all[row + x])) continue;
      if (x < left) left = x;
      if (x > right) right = x;
      if (y < top) top = y;
      if (y > bottom) bottom = y;
    }
  }
  const gap = Math.min(left, top, w - 1 - right, h - 1 - bottom);
  const trim = right < 0 ? { x: 0, y: 0, w, h } : { x: left - gap, y: top - gap, w: right - left + 1 + 2 * gap, h: bottom - top + 1 + 2 * gap };
  trims.set(pixels, trim);
  return trim;
}

/** The colour of the inset band: the one chosen, or the one found on the capture's edges. */
export const insetColorOf = (style: Style, pixels: ImageData) => style.insetColor ?? cssColor(borderColor(pixels));

const grains = new Map<number, OffscreenCanvas>();
/** A tile of grey noise, the same at each draw so the canvas and the image sent out agree. */
function grain(strength: number) {
  let tile = grains.get(strength);
  if (!tile) {
    tile = new OffscreenCanvas(128, 128);
    const pixels = new ImageData(128, 128);
    const next = random(7);
    for (let i = 0; i < pixels.data.length; i += 4) {
      const v = Math.round(next() * 255);
      pixels.data.set([v, v, v, Math.round(strength * 7)], i);
    }
    tile.getContext("2d")!.putImageData(pixels, 0, 0);
    grains.set(strength, tile);
  }
  return tile;
}

/**
 * The background, the shadow and the inset band or the device, everything under the capture. `picture` is the
 * image of a wallpaper or picture fill. The shadow follows the device's outline when there is one; otherwise
 * `shape`, when given, casts it by its own outline (a window and its corners). A tilted look gets the background
 * alone: its shadow and its frame are drawn with the capture, by `paintFront`.
 */
export function paintUnder(ctx: Context, at: Layout, style: Style, scale: number, insetColor: string, picture: ImageBitmap | null, shape?: CanvasImageSource) {
  const { w, h } = at;
  ctx.clearRect(0, 0, w, h);
  const fill = style.fill.kind === "wallpaper" || style.fill.kind === "picture" ? (picture ? style.fill : DEFAULT_STYLE.fill) : style.fill;
  if (fill.kind !== "transparent") {
    ctx.save();
    // Blurred, the background is drawn four blur radii past the edges, so they stay as solid as the middle.
    const blur = style.effect === "blur" ? style.strength * 3 * scale : 0;
    const m = Math.ceil(4 * blur);
    if (blur) ctx.filter = `blur(${blur}px)`;
    if (fill.kind === "color") {
      ctx.fillStyle = fill.color;
      ctx.fillRect(-m, -m, w + 2 * m, h + 2 * m);
    } else if (fill.kind === "gradient" || fill.kind === "custom") {
      const geometry = geometryOf(fill);
      // A mesh is several fills: blurred, it is painted on a layer first, so the blur runs once, not once per fill.
      if (blur && geometry.type === "mesh") {
        const flat = new OffscreenCanvas(w + 2 * m, h + 2 * m).getContext("2d")!;
        paintGradient(flat, geometry, w + 2 * m, h + 2 * m);
        ctx.drawImage(flat.canvas, -m, -m);
      } else {
        ctx.translate(-m, -m);
        paintGradient(ctx, geometry, w + 2 * m, h + 2 * m);
      }
    } else if (picture) {
      // Covers the whole image, centred, its edges cut if needed.
      const cover = Math.max((w + 2 * m) / picture.width, (h + 2 * m) / picture.height);
      const [pw, ph] = [picture.width * cover, picture.height * cover];
      ctx.imageSmoothingQuality = "high";
      ctx.drawImage(picture, (w - pw) / 2, (h - ph) / 2, pw, ph);
    }
    ctx.restore();
    if (style.effect === "grain") {
      ctx.save();
      ctx.fillStyle = ctx.createPattern(grain(style.strength), "repeat")!;
      ctx.fillRect(0, 0, w, h);
      ctx.restore();
    }
  }
  if (style.tilt !== "none") return;
  paintShadow(ctx, at, style, scale, shape);
  paintFrame(ctx, at, insetColor);
}

/** The shadow of the frame; `front`, an image as large as the whole, casts it by its own outline (a tilted front). */
function paintShadow(ctx: Context, at: Layout, style: Style, scale: number, shape?: CanvasImageSource, front?: CanvasImageSource) {
  if (style.shadow === "none") return;
  const { w, h, frame } = at;
  // Only the shadow lands on the image: the shape that casts it is drawn far outside.
  const away = 2 * (w + h);
  const spread = style.shadow === "spread";
  ctx.save();
  ctx.shadowColor = `rgba(0, 0, 0, ${Math.min(1, (style.opacity / 100) * (spread ? 1 : 1.5))})`;
  ctx.shadowBlur = (spread ? 56 : 14) * scale;
  ctx.shadowOffsetX = away;
  ctx.shadowOffsetY = (spread ? 0 : 5) * scale;
  if (front) ctx.drawImage(front, -away, 0);
  else if (at.device) {
    ctx.translate(-away, 0);
    ctx.beginPath();
    traceDevice(ctx, at.device);
    ctx.translate(away, 0);
    ctx.fill();
  } else if (shape) ctx.drawImage(shape, at.trim.x, at.trim.y, at.trim.w, at.trim.h, at.content.x - away, at.content.y, at.content.w, at.content.h);
  else {
    ctx.fillStyle = "#000";
    ctx.beginPath();
    ctx.roundRect(frame.x - away, frame.y, frame.w, frame.h, at.radius);
    ctx.fill();
  }
  ctx.restore();
}

/** The inset band or the device, under the capture. */
function paintFrame(ctx: Context, at: Layout, insetColor: string) {
  const { frame } = at;
  if (at.device) paintDevice(ctx, at.device, "under", insetColor);
  else if (frame.w > at.content.w) {
    ctx.fillStyle = insetColor;
    ctx.beginPath();
    ctx.roundRect(frame.x, frame.y, frame.w, frame.h, at.radius);
    ctx.fill();
  }
}

type Layer = OffscreenCanvasRenderingContext2D;
/**
 * A tilted front, kept from one draw to the next: `flat` (the frame and the capture), `front` (tilted) and `out` (with
 * its shadow), with what they were painted from. `version` names the source's content, given by the caller.
 */
// ponytail: three canvases as large as the look stay in memory while the page lives; drop them if memory matters.
const tilted: { version?: object; frontKey: string; outKey: string; flat?: Layer; front?: Layer; out?: Layer } = { frontKey: "", outKey: "" };

/** `kept`, cleared, when it is `w` by `h`; a new layer otherwise. */
function reused(kept: Layer | undefined, w: number, h: number): Layer {
  if (kept?.canvas.width !== w || kept.canvas.height !== h) return new OffscreenCanvas(w, h).getContext("2d")!;
  kept.clearRect(0, 0, w, h);
  return kept;
}

/**
 * What lies over `paintUnder`'s background: the capture, and when the look is tilted, the frame and the shadow too.
 * Tilted, the frame and the capture are painted flat on a transparent layer, laid tilted, and the shadow is cast by
 * the tilted layer's outline. `version`, an object that stays the same while `source` shows the same pixels, lets a
 * redraw reuse the tilted front, and its shadow, as long as neither changed: a tilt is slow on a large image.
 */
export function paintFront(ctx: Context, at: Layout, style: Style, scale: number, insetColor: string, source: CanvasImageSource, version?: object) {
  if (style.tilt === "none") return paintCapture(ctx, at, source);
  const frontKey = JSON.stringify([at, style.tilt, insetColor]);
  const outKey = JSON.stringify([frontKey, style.shadow, style.opacity, scale]);
  const same = !!version && version === tilted.version;
  if (!same || tilted.frontKey !== frontKey) {
    const flat = (tilted.flat = reused(tilted.flat, at.w, at.h));
    paintFrame(flat, at, insetColor);
    paintCapture(flat, at, source);
    tilted.front = reused(tilted.front, at.w, at.h);
    paintTilt(tilted.front, flat.canvas, at.frame, style.tilt);
    tilted.outKey = "";
  }
  if (tilted.outKey !== outKey) {
    const out = (tilted.out = reused(tilted.out, at.w, at.h));
    paintShadow(out, at, style, scale, undefined, tilted.front!.canvas);
    out.drawImage(tilted.front!.canvas, 0, 0);
  }
  Object.assign(tilted, { version, frontKey, outKey });
  ctx.drawImage(tilted.out!.canvas, 0, 0);
}

/** How far each tilt turns, in degrees. */
const TURNS = { left: 18, right: 18, back: 20 };
/** How far the eye is from the middle of what turns, in lengths of its longer side. */
const EYE = 1.6;

/**
 * Lays the `box` of `source` tilted into the same box of `ctx`, as large as it fits whole, centred. `left`, `right`
 * and `back` turn it about its middle, that side going away from the eye, and are drawn in perspective one pixel strip
 * at a time: each column (or row, for `back`) of the box goes to its projected place at its projected height, exact
 * for a turn about one axis. `iso` lays it flat, seen from above at the isometric angles: one affine transform.
 */
export function paintTilt(ctx: Context, source: CanvasImageSource, box: Box, tilt: Exclude<Tilt, "none">) {
  const { x, y, w, h } = box;
  ctx.save();
  ctx.imageSmoothingQuality = "high";
  if (tilt === "iso") {
    // x' = (u + v)·cos 30°, y' = (v - u)·sin 30°, about the middle of the box: the top edge rises to the right.
    const [cos, sin] = [Math.cos(Math.PI / 6), Math.sin(Math.PI / 6)];
    const fit = Math.min(w / ((w + h) * cos), h / ((w + h) * sin));
    ctx.translate(x + w / 2, y + h / 2);
    ctx.scale(fit, fit);
    ctx.transform(cos, -sin, cos, sin, 0, 0);
    ctx.drawImage(source, x, y, w, h, -w / 2, -h / 2, w, h);
    ctx.restore();
    return;
  }
  const rows = tilt === "back";
  // `along`: the length the strips follow one another on; `across`: each strip's length.
  const [along, across, start] = rows ? [h, w, y] : [w, h, x];
  const angle = (TURNS[tilt] * Math.PI) / 180;
  const [cos, sin] = [Math.cos(angle), Math.sin(angle)];
  // The left or the top side goes away for `left` and `back`, the right side for `right`.
  const side = tilt === "right" ? 1 : -1;
  const eye = EYE * Math.max(w, h);
  // A point `c` from the middle lands at `project(c)`, its strip scaled by `eye / depth(c)`; `unproject` undoes it.
  const depth = (c: number) => eye + side * c * sin;
  const project = (c: number) => (eye * c * cos) / depth(c);
  const unproject = (p: number) => (p * eye) / (eye * cos - side * p * sin);
  const [first, last] = [project(-along / 2), project(along / 2)];
  // The near edge is the tallest strip: the whole is scaled so that edge keeps the box's size, or less if it is too long.
  const fit = Math.min(along / (last - first), (eye - (along / 2) * sin) / eye);
  const middle = start + along / 2 - (fit * (first + last)) / 2;
  const [lo, hi] = [middle + fit * first, middle + fit * last];
  for (let t = Math.floor(lo); t < hi; t++) {
    const [d0, d1] = [Math.max(t, lo), Math.min(t + 1, hi)];
    const [c0, c1] = [unproject((d0 - middle) / fit), unproject((d1 - middle) / fit)];
    if (c1 <= c0) continue;
    const span = (across * fit * eye) / depth((c0 + c1) / 2);
    const from = (across - span) / 2;
    if (rows) ctx.drawImage(source, x, y + along / 2 + c0, w, c1 - c0, x + from, d0, span, d1 - d0);
    else ctx.drawImage(source, x + along / 2 + c0, y, c1 - c0, h, d0, y + from, d1 - d0, span);
  }
  ctx.restore();
}

/** The capture in its place, clipped to the rounded corners when there is no inset band, or to a device's screen, which then covers it with what it has over the screen. */
export function paintCapture(ctx: Context, at: Layout, source: CanvasImageSource) {
  const { content: c, trim, device: d } = at;
  ctx.save();
  ctx.beginPath();
  if (d) ctx.roundRect(d.x + d.screen.x, d.y + d.screen.y, d.screen.w, d.screen.h, d.corners);
  else ctx.roundRect(c.x, c.y, c.w, c.h, at.frame.w > c.w ? 0 : at.radius);
  ctx.clip();
  ctx.drawImage(source, trim.x, trim.y, trim.w, trim.h, c.x, c.y, c.w, c.h);
  ctx.restore();
  if (d) paintDevice(ctx, d, "over");
}

/** The image of a wallpaper or picture fill. When `fresh`, the wallpaper is read again if it changed; a picture never changes. */
const loaded = new Map<string, Promise<ImageBitmap | null>>();
let wallpaperStamp = "";
export async function pictureOf(fill: Fill, fresh = false): Promise<ImageBitmap | null> {
  if (fill.kind !== "wallpaper" && fill.kind !== "picture") return null;
  const key = fill.kind === "wallpaper" ? "wallpaper" : fill.id;
  if (fresh && fill.kind === "wallpaper") {
    const stamp = await call("wallpaper_stamp");
    if (stamp !== wallpaperStamp) loaded.delete(key);
    wallpaperStamp = stamp;
  }
  if (!loaded.has(key)) {
    const reading = fill.kind === "wallpaper"
      ? call("wallpaper_image").then((bytes) => createImageBitmap(rawPixels(bytes)))
      : pictures.get(fill.id).then((blob) => (blob ? createImageBitmap(blob) : null));
    loaded.set(key, reading.catch((error) => (console.error("background:", error), null)));
  }
  return loaded.get(key)!;
}

/** A capture dressed, and the look it wears: a window keeps its own corners, so it gets no inset, no rounding and no trim. */
export async function dress(source: CanvasImageSource, pixels: ImageData, style: Style, scale: number, window: boolean) {
  const look = window ? { ...style, inset: 0, radius: 0, balance: false } : style;
  const at = layout(pixels.width, pixels.height, look, scale, look.balance ? balanced(pixels) : undefined);
  if (!at) throw new RangeError("Background too large");
  const ctx = new OffscreenCanvas(at.w, at.h).getContext("2d")!;
  const insetColor = insetColorOf(look, pixels);
  paintUnder(ctx, at, look, scale, insetColor, await pictureOf(look.fill, true), window ? source : undefined);
  paintFront(ctx, at, look, scale, insetColor, source);
  return { ctx, look };
}

/** Dresses a capture the core sends with the preset of every capture, and sends it back; on any failure, says so and the capture leaves plain. */
export async function dressJob(job: StyleJob) {
  try {
    const found = presetStyle(job.preset);
    if (!found) return await styleResult(job.id);
    const style = job.shuffle ? { ...found, fill: await nextGradient() } : found;
    const bytes = await call("style_source", { id: job.id });
    const pixels = rawPixels(bytes);
    const bitmap = await rawBitmap(pixels);
    const { ctx, look } = await dress(bitmap, pixels, style, job.scale, job.window);
    await styleResult(job.id, { image: ctx.getImageData(0, 0, ctx.canvas.width, ctx.canvas.height), style: JSON.stringify(look) });
  } catch (error) {
    console.error("style job:", error);
    await styleResult(job.id).catch(console.error);
  }
}

/** The pictures the user added for backgrounds, kept in the web view's own database. */
export const pictures = {
  open: () =>
    new Promise<IDBDatabase>((resolve, reject) => {
      const request = indexedDB.open("keenshot", 1);
      request.onupgradeneeded = () => request.result.createObjectStore("pictures");
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    }),
  async run<T>(mode: IDBTransactionMode, act: (store: IDBObjectStore) => IDBRequest<T>) {
    const db = await pictures.open();
    return new Promise<T>((resolve, reject) => {
      const request = act(db.transaction("pictures", mode).objectStore("pictures"));
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
    });
  },
  get: (id: string) => pictures.run<Blob | undefined>("readonly", (store) => store.get(id)),
  async list() {
    const [keys, blobs] = await Promise.all([
      pictures.run<IDBValidKey[]>("readonly", (store) => store.getAllKeys()),
      pictures.run<Blob[]>("readonly", (store) => store.getAll()),
    ]);
    return keys.map((key, i) => ({ id: String(key), blob: blobs[i] }));
  },
  /** Keeps a copy, at most `WIDEST` pixels across; the user's file is never touched. */
  async add(file: File) {
    const bitmap = await createImageBitmap(file);
    const fit = Math.min(1, WIDEST / bitmap.width);
    const canvas = new OffscreenCanvas(Math.round(bitmap.width * fit), Math.round(bitmap.height * fit));
    const ctx = canvas.getContext("2d")!;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
    const blob = await canvas.convertToBlob({ type: "image/webp", quality: 0.9 });
    const id = `p${Date.now()}${Math.floor(Math.random() * 1000)}`;
    await pictures.run("readwrite", (store) => store.put(blob, id));
    return id;
  },
  remove: (id: string) => {
    loaded.delete(id);
    return pictures.run("readwrite", (store) => store.delete(id));
  },
};
const WIDEST = 2560;

/** A named look. The built-in one is always first and never changes. */
export type Preset = { id: string; name: string; style: Style };
export const DEFAULT_ID = "default";
export type CustomFill = Extract<Fill, { kind: "custom" }>;
/** The presets, the last one applied, the background turn of "a different background at each capture", and the user's gradients. */
type Saved = { presets: Preset[]; last: string; turn: number; gradients: CustomFill[] };
export const SAVED = "keenshot.styles";
export const NAME_LENGTH = 20;
export const KEPT_GRADIENTS = 24;

function readSaved(): Saved | null {
  let saved;
  try {
    saved = JSON.parse(localStorage.getItem(SAVED) ?? "{}");
  } catch {
    return null;
  }
  if (!saved || typeof saved !== "object" || Array.isArray(saved)) return null;
  const presets = saved.presets ?? [];
  if (!Array.isArray(presets) || !presets.every((p) => typeof p?.id === "string" && typeof p.name === "string")) return null;
  const gradients = (Array.isArray(saved.gradients) ? saved.gradients : []).map(fillOf).filter((fill: Fill): fill is CustomFill => fill.kind === "custom");
  const last = typeof saved.last === "string" ? saved.last : DEFAULT_ID;
  const turn = Number.isSafeInteger(saved.turn) ? saved.turn : 0;
  return { presets, last, turn, gradients: gradients.slice(0, KEPT_GRADIENTS) };
}
export function loadSaved(): Saved {
  return readSaved() ?? { presets: [], last: DEFAULT_ID, turn: 0, gradients: [] };
}
/** Changes what the windows share under `key`. Read it inside the lock, including for preset changes. */
export async function updateStored<T>(key: string, read: () => T | null, change: (saved: T) => void) {
  const write = () => {
    const saved = read();
    // Never replace an unreadable record with the display defaults.
    if (!saved) throw new Error(`Cannot read ${key}`);
    change(saved);
    localStorage.setItem(key, JSON.stringify(saved));
    return saved;
  };
  return navigator.locks ? navigator.locks.request(key, write) : write();
}
export const updateSaved = (change: (saved: Saved) => void) => updateStored(SAVED, readSaved, change);
/** The look of a preset, filled with today's fields; `null` when it is gone. */
export function presetStyle(id: string): Style | null {
  if (id === DEFAULT_ID) return DEFAULT_STYLE;
  const found = loadSaved().presets.find((preset) => preset.id === id);
  return found ? sanitizeStyle(found.style) : null;
}

/** "A different background at each capture": the next gradient, never the one of the capture before. */
async function nextGradient(): Promise<Fill> {
  const saved = await updateSaved((now) => now.turn++);
  return { kind: "gradient", index: (saved.turn - 1) % GRADIENTS.length };
}

/** `#rrggbb`, or `#rrggbbaa` as the colour picker writes a colour with opacity. */
const HEX = /^#[0-9a-f]{6}([0-9a-f]{2})?$/i;
const SHADOWS: readonly Style["shadow"][] = ["none", "spread", "hug"];
const EFFECTS: readonly Style["effect"][] = ["none", "blur", "grain"];
const oneOf = <T>(list: readonly T[], value: unknown, fallback: T) => (list.includes(value as T) ? (value as T) : fallback);
const bounded = (value: unknown, min: number, max: number, fallback: number) =>
  typeof value === "number" && Number.isFinite(value) ? clamp(Math.round(value), min, max) : fallback;
const hex = (value: unknown) => (typeof value === "string" && HEX.test(value) ? value : null);

function fillOf(value: unknown): Fill {
  const fill = (typeof value === "object" && value ? value : {}) as Record<string, unknown>;
  const color = hex(fill.color);
  switch (fill.kind) {
    case "gradient":
      return { kind: "gradient", index: bounded(fill.index, 0, GRADIENTS.length - 1, 0) };
    case "color":
      return color ? { kind: "color", color } : DEFAULT_STYLE.fill;
    case "transparent":
    case "wallpaper":
      return { kind: fill.kind };
    case "picture":
      return typeof fill.id === "string" ? { kind: "picture", id: fill.id } : DEFAULT_STYLE.fill;
    case "custom": {
      const stops = Array.isArray(fill.stops) ? fill.stops.map(hex) : [];
      const known = SHAPES.includes(fill.shape as Shape) && stops.length >= MIN_STOPS && stops.length <= MAX_STOPS && stops.every(Boolean);
      return known ? { kind: "custom", shape: fill.shape as Shape, stops: stops as string[] } : DEFAULT_STYLE.fill;
    }
    default:
      return DEFAULT_STYLE.fill;
  }
}

/** A look from anywhere (a project file, a saved preset, a change in the panel) with every field known and in its
 * range: what is missing or wrong takes the default. A project written by hand cannot ask for a giant canvas. */
export function sanitizeStyle(look: unknown): Style {
  const style = { ...DEFAULT_STYLE, ...(typeof look === "object" && look ? look : {}) } as Record<keyof Style, unknown>;
  const base = DEFAULT_STYLE;
  return {
    fill: fillOf(style.fill),
    padding: bounded(style.padding, 0, 200, base.padding),
    inset: bounded(style.inset, 0, 200, base.inset),
    insetColor: hex(style.insetColor),
    radius: bounded(style.radius, 0, 50, base.radius),
    shadow: oneOf(SHADOWS, style.shadow, base.shadow),
    opacity: bounded(style.opacity, 20, 100, base.opacity),
    effect: oneOf(EFFECTS, style.effect, base.effect),
    strength: bounded(style.strength, 1, 10, base.strength),
    align: bounded(style.align, 0, 8, base.align),
    balance: typeof style.balance === "boolean" ? style.balance : base.balance,
    format: oneOf(FORMATS, style.format, base.format),
    device: oneOf(DEVICES, style.device, base.device),
    deviceTheme: oneOf(DEVICE_THEMES, style.deviceTheme, base.deviceTheme),
    tilt: oneOf(TILTS, style.tilt, base.tilt),
  };
}
