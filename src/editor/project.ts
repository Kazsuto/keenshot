// A KeenShot project: the image under the annotations, the annotations themselves and the look around them,
// in one JSON file that the editor opens again with every annotation still editable. FORMAT.md describes it.

import { type Item, type Kind, DEFAULTS, make } from "./annotations";
import { type Style, sanitizeStyle } from "./style";

/** The version this editor writes; it reads this one only. */
export const VERSION = 1;

export type Project = {
  keenshot: typeof VERSION;
  /** The image under the annotations, as a PNG data URL, and its size in pixels. */
  width: number;
  height: number;
  image: string;
  /** The screen scale the annotations' sizes are drawn at. */
  scale: number;
  items: Item[];
  /** The pictures of image items, as PNG data URLs, by their `src`. */
  pictures: Record<string, string>;
  /** The look around the image, `null` for none, and the scale its lengths are drawn at. */
  look: Style | null;
  lookScale: number;
  /** The feedback folder its notes were last sent to, `0` before the first sending. */
  feedback: number;
};

const asPng = async (source: ImageBitmap | OffscreenCanvas | ImageData) => {
  const canvas = new OffscreenCanvas(source.width, source.height);
  const ctx = canvas.getContext("2d")!;
  if (source instanceof ImageData) ctx.putImageData(source, 0, 0);
  else ctx.drawImage(source, 0, 0);
  const blob = await canvas.convertToBlob({ type: "image/png" });
  return new Promise<string>((done, failed) => {
    const reader = new FileReader();
    reader.onload = () => done(reader.result as string);
    reader.onerror = () => failed(reader.error);
    reader.readAsDataURL(blob);
  });
};

/** The project of an editor, as the bytes of its file. Only the pictures its items use are kept. */
export async function encode(pixels: ImageData, scale: number, items: Item[], pictures: Map<number, ImageBitmap>, look: Style | null, lookScale: number, feedback = 0) {
  const used = [...new Set(items.filter((item) => item.kind === "image").map((item) => item.src))].filter((src) => pictures.has(src));
  const project: Project = {
    keenshot: VERSION,
    width: pixels.width,
    height: pixels.height,
    image: await asPng(pixels),
    scale,
    items,
    pictures: Object.fromEntries(await Promise.all(used.map(async (src) => [src, await asPng(pictures.get(src)!)]))),
    look,
    lookScale,
    feedback,
  };
  return new TextEncoder().encode(JSON.stringify(project));
}

/** Pixels taken as they are, without colour conversion, as the editor takes a capture. */
const bitmapOf = (url: string) => {
  if (!url.startsWith("data:image/")) throw new Error("not an image");
  // A plain loop: a mapping callback per character takes seconds on a large image.
  const text = atob(url.slice(url.indexOf(",") + 1));
  const bytes = new Uint8Array(text.length);
  for (let at = 0; at < text.length; at++) bytes[at] = text.charCodeAt(at);
  return createImageBitmap(new Blob([bytes]), { premultiplyAlpha: "none", colorSpaceConversion: "none" });
};

const KINDS = Object.keys(DEFAULTS) as Kind[];
const positive = (value: unknown, fallback: number) => (typeof value === "number" && value > 0 ? value : fallback);

/** Reads a project file: the decoded image and pictures, and the rest as it was saved; throws when it is not one this
 * editor reads. Unknown kinds are left out; missing fields take their defaults, so a file written by hand needs only
 * what it changes. */
export async function decode(bytes: ArrayBuffer) {
  const project = JSON.parse(new TextDecoder().decode(bytes)) as Partial<Project>;
  if (project.keenshot !== VERSION || typeof project.image !== "string") throw new Error("not a KeenShot project of this version");
  const image = await bitmapOf(project.image);
  const pictures = new Map<number, ImageBitmap>();
  for (const [src, url] of Object.entries(project.pictures ?? {})) pictures.set(Number(src), await bitmapOf(url));
  const seen = new Set<number>();
  const items = (Array.isArray(project.items) ? project.items : [])
    .filter((item) => KINDS.includes(item?.kind))
    .map((item) => {
      // Every annotation keeps an id of its own.
      const id = typeof item.id === "number" && !seen.has(item.id) ? item.id : Math.max(0, ...seen) + 1;
      seen.add(id);
      return { ...make(item.kind, id, "#ff4f8b", {}, { x: 0, y: 0 }), ...item, id };
    });
  const scale = positive(project.scale, devicePixelRatio);
  return { image, scale, items, pictures, look: project.look ? sanitizeStyle(project.look) : null, lookScale: positive(project.lookScale, scale), feedback: positive(project.feedback, 0) };
}
