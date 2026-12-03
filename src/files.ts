// What the history and the library show of a file: its pixels, its weight and its age.
import type { Format } from "./commands";
import { locale, t } from "./i18n";

/** The image formats KeenShot writes: its name in the settings, as shown, and its file extension. */
export const FORMATS: [Format, string, string][] = [
  ["png", "PNG", "png"],
  ["jpeg", "JPEG", "jpg"],
  ["webp", "WebP", "webp"],
  ["avif", "AVIF", "avif"],
];

/** The pixels the core sends: width and height as little-endian u32, then RGBA. */
export function rawPixels(buffer: ArrayBuffer): ImageData {
  const [width, height] = new Uint32Array(buffer, 0, 2);
  return new ImageData(new Uint8ClampedArray(buffer, 8), width, height);
}

/** A bitmap of pixels taken as they are, without colour conversion, so a canvas holds the capture's own pixels. */
export const rawBitmap = (pixels: ImageData) => createImageBitmap(pixels, { premultiplyAlpha: "none", colorSpaceConversion: "none" });

/** The pixels of an image file the page may load, decoded by the web view, which reads every format KeenShot lists. */
export async function decode(url: string): Promise<ImageData> {
  const bitmap = await createImageBitmap(await (await fetch(url)).blob());
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  const context = canvas.getContext("2d")!;
  context.drawImage(bitmap, 0, 0);
  return context.getImageData(0, 0, bitmap.width, bitmap.height);
}

/** 412 kB, 3.4 MB. */
export const weight = (bytes: number) =>
  new Intl.NumberFormat(locale, {
    style: "unit",
    unit: bytes < 1e6 ? "kilobyte" : "megabyte",
    maximumFractionDigits: bytes < 1e6 ? 0 : 1,
  }).format(bytes < 1e6 ? Math.max(1, bytes / 1e3) : bytes / 1e6);

/** How long ago `time` (ms since 1970) was: just now, 4 min ago, 1 hr ago, yesterday, Monday, then the date. */
export function age(time: number) {
  const now = Date.now();
  const relative = new Intl.RelativeTimeFormat(locale, { numeric: "auto", style: "short" });
  const minutes = Math.round((time - now) / 60_000);
  if (minutes > -1) return t("history.now");
  if (minutes > -60) return relative.format(minutes, "minute");
  const midnight = (moment: number) => new Date(moment).setHours(0, 0, 0, 0);
  const days = Math.round((midnight(time) - midnight(now)) / 86_400_000);
  if (days === 0) return relative.format(Math.round(minutes / 60), "hour");
  if (days === -1) return relative.format(-1, "day");
  if (days > -7) return new Intl.DateTimeFormat(locale, { weekday: "long" }).format(time);
  return new Intl.DateTimeFormat(locale, { day: "numeric", month: "short" }).format(time);
}

/** The date and time of `time`, in full. */
export const when = (time: number) => new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(time);
