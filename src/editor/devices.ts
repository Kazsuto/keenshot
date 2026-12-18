// Device frames around a capture: three windows, a laptop, a monitor, a phone and a tablet. Generic shapes,
// drawn with canvas paths only, in a light or a dark finish; no picture, no product.

import type { Box } from "./annotations";

export const DEVICES = ["none", "windows", "macos", "browser", "laptop", "monitor", "phone", "tablet"] as const;
export type Device = (typeof DEVICES)[number];
export const DEVICE_THEMES = ["light", "dark"] as const;
export type DeviceTheme = (typeof DEVICE_THEMES)[number];

/**
 * A frame's geometry, from its top-left corner, in image pixels: its outer size, its body (a window, a lid, a
 * monitor's panel, a phone), the body's corner `radius`, the screen and its corners (top-left, top-right,
 * bottom-right, bottom-left), and `u`, the length its details are measured in.
 */
export type Chrome = { kind: Exclude<Device, "none">; w: number; h: number; body: Box; radius: number; screen: Box; corners: number[]; u: number };
/** A frame in its place on the image, in its finish. */
export type Framed = Chrome & { theme: DeviceTheme; x: number; y: number };

const R = Math.round;
/** Title bar height and corner radius of each window, in logical pixels. */
const BARS = { windows: [32, 8], macos: [28, 10], browser: [44, 10] };
/** Width to height of the screens that have fixed proportions, upright. */
const RATIOS = { laptop: 16 / 10, monitor: 16 / 9, phone: 9 / 19.5, tablet: 3 / 4 };

/** The smallest screen of width to height `ratio` that holds a `w` by `h` capture whole. */
function fit(w: number, h: number, ratio: number) {
  const sw = Math.ceil(Math.max(w, h * ratio));
  return { sw, sh: Math.max(h, R(sw / ratio)) };
}

/**
 * The frame of `device` around a `capture.w` by `capture.h` capture whose screen had `scale`; `null` for none.
 * A window's screen is the capture itself, under a title bar; another device's screen is the smallest of its
 * proportions that holds the capture, which then sits in its middle. A wide capture turns the phone and the tablet.
 */
export function chromeOf(device: Device, capture: { w: number; h: number }, scale: number): Chrome | null {
  const { w: cw, h: ch } = capture;
  switch (device) {
    case "windows":
    case "macos":
    case "browser": {
      const [bar, radius] = BARS[device].map((length) => R(length * scale));
      const [w, h] = [cw, ch + bar];
      return { kind: device, w, h, body: { x: 0, y: 0, w, h }, radius, screen: { x: 0, y: bar, w: cw, h: ch }, corners: [0, 0, radius, radius], u: scale };
    }
    case "laptop": {
      const { sw, sh } = fit(cw, ch, RATIOS.laptop);
      const [side, top] = [R(0.045 * sh), R(0.065 * sh)];
      const lid = { w: sw + 2 * side, h: sh + top + side };
      const w = R(lid.w * 1.14);
      const x = R((w - lid.w) / 2);
      const screen = { x: x + side, y: top, w: sw, h: sh };
      return { kind: device, w, h: lid.h + R(0.05 * sh), body: { x, y: 0, ...lid }, radius: R(0.035 * sh), screen, corners: [0, 0, 0, 0], u: sh };
    }
    case "monitor": {
      const { sw, sh } = fit(cw, ch, RATIOS.monitor);
      const [side, chin] = [R(0.025 * sh), R(0.055 * sh)];
      const body = { x: 0, y: 0, w: sw + 2 * side, h: sh + side + chin };
      const stand = R(0.16 * sh) + R(0.035 * sh);
      return { kind: device, w: body.w, h: body.h + stand, body, radius: R(0.015 * sh), screen: { x: side, y: side, w: sw, h: sh }, corners: [0, 0, 0, 0], u: sh };
    }
    case "phone":
    case "tablet": {
      const upright = RATIOS[device];
      const { sw, sh } = fit(cw, ch, cw > ch ? 1 / upright : upright);
      const u = Math.min(sw, sh);
      const [side, round] = device === "phone" ? [R(0.04 * u), R(0.13 * u)] : [R(0.055 * u), R(0.035 * u)];
      const [w, h] = [sw + 2 * side, sh + 2 * side];
      return { kind: device, w, h, body: { x: 0, y: 0, w, h }, radius: round + side, screen: { x: side, y: side, w: sw, h: sh }, corners: [round, round, round, round], u };
    }
    default:
      return null;
  }
}

type Context = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

const FINISH = {
  light: { bar: "#f3f3f3", ink: "#1b1b1b", field: "#ffffff", rim: "#d4d7dd", bezel: "#f7f8fa", base: "#c9ccd3", dent: "#b2b6be", lens: "#9aa0aa" },
  dark: { bar: "#2b2b2b", ink: "#ededed", field: "#1c1c1c", rim: "#3a3b41", bezel: "#0e0f12", base: "#2c2d33", dent: "#1d1e22", lens: "#2a2c33" },
};
/** The three dots of the macOS-style window, close to minimize. */
const DOTS = ["#ef6b5f", "#f4bf4f", "#61c454"];

/** A laptop's base and a monitor's stand, under the body. */
function feet(d: Chrome) {
  if (d.kind === "laptop") return [{ x: 0, y: d.body.h, w: d.w, h: d.h - d.body.h }];
  if (d.kind !== "monitor") return [];
  const foot = { w: R(0.5 * d.u), h: R(0.035 * d.u) };
  const neck = { w: R(0.14 * d.u), h: d.h - d.body.h - foot.h };
  return [
    { x: R((d.w - neck.w) / 2), y: d.body.h, ...neck },
    { x: R((d.w - foot.w) / 2), y: d.h - foot.h, ...foot },
  ];
}

const bodyCorners = (d: Chrome) => (d.kind === "laptop" ? [d.radius, d.radius, 0, 0] : d.radius);

/** Adds the frame's outline to the current path, in place: what casts its shadow. */
export function traceDevice(ctx: Context, d: Framed) {
  const { x, y } = d;
  ctx.roundRect(x + d.body.x, y + d.body.y, d.body.w, d.body.h, bodyCorners(d));
  for (const part of feet(d)) ctx.rect(x + part.x, y + part.y, part.w, part.h);
}

function dot(ctx: Context, x: number, y: number, r: number, color: string) {
  ctx.fillStyle = color;
  ctx.beginPath();
  ctx.arc(x, y, r, 0, 2 * Math.PI);
  ctx.fill();
}

/** A window's title bar: three glyphs at the right, three dots at the left, or arrows and an empty address field. */
function titleBar(ctx: Context, d: Chrome, ink: string, field: string) {
  const { u, w } = d;
  const mid = d.screen.y / 2;
  ctx.strokeStyle = ink;
  ctx.lineWidth = Math.max(1, u);
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  if (d.kind === "windows") {
    const g = 5 * u;
    const [close, max, min] = [w - 23 * u, w - 69 * u, w - 115 * u];
    ctx.beginPath();
    ctx.moveTo(min - g, mid);
    ctx.lineTo(min + g, mid);
    ctx.moveTo(close - g, mid - g);
    ctx.lineTo(close + g, mid + g);
    ctx.moveTo(close + g, mid - g);
    ctx.lineTo(close - g, mid + g);
    ctx.stroke();
    ctx.beginPath();
    ctx.roundRect(max - g, mid - g, 2 * g, 2 * g, 1.5 * u);
    ctx.stroke();
  } else if (d.kind === "macos") DOTS.forEach((color, i) => dot(ctx, (20 + 20 * i) * u, mid, 6 * u, color));
  else {
    const a = 5 * u;
    ctx.lineWidth = 1.6 * u;
    ctx.globalAlpha = 0.75;
    ctx.beginPath();
    ctx.moveTo(20 * u + a / 2, mid - a);
    ctx.lineTo(20 * u - a / 2, mid);
    ctx.lineTo(20 * u + a / 2, mid + a);
    ctx.stroke();
    ctx.globalAlpha = 0.35;
    ctx.beginPath();
    ctx.moveTo(44 * u - a / 2, mid - a);
    ctx.lineTo(44 * u + a / 2, mid);
    ctx.lineTo(44 * u - a / 2, mid + a);
    ctx.stroke();
    ctx.globalAlpha = 1;
    const left = 66 * u;
    if (w - 16 * u - left > 40 * u) {
      ctx.fillStyle = field;
      ctx.beginPath();
      ctx.roundRect(left, mid - 13 * u, w - 16 * u - left, 26 * u, 13 * u);
      ctx.fill();
    }
  }
}

/**
 * Draws the frame `d`: with `under`, everything below the capture, its screen filled with `screen` (the
 * colour around a capture smaller than the screen); with `over`, what covers the capture (a phone's camera island).
 */
export function paintDevice(ctx: Context, d: Framed, part: "under" | "over", screen = "#000") {
  const c = FINISH[d.theme];
  const { u, body, screen: s } = d;
  ctx.save();
  ctx.translate(d.x, d.y);
  if (part === "over") {
    if (d.kind === "phone") {
      // The island, upright at the top of the screen, at its left when the phone lies down.
      const [long, thick, gap] = [R(0.28 * u), R(0.085 * u), R(0.03 * u)];
      const upright = s.h >= s.w;
      const [iw, ih] = upright ? [long, thick] : [thick, long];
      const [ix, iy] = upright ? [s.x + R((s.w - iw) / 2), s.y + gap] : [s.x + gap, s.y + R((s.h - ih) / 2)];
      ctx.fillStyle = "#050505";
      ctx.beginPath();
      ctx.roundRect(ix, iy, iw, ih, thick / 2);
      ctx.fill();
      dot(ctx, upright ? ix + iw - thick / 2 : ix + iw / 2, upright ? iy + ih / 2 : iy + ih - thick / 2, thick * 0.28, "#1a1c22");
    }
    ctx.restore();
    return;
  }
  if (d.kind === "windows" || d.kind === "macos" || d.kind === "browser") {
    ctx.fillStyle = c.bar;
    ctx.beginPath();
    ctx.roundRect(0, 0, d.w, d.h, d.radius);
    ctx.fill();
    titleBar(ctx, d, c.ink, c.field);
  } else {
    const [base, notch] = [feet(d)[0], R(0.16 * d.w)];
    for (const [i, part] of feet(d).entries()) {
      ctx.fillStyle = d.kind === "monitor" && i === 0 ? c.dent : c.base;
      ctx.beginPath();
      ctx.roundRect(part.x, part.y, part.w, part.h, d.kind === "laptop" ? [0, 0, R(part.h / 2), R(part.h / 2)] : i ? R(part.h / 2) : 0);
      ctx.fill();
    }
    if (d.kind === "laptop") {
      // The dent that lifts the lid, in the middle of the base's front edge.
      ctx.fillStyle = c.dent;
      ctx.beginPath();
      ctx.roundRect(R((d.w - notch) / 2), base.y, notch, R(base.h * 0.35), [0, 0, R(base.h * 0.35), R(base.h * 0.35)]);
      ctx.fill();
    }
    const rim = Math.max(1, R(0.01 * u));
    const corners = bodyCorners(d);
    const inner = typeof corners === "number" ? Math.max(0, corners - rim) : corners.map((r) => Math.max(0, r - rim));
    ctx.fillStyle = c.rim;
    ctx.beginPath();
    ctx.roundRect(body.x, body.y, body.w, body.h, corners);
    ctx.fill();
    ctx.fillStyle = c.bezel;
    ctx.beginPath();
    ctx.roundRect(body.x + rim, body.y + rim, body.w - 2 * rim, body.h - 2 * rim, inner);
    ctx.fill();
    // A camera lens in the bezel above the screen, or at its left on a tablet lying down.
    const lens = Math.max(1, R(0.009 * u));
    if (d.kind === "laptop" || (d.kind === "tablet" && s.h >= s.w)) dot(ctx, body.x + body.w / 2, s.y / 2, lens, c.lens);
    else if (d.kind === "tablet") dot(ctx, s.x / 2, body.h / 2, lens, c.lens);
  }
  ctx.fillStyle = screen;
  ctx.beginPath();
  ctx.roundRect(s.x, s.y, s.w, s.h, d.corners);
  ctx.fill();
  ctx.restore();
}
