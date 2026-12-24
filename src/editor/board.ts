// The drawings laid over a film: the editor's own annotations, each with its record (FORMAT.md), its picture and its
// moment. The same code draws them during the take and in the project, so the film shows what was seen.
import { type HandleKey, type Item, type Kind, type Point, type Settings, DEFAULTS, ROTATES, bounds, centre, clamp, curvePoints, dragged, drawn, extent, frame, make, render, turn } from "./annotations";

export const DRAW_TOOLS = ["select", "pencil", "hl", "arrow", "rect", "rectf", "ell", "ellf", "text"] as const;
/** Those of a project: the last three change the picture of the film under them, so they need one that is there. */
export const PROJECT_TOOLS = [...DRAW_TOOLS, "count", "zoom", "spot", "mask"] as const;
export type DrawTool = (typeof PROJECT_TOOLS)[number];
/** What the core does to the picture under the drawings, which the page asks it for. */
export const acts = ({ kind }: Pick<Item, "kind">) => kind === "zoom" || kind === "spot" || kind === "mask";
/** It has nothing of its own to lay over the film. */
const bare = ({ kind }: Pick<Item, "kind">) => kind === "spot" || kind === "mask";
export const turns = (item: Pick<Item, "kind">) => !acts(item) && item.kind !== "count";
/** `size`: 1 to 3. */
export type Pen = { tool: DrawTool; color: string; size: number };
type Picture = ImageBitmap | OffscreenCanvas;
export type Size = [number, number];

/** One drawing. It is never changed: a move or another colour makes a new one, with a record of its own. */
export type Drawing = {
  id: number;
  item: Item;
  /** What the sizes of the item are multiplied by. */
  scale: number;
  /** The picture that was pasted, and its record: the project keeps it once. */
  pasted?: { picture: ImageBitmap; name: string };
  /** What the film shows, and where: left, top, width and height in its pixels. */
  at: [number, number, number, number];
  flat: Picture;
  /** Its record, once the core keeps it. */
  name?: string;
};

let last = 0;
/** Never twice, even in another session: two equal drawings keep two records. */
export const fresh = () => (last = Math.max(last + 1, Date.now() * 100));

const shared = new Map<string, OffscreenCanvas>();
const blank = ([w, h]: Size) => {
  const key = `${w}x${h}`;
  const known = shared.get(key);
  if (known) return known;
  shared.clear();
  const canvas = new OffscreenCanvas(w, h);
  shared.set(key, canvas);
  return canvas;
};

/** The item alone, on nothing, at the size of the film. */
export function paint(ctx: CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D, film: Size, { item, scale, pasted }: Pick<Drawing, "item" | "scale" | "pasted">, typing = false) {
  if (bare(item)) return ctx.clearRect(0, 0, ...film);
  const pictures = new Map(pasted && [[item.src, pasted.picture]]);
  render(ctx, { base: blank(film), pixels: null as unknown as ImageData, scale, pictures }, [item], typing ? item.id : undefined);
}

/** Where the picture of an item goes: whole pixels of the film, room left for what its bounds do not count. */
export function place(item: Item, scale: number, [w, h]: Size): Drawing["at"] | null {
  // The bounds only know the middle of a curve, which can swell past it.
  const box = item.kind === "arrow" ? extent(curvePoints(item)) : bounds(item, scale);
  const room = item.kind === "image" || bare(item) ? 1 : item.kind === "zoom" ? 16 * Math.max(1, scale) : item.size * scale * (item.kind === "arrow" ? 3 : 1) + 8 * Math.max(1, scale);
  const [x, y] = [clamp(Math.floor(box.x - room), 0, w), clamp(Math.floor(box.y - room), 0, h)];
  const [right, bottom] = [clamp(Math.ceil(box.x + box.w + room), 0, w), clamp(Math.ceil(box.y + box.h + room), 0, h)];
  return right > x && bottom > y ? [x, y, right - x, bottom - y] : null;
}

/** The drawing an item makes, or nothing when it is all outside the film. */
export function finished(film: Size, { id, item, scale, pasted }: Pick<Drawing, "id" | "item" | "scale" | "pasted">): Drawing | null {
  const at = place(item, scale, film);
  if (!at) return null;
  const whole = new OffscreenCanvas(...film);
  paint(whole.getContext("2d")!, film, { item, scale, pasted });
  const flat = new OffscreenCanvas(at[2], at[3]);
  flat.getContext("2d")!.drawImage(whole, -at[0], -at[1]);
  return { id, item, scale, pasted, at, flat };
}

const CRC = Uint32Array.from({ length: 256 }, (_, n) => {
  for (let i = 0; i < 8; i++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
  return n;
});

/**
 * A PNG of straight RGBA pixels. The browser's own encoder waits for the page to be idle, up to a second: a drawing
 * would come late in the film.
 */
export async function encoded({ width, height, data }: { width: number; height: number; data: Uint8ClampedArray }) {
  const row = width * 4;
  // Each line starts with its filter: none.
  const lines = new Uint8Array((row + 1) * height);
  for (let y = 0; y < height; y++) lines.set(data.subarray(y * row, (y + 1) * row), y * (row + 1) + 1);
  const packed = await new Response(new Blob([lines]).stream().pipeThrough(new CompressionStream("deflate"))).arrayBuffer();
  const head = new Uint8Array(13);
  const size = new DataView(head.buffer);
  size.setUint32(0, width);
  size.setUint32(4, height);
  // Eight bits for each of red, green, blue and alpha.
  head.set([8, 6], 8);
  const chunk = (name: string, body: Uint8Array) => {
    const bytes = new Uint8Array(12 + body.length);
    const view = new DataView(bytes.buffer);
    view.setUint32(0, body.length);
    bytes.set(new TextEncoder().encode(name), 4);
    bytes.set(body, 8);
    let crc = -1;
    for (let i = 4; i < 8 + body.length; i++) crc = CRC[(crc ^ bytes[i]) & 255] ^ (crc >>> 8);
    view.setUint32(8 + body.length, ~crc >>> 0);
    return bytes;
  };
  const parts = [Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10), chunk("IHDR", head), chunk("IDAT", new Uint8Array(packed)), chunk("IEND", new Uint8Array())];
  return new Uint8Array(await new Blob(parts).arrayBuffer());
}

export const png = (picture: Picture) => {
  const ctx = new OffscreenCanvas(picture.width, picture.height).getContext("2d")!;
  ctx.drawImage(picture, 0, 0);
  return encoded(ctx.getImageData(0, 0, picture.width, picture.height));
};

type Shape = Pick<Drawing, "at" | "scale" | "item"> & { pasted?: string };

/** A record: the length of its shape, the shape, then its picture. */
export function pack(shape: Shape, picture: Uint8Array) {
  const text = new TextEncoder().encode(JSON.stringify(shape));
  const record = new Uint8Array(4 + text.length + picture.length);
  new DataView(record.buffer).setUint32(0, text.length, true);
  record.set(text, 4);
  record.set(picture, 4 + text.length);
  return record;
}

export const recordOf = async ({ item, scale, at, flat, pasted }: Drawing) => pack({ at, scale, item, pasted: pasted?.name }, await png(flat));

/** What the core gives of a drawing: the length of its record, the record, then the picture it was pasted from. */
export function unpack(bytes: ArrayBuffer) {
  const view = new DataView(bytes);
  const [end, text] = [4 + view.getUint32(0, true), 8 + view.getUint32(4, true)];
  const read = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 8, text - 8))) as Shape;
  if (!(read.item.kind in DEFAULTS)) throw new Error("unknown drawing");
  // A field a later version adds, or that a file written by hand leaves out, takes its default.
  const item: Item = { ...make(read.item.kind, 0, "#ff453a", {}, { x: 0, y: 0 }), ...read.item };
  return { ...read, item, picture: new Uint8Array(bytes, text, end - text), source: new Uint8Array(bytes, end) };
}

export const pictureOf = (png: Uint8Array) => createImageBitmap(new Blob([png as BlobPart]));

/** Opens a drawing the core gave: its picture is the one the film shows. */
export async function opened(id: number, name: string, bytes: ArrayBuffer): Promise<Drawing> {
  const { at, scale, item, picture, pasted, source } = unpack(bytes);
  return { id, name, at, scale, item, flat: await pictureOf(picture), pasted: pasted ? { name: pasted, picture: await pictureOf(source) } : undefined };
}

/** A pasted picture in the middle of the film. */
export async function pastedOn(film: Size, { name, png }: { name: string; png: Uint8Array }): Promise<Drawing | null> {
  const picture = await pictureOf(png);
  const id = fresh();
  return finished(film, { id, scale: 1, pasted: { name, picture }, item: laid(id, picture, film) });
}

/** What the pen gives an item of `kind`. */
export const penned = (kind: Kind, { color, size }: Pen): Settings => {
  // The ring of a loupe keeps its white, as in the editor.
  if (acts({ kind })) return {};
  const usual = DEFAULTS[kind].size;
  return { color, ...(usual && { size: usual * [0.5, 1, 2][size - 1] }) };
};

/** A shape being drawn. */
export type Stroke = {
  item: Item;
  from: Point;
  /** Where the pointer was last. */
  to: Point;
  shift: boolean;
  /** Freehand: the points that stay, whatever Shift does next. */
  kept: Point[];
  /** The direction an arrow had when Shift was pressed: only its length then changes. */
  way?: Point;
};

export const started = (item: Item, from: Point): Stroke => {
  const free = item.kind === "pencil" || item.kind === "hl";
  return { item: free ? { ...item, points: [from] } : item, from, to: from, shift: false, kept: free ? [from] : [] };
};

/**
 * The shape once the pointer is at `p`. Shift, read on each move, makes the end of a freehand stroke straight, a
 * rectangle square, an ellipse round, and keeps the direction of an arrow. Let go, the free shape goes on.
 */
export function followed(stroke: Stroke, p: Point, shift: boolean): Stroke {
  const { item, from, to } = stroke;
  let { kept, way } = stroke;
  if (item.kind === "pencil" || item.kind === "hl") {
    // The straight end is kept once Shift is released.
    if (stroke.shift && !shift) kept = item.points;
    const end = kept[kept.length - 1];
    if (!shift && Math.hypot(p.x - end.x, p.y - end.y) >= 1) kept = [...kept, p];
    return { ...stroke, to: p, shift, kept, item: { ...item, points: shift ? [...kept, p] : kept } };
  }
  if (item.kind === "arrow" && shift) {
    if (!stroke.shift) {
      const length = Math.hypot(to.x - from.x, to.y - from.y);
      way = length >= 3 ? { x: (to.x - from.x) / length, y: (to.y - from.y) / length } : undefined;
    }
    if (way) {
      const length = Math.max(0, (p.x - from.x) * way.x + (p.y - from.y) * way.y);
      return { ...stroke, to: p, shift, way, item: { ...item, x2: from.x + way.x * length, y2: from.y + way.y * length } };
    }
  }
  return { ...stroke, to: p, shift, way: undefined, item: drawn(item, from, p, shift) };
}

/** An item turned about its centre. */
export function rotated(item: Item, scale: number, angle: number): Item {
  if (!turns(item)) return item;
  if (ROTATES.includes(item.kind)) return { ...item, rot: item.rot + angle };
  const c = centre(frame(item, scale));
  const [a, b] = [turn({ x: item.x1, y: item.y1 }, c, angle), turn({ x: item.x2, y: item.y2 }, c, angle)];
  return { ...item, x1: a.x, y1: a.y, x2: b.x, y2: b.y, points: item.points.map((p) => turn(p, c, angle)) };
}

/** An item stretched from its first corner or point, for the keyboard. */
export function stretched(item: Item, dx: number, dy: number, scale: number): Item {
  const box = frame(item, scale);
  if (item.kind === "text" || item.kind === "count") return { ...item, size: Math.max(4, item.size + (dx + dy) / scale) };
  // A loupe stays round.
  if (item.kind === "zoom") dx = dy = dx + dy;
  if (item.points.length) {
    const [fx, fy] = [box.w ? Math.max(1, box.w + dx) / box.w : 1, box.h ? Math.max(1, box.h + dy) / box.h : 1];
    return { ...item, points: item.points.map((p) => ({ x: box.x + (p.x - box.x) * fx, y: box.y + (p.y - box.y) * fy })) };
  }
  if (item.kind === "arrow") return { ...item, x2: item.x2 + dx, y2: item.y2 + dy };
  return { ...item, x1: box.x, y1: box.y, x2: box.x + Math.max(1, box.w + dx), y2: box.y + Math.max(1, box.h + dy) };
}

/** The keys that size a freehand stroke or a text, which the editor only moves and turns. */
export const sized = (item: Item) => item.points.length > 0 || item.kind === "text";

/** An item while one of its handles goes from `from` to `p`. `se` sizes what has no box of its own to pull. */
export function pulled(start: Item, key: HandleKey, from: Point, p: Point, shift: boolean, scale: number): Item {
  if (key !== "se" || !sized(start)) return dragged(start, key, from, p, shift, scale);
  const box = frame(start, scale);
  const c = centre(box);
  // As if it were not turned: a text turns about its centre, which its size moves.
  const q = start.rot ? turn(p, c, -start.rot) : p;
  const [fx, fy] = [Math.max(1, q.x - box.x) / (box.w || 1), Math.max(1, q.y - box.y) / (box.h || 1)];
  if (start.kind === "text") {
    const f = Math.max(fx, fy);
    return { ...start, size: Math.max(4, start.size * f), x2: start.x1 + (start.x2 - start.x1) * f };
  }
  const both = shift ? Math.max(fx, fy) : 0;
  const [gx, gy] = [box.w ? both || fx : 1, box.h ? both || fy : 1];
  return { ...start, points: start.points.map((point) => ({ x: box.x + (point.x - box.x) * gx, y: box.y + (point.y - box.y) * gy })) };
}

/** At most 60 % of the film. */
export function laid(id: number, picture: { width: number; height: number }, [w, h]: Size): Item {
  const fit = Math.min(1, (w * 0.6) / picture.width, (h * 0.6) / picture.height);
  const [x, y] = [(w - picture.width * fit) / 2, (h - picture.height * fit) / 2];
  return { ...make("image", id, "#ffffff", {}, { x, y }), src: 1, x2: w - x, y2: h - y };
}
