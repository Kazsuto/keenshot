import type { ProjectLook, Settings } from "../commands";

type Size = { width: number; height: number };
type Point = { x: number; y: number };
/** Coordinates on the selected monitor, in physical pixels. */
export type Area = Point & Size;

/** Aspect ratios of the bar, width over height. */
export const RATIOS: [string, number][] = [
  ["1:1", 1], ["5:4", 5 / 4], ["4:3", 4 / 3], ["7:5", 7 / 5], ["3:2", 3 / 2], ["16:10", 16 / 10],
  ["16:9", 16 / 9], ["1.85:1", 1.85], ["2.35:1", 2.35], ["2:3", 2 / 3], ["9:16", 9 / 16],
];

/** The dark around the area of a project's take. */
export const veilOf = (look: ProjectLook) => `rgba(13, 13, 17, ${look.frameDim / 100})`;
/** The frame of a project's area, outside it, with a dark line that shows a light color on a light page. */
export const frameOf = (look: ProjectLook, dim: boolean) =>
  `0 0 0 ${look.frameWidth}px ${look.frameColor}, 0 0 0 ${look.frameWidth + 1}px rgba(0, 0, 0, .55)${dim ? `, 0 0 0 9999px ${veilOf(look)}` : ""}`;

/** Place a size at the current corner (or in the middle), moving it before shrinking it. */
export function fitArea(screen: Size, area: Area | undefined, width: number, height: number, locked = true): Area {
  const scale = locked ? Math.min(1, screen.width / width, screen.height / height) : 1;
  width = Math.max(1, Math.min(screen.width, Math.round(width * scale)));
  height = Math.max(1, Math.min(screen.height, Math.round(height * scale)));
  return {
    x: Math.min(area?.x ?? Math.round((screen.width - width) / 2), screen.width - width),
    y: Math.min(area?.y ?? Math.round((screen.height - height) / 2), screen.height - height),
    width, height,
  };
}

const even = (value: number) => 2 * Math.floor(value / 2);

/** record::take drops the last odd row and column before scaling. */
export function recordingFrame(area: Area): Area {
  return { ...area, width: even(area.width), height: even(area.height) };
}

/** Mirror record::output_size while dragging, then media::Frames::open for a GIF. */
export function outputSize({ width, height }: Size, scale: number,
  settings: Pick<Settings, "videoDownscale" | "videoMax" | "recGif" | "gifWidth">): Size {
  const [long, short] = { origin: [4096, 4096], p1080: [1920, 1080], p720: [1280, 720] }[settings.videoMax];
  const fit = Math.min(settings.videoDownscale && scale > 1 ? 1 / scale : 1,
    long / Math.max(width, height), short / Math.min(width, height));
  width = Math.max(2, even(width * fit));
  height = Math.max(2, even(height * fit));
  if (settings.recGif && settings.gifWidth > 0 && settings.gifWidth < width) {
    height = Math.max(2, even(height * settings.gifWidth / width));
    width = settings.gifWidth;
  }
  return { width, height };
}

/** One drag, anchored to the opposite edge. On a modifier change resume at the last
 * displayed size, even if the pointer has travelled far from a constrained corner. */
export function handleDrag({ from, edges, x, y }: Point & { from: Area; edges: string }, lock: number | null, screen: Size, video = false) {
  const dx = edges.includes("w") ? -1 : edges.includes("e") ? 1 : 0;
  const dy = edges.includes("n") ? -1 : edges.includes("s") ? 1 : 0;
  const right = from.x + from.width, bottom = from.y + from.height;
  const maxW = dx < 0 ? right : screen.width - from.x;
  const maxH = dy < 0 ? bottom : screen.height - from.y;
  let base = from, last = from, lastX = x, lastY = y;
  let shifted = false, stepped = false;
  let horizontal: boolean | undefined;
  return (px: number, py: number, shift: boolean, ctrl: boolean): Area => {
    if (shift !== shifted || ctrl !== stepped) {
      base = last;
      x = lastX;
      y = lastY;
      shifted = shift;
      stepped = ctrl;
      horizontal = undefined;
    }
    if (px === lastX && py === lastY) return last;
    lastX = px;
    lastY = py;
    const ratio = shift ? from.width / from.height : lock;
    const step = (length: number, delta: number) => {
      if (!ctrl) return length + delta;
      return Math.abs(delta) < 5 ? length : Math.max(10, Math.round((length + delta) / 10) * 10);
    };
    const dw = (px - x) * dx, dh = (py - y) * dy;
    let width = step(base.width, dw), height = step(base.height, dh);
    if (ratio) {
      // Keep the leading axis for this gesture so crossing the diagonal cannot flip the size.
      horizontal ??= !dy || (!!dx && Math.abs(dw) >= Math.abs(dh));
      if (horizontal) {
        width = Math.min(width, maxW, maxH * ratio);
        height = width / ratio;
      } else {
        height = Math.min(height, maxH, maxW / ratio);
        width = height * ratio;
      }
    }
    width = Math.max(1, Math.min(maxW, Math.round(width)));
    height = Math.max(1, Math.min(maxH, Math.round(height)));
    if (video) {
      width = Math.max(2, even(width));
      height = Math.max(2, even(height));
    }
    last = { x: dx < 0 ? right - width : from.x, y: dy < 0 ? bottom - height : from.y, width, height };
    return last;
  };
}
