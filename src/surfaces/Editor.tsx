import { getCurrentWindow } from "@tauri-apps/api/window";
import { type CSSProperties, type PointerEvent, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { type EditorOutput, call, editorOutput } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { type Key, t } from "../i18n";

/** Positions and sizes are in pixels of the image. Line widths and text sizes are in logical pixels, drawn
 * at the scale of the screen the editor opened on, so an annotation looks the same on any screen. */
type Point = { x: number; y: number };
type Arrow = { kind: "arrow"; id: number; color: string; x1: number; y1: number; x2: number; y2: number; width: number };
type Rect = { kind: "rect"; id: number; color: string; x1: number; y1: number; x2: number; y2: number; width: number };
type Text = { kind: "text"; id: number; color: string; x: number; y: number; text: string; size: number };
type Item = Arrow | Rect | Text;
type Tool = "select" | "rect" | "arrow" | "text";
/** A handle moves one corner of a shape: the coordinates it sets. */
type Handle = ["x1" | "x2", "y1" | "y2"];
type Gesture =
  | { kind: "pan"; x: number; y: number; left: number; top: number }
  | { kind: "draw" | "move" | "handle"; id: number; from: Point; start: Item; before: Item[]; moved: boolean; handle?: Handle };

/** Tools of T06, by their key; the 22 tools come with T07. */
const TOOLS: { tool: Tool; key: string; label: Key; icon: ReactNode }[] = [
  { tool: "select", key: "V", label: "editor.select", icon: icons.select },
  { tool: "rect", key: "R", label: "editor.rect", icon: icons.rect },
  { tool: "arrow", key: "A", label: "editor.arrow", icon: icons.arrow },
  { tool: "text", key: "T", label: "editor.text", icon: icons.text },
];
const COLORS = ["#ff4f8b", "#ff3b30", "#ff9f0a", "#ffe14d", "#30d158", "#0a84ff", "#161618", "#ffffff"];
const SIZES = [8, 10, 12, 14, 16, 18, 24, 32, 48, 64, 72];
const FONT = '"Segoe UI", sans-serif';
const LINE = 1.25;
/** Zoom bounds, the menu's fixed levels, and the step of the keys and of the menu. */
const ZOOM = { min: 0.25, max: 4, step: 0.1, levels: [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2] };
/** Room around the image inside the canvas area, in CSS pixels (`p-7`). */
const PAD = 28;
/** How far from a shape a click still takes it, in CSS pixels. */
const REACH = 6;

/** The last settings of each tool and the colour shared by all, kept between sessions. */
type Prefs = { color: string; arrow: number; rect: number; text: number };
const PREFS = "keenshot.editor";
const loadPrefs = (): Prefs => ({ color: COLORS[0], arrow: 4, rect: 4, text: 32, ...JSON.parse(localStorage.getItem(PREFS) ?? "{}") });

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);
const font = (size: number) => `700 ${size}px ${FONT}`;
const measurer = new OffscreenCanvas(1, 1).getContext("2d")!;

/** Where each line of a text starts and how tall it is: its box hugs the lines written. */
function textLayout(item: Text, scale: number) {
  const size = item.size * scale;
  measurer.font = font(size);
  const metrics = measurer.measureText("Hg");
  const lines = item.text.split("\n");
  const width = Math.max(size / 3, ...lines.map((line) => measurer.measureText(line).width));
  // The baseline sits where a text field puts it: the font's height centred in the line.
  const baseline = (size * LINE - metrics.fontBoundingBoxAscent - metrics.fontBoundingBoxDescent) / 2 + metrics.fontBoundingBoxAscent;
  return { lines, size, baseline, box: { x: item.x, y: item.y, w: width, h: lines.length * size * LINE } };
}

/** The rectangle an item covers, its stroke included. */
function bounds(item: Item, scale: number) {
  if (item.kind === "text") return textLayout(item, scale).box;
  const half = item.width * scale * (item.kind === "arrow" ? 2 : 0.5);
  const [x, y] = [Math.min(item.x1, item.x2), Math.min(item.y1, item.y2)];
  return { x: x - half, y: y - half, w: Math.abs(item.x2 - item.x1) + 2 * half, h: Math.abs(item.y2 - item.y1) + 2 * half };
}

type Context = CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D;

function paint(ctx: Context, item: Item, scale: number) {
  ctx.fillStyle = ctx.strokeStyle = item.color;
  ctx.lineCap = ctx.lineJoin = "round";
  if (item.kind === "text") {
    const { lines, size, baseline } = textLayout(item, scale);
    ctx.font = font(size);
    ctx.textBaseline = "alphabetic";
    lines.forEach((line, index) => ctx.fillText(line, item.x, item.y + index * size * LINE + baseline));
    return;
  }
  const width = item.width * scale;
  ctx.lineWidth = width;
  if (item.kind === "rect") {
    const [x, y, w, h] = [Math.min(item.x1, item.x2), Math.min(item.y1, item.y2), Math.abs(item.x2 - item.x1), Math.abs(item.y2 - item.y1)];
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, Math.min(4 * scale, w / 2, h / 2));
    ctx.stroke();
    return;
  }
  // An arrow: a straight shaft and a filled head at the end it was drawn to.
  const length = Math.hypot(item.x2 - item.x1, item.y2 - item.y1) || 1;
  const [ux, uy] = [(item.x2 - item.x1) / length, (item.y2 - item.y1) / length];
  const head = Math.min(length, width * 3 + 6 * scale);
  const [bx, by, spread] = [item.x2 - ux * head, item.y2 - uy * head, head * 0.6];
  ctx.beginPath();
  ctx.moveTo(item.x1, item.y1);
  ctx.lineTo(bx + ux * width * 0.5, by + uy * width * 0.5);
  ctx.stroke();
  ctx.beginPath();
  ctx.moveTo(item.x2, item.y2);
  ctx.lineTo(bx - uy * spread, by + ux * spread);
  ctx.lineTo(bx + uy * spread, by - ux * spread);
  ctx.closePath();
  ctx.fill();
  ctx.lineWidth = Math.min(width, head / 4);
  ctx.stroke();
}

/** The image and its annotations: what the canvas shows and what every output sends, pixel for pixel. */
function render(ctx: Context, base: ImageBitmap, items: Item[], scale: number, hidden?: number) {
  ctx.clearRect(0, 0, base.width, base.height);
  ctx.drawImage(base, 0, 0);
  for (const item of items) if (item.id !== hidden) paint(ctx, item, scale);
}

function flatten(base: ImageBitmap, items: Item[], scale: number) {
  const ctx = new OffscreenCanvas(base.width, base.height).getContext("2d")!;
  render(ctx, base, items, scale);
  return ctx;
}

/** True when point `p` is on the item, `reach` image pixels around it counted. */
function hits(item: Item, p: Point, scale: number, reach: number) {
  if (item.kind === "text") {
    const box = textLayout(item, scale).box;
    return p.x >= box.x - reach && p.x <= box.x + box.w + reach && p.y >= box.y - reach && p.y <= box.y + box.h + reach;
  }
  const half = (item.width * scale) / 2 + reach;
  if (item.kind === "arrow") {
    const [dx, dy] = [item.x2 - item.x1, item.y2 - item.y1];
    const along = clamp(((p.x - item.x1) * dx + (p.y - item.y1) * dy) / (dx * dx + dy * dy || 1), 0, 1);
    return Math.hypot(p.x - item.x1 - along * dx, p.y - item.y1 - along * dy) <= half;
  }
  // A rectangle is taken by its outline only, so another one can be drawn inside it.
  const [left, right] = [Math.min(item.x1, item.x2), Math.max(item.x1, item.x2)];
  const [top, bottom] = [Math.min(item.y1, item.y2), Math.max(item.y1, item.y2)];
  const outside = p.x < left - half || p.x > right + half || p.y < top - half || p.y > bottom + half;
  const inside = p.x > left + half && p.x < right - half && p.y > top + half && p.y < bottom - half;
  return !outside && !inside;
}

const handlesOf = (item: Item): Handle[] =>
  item.kind === "arrow" ? [["x1", "y1"], ["x2", "y2"]] : item.kind === "rect" ? [["x1", "y1"], ["x2", "y1"], ["x1", "y2"], ["x2", "y2"]] : [];

/** Point `p` held by Shift from the fixed point `o`: an arrow by steps of 45°, a rectangle square. */
function held(kind: Item["kind"], o: Point, p: Point): Point {
  const [dx, dy] = [p.x - o.x, p.y - o.y];
  if (kind === "rect") {
    const side = Math.max(Math.abs(dx), Math.abs(dy));
    return { x: o.x + Math.sign(dx || 1) * side, y: o.y + Math.sign(dy || 1) * side };
  }
  const angle = Math.round(Math.atan2(dy, dx) / (Math.PI / 4)) * (Math.PI / 4);
  const length = Math.hypot(dx, dy);
  return { x: o.x + Math.cos(angle) * length, y: o.y + Math.sin(angle) * length };
}

function moved(item: Item, dx: number, dy: number): Item {
  if (item.kind === "text") return { ...item, x: item.x + dx, y: item.y + dy };
  return { ...item, x1: item.x1 + dx, y1: item.y1 + dy, x2: item.x2 + dx, y2: item.y2 + dy };
}

const tiny = (item: Item) => item.kind !== "text" && Math.abs(item.x2 - item.x1) < 3 && Math.abs(item.y2 - item.y1) < 3;

/**
 * The image editor: a top bar (tools, undo and redo, the main action), the canvas, which zooms and pans,
 * and a bottom bar (zoom, the handle that drags the image out, copy and save). An annotation stays
 * editable until the image leaves; its settings float next to it.
 */
export function Editor() {
  const [base, setBase] = useState<ImageBitmap>();
  const [failed, setFailed] = useState(false);
  const [items, setItems] = useState<Item[]>([]);
  const [past, setPast] = useState<Item[][]>([]);
  const [future, setFuture] = useState<Item[][]>([]);
  const [tool, setTool] = useState<Tool>("arrow");
  const [selected, setSelected] = useState<number | null>(null);
  const [typing, setTyping] = useState<number | null>(null);
  const [zoom, setZoom] = useState(1);
  const [prefs, setPrefs] = useState(loadPrefs);
  const [status, setStatus] = useState<Key | null>(null);
  const [printed, setPrinted] = useState<string>();
  const [space, setSpace] = useState(false);
  const [active, setActive] = useState(false);
  const [maximized, setMaximized] = useState(false);

  const canvas = useRef<HTMLCanvasElement>(null);
  const view = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const zoomMenu = useRef<HTMLDivElement>(null);
  const gesture = useRef<Gesture>(undefined);
  const nextId = useRef(1);
  /** Items when the image last left the editor: closing with others asks first. */
  const clean = useRef<Item[]>([]);
  const dirty = useRef(false);
  /** The text being typed, read synchronously: the field's blur and a click both end the typing. */
  const typingRef = useRef<{ id: number; before: Item[] } | null>(null);
  /** Items before a slider of the settings started moving. */
  const sliding = useRef<Item[] | null>(null);
  /** The image point to keep under the pointer when the zoom changes. */
  const anchor = useRef<{ ix: number; iy: number; cx: number; cy: number }>(undefined);
  /** The scale of the screen the editor opened on. */
  const scale = useRef(devicePixelRatio).current;

  /** CSS pixels per image pixel. */
  const k = zoom / devicePixelRatio;
  dirty.current = JSON.stringify(items) !== JSON.stringify(clean.current);
  const one = items.find((item) => item.id === selected);

  useEffect(() => {
    (async () => {
      const [info, bytes] = await Promise.all([call("editor_info"), call("editor_image")]);
      let bitmap: ImageBitmap;
      if (info.file) bitmap = await createImageBitmap(new Blob([bytes]));
      else {
        const head = new DataView(bytes, 0, 8);
        const [width, height] = [head.getUint32(0, true), head.getUint32(4, true)];
        const pixels = new ImageData(new Uint8ClampedArray(bytes, 8, width * height * 4), width, height);
        // Taken as they are: no colour conversion, so the canvas holds the capture's own pixels.
        bitmap = await createImageBitmap(pixels, { premultiplyAlpha: "none", colorSpaceConversion: "none" });
      }
      const box = view.current!.getBoundingClientRect();
      const fit = Math.min((box.width - 2 * PAD) / bitmap.width, (box.height - 2 * PAD) / bitmap.height) * devicePixelRatio;
      // At 100 %, an image pixel is a screen pixel; a larger image opens whole.
      setZoom(clamp(Math.min(1, Math.floor(fit * 100) / 100), ZOOM.min, ZOOM.max));
      setBase(bitmap);
    })().catch((error) => {
      console.error("editor image:", error);
      setFailed(true);
    });
  }, []);

  useLayoutEffect(() => {
    const ctx = canvas.current?.getContext("2d");
    if (ctx && base) render(ctx, base, items, scale, typing ?? undefined);
  }, [base, items, typing, scale]);

  // Keeps the image point under the pointer where it was, after a zoom.
  useLayoutEffect(() => {
    const kept = anchor.current;
    if (!kept || !canvas.current) return;
    anchor.current = undefined;
    const box = canvas.current.getBoundingClientRect();
    view.current!.scrollLeft += box.left + kept.ix * k - kept.cx;
    view.current!.scrollTop += box.top + kept.iy * k - kept.cy;
  }, [zoom, k]);

  useEffect(() => {
    if (typing === null) return;
    const input = field.current!;
    input.focus();
    input.setSelectionRange(input.value.length, input.value.length);
  }, [typing]);

  useEffect(() => {
    if (!status) return;
    const timer = setTimeout(() => setStatus(null), 1500);
    return () => clearTimeout(timer);
  }, [status]);

  useEffect(() => {
    const current = getCurrentWindow();
    const offClose = current.onCloseRequested((event) => {
      if (dirty.current && !confirm(t("editor.discard"))) event.preventDefault();
    });
    const offResize = current.onResized(() => current.isMaximized().then(setMaximized));
    return () => {
      offClose.then((off) => off());
      offResize.then((off) => off());
    };
  }, []);

  const zoomTo = (next: number, at?: Point) => {
    const box = canvas.current?.getBoundingClientRect();
    const area = view.current!.getBoundingClientRect();
    const c = at ?? { x: area.left + area.width / 2, y: area.top + area.height / 2 };
    if (box) anchor.current = { ix: (c.x - box.left) / k, iy: (c.y - box.top) / k, cx: c.x, cy: c.y };
    setZoom(clamp(Math.round(next * 100) / 100, ZOOM.min, ZOOM.max));
  };
  const fitZoom = () => {
    if (!base) return;
    const area = view.current!.getBoundingClientRect();
    zoomTo(Math.min((area.width - 2 * PAD) / base.width, (area.height - 2 * PAD) / base.height) * devicePixelRatio);
  };

  // The wheel zooms around the pointer; the listener must be active to keep the page from scrolling.
  useEffect(() => {
    const area = view.current!;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      zoomTo(zoom * (event.deltaY < 0 ? 1.1 : 1 / 1.1), { x: event.clientX, y: event.clientY });
    };
    area.addEventListener("wheel", onWheel, { passive: false });
    return () => area.removeEventListener("wheel", onWheel);
  });

  const remember = (change: Partial<Prefs>) => {
    const next = { ...prefs, ...change };
    setPrefs(next);
    localStorage.setItem(PREFS, JSON.stringify(next));
  };

  /** Records a change for undo: `before` is what the items were. */
  const commit = (next: Item[], before: Item[] = items) => {
    setItems(next);
    if (JSON.stringify(next) === JSON.stringify(before)) return;
    setPast([...past, before]);
    setFuture([]);
  };
  const undo = () => {
    if (!past.length) return;
    setFuture([items, ...future]);
    setItems(past[past.length - 1]);
    setPast(past.slice(0, -1));
    setSelected(null);
  };
  const redo = () => {
    if (!future.length) return;
    setPast([...past, items]);
    setItems(future[0]);
    setFuture(future.slice(1));
    setSelected(null);
  };

  const endTyping = () => {
    const typed = typingRef.current;
    if (!typed) return;
    typingRef.current = null;
    setTyping(null);
    // A text left empty disappears.
    const next = items.filter((item) => item.id !== typed.id || (item.kind === "text" && item.text.trim() !== ""));
    if (!next.some((item) => item.id === typed.id)) setSelected(null);
    commit(next, typed.before);
  };
  const startTyping = (id: number, before: Item[]) => {
    typingRef.current = { id, before };
    setSelected(id);
    setTyping(id);
  };

  const point = (event: { clientX: number; clientY: number }): Point => {
    const box = canvas.current!.getBoundingClientRect();
    return { x: (event.clientX - box.left) / k, y: (event.clientY - box.top) / k };
  };

  const onDown = (event: PointerEvent) => {
    if (!base) return;
    const area = view.current!;
    if (event.button === 1 || (event.button === 0 && space)) {
      event.preventDefault();
      area.setPointerCapture(event.pointerId);
      gesture.current = { kind: "pan", x: event.clientX, y: event.clientY, left: area.scrollLeft, top: area.scrollTop };
      return;
    }
    if (event.button !== 0) return;
    if (typingRef.current) {
      event.preventDefault(); // the field keeps the focus until the typing ends
      endTyping();
      return;
    }
    const p = point(event);
    area.setPointerCapture(event.pointerId);
    const target = [...items].reverse().find((item) => hits(item, p, scale, REACH / k));
    if (target) {
      setSelected(target.id);
      gesture.current = { kind: "move", id: target.id, from: p, start: target, before: items, moved: false };
      return;
    }
    if (tool === "select") return setSelected(null);
    const id = nextId.current++;
    const color = prefs.color;
    if (tool === "text") {
      event.preventDefault(); // the focus goes to the new text field
      setItems([...items, { kind: "text", id, color, x: p.x, y: p.y, text: "", size: prefs.text }]);
      return startTyping(id, items);
    }
    const shape = { id, color, x1: p.x, y1: p.y, x2: p.x, y2: p.y, width: prefs[tool] };
    const item: Item = tool === "arrow" ? { kind: "arrow", ...shape } : { kind: "rect", ...shape };
    setItems([...items, item]);
    setSelected(id);
    gesture.current = { kind: "draw", id, from: p, start: item, before: items, moved: false };
  };

  const onHandle = (event: PointerEvent, item: Item, handle: Handle) => {
    event.stopPropagation();
    if (event.button !== 0) return;
    view.current!.setPointerCapture(event.pointerId);
    gesture.current = { kind: "handle", id: item.id, from: point(event), start: item, before: items, moved: false, handle };
  };

  const onMove = (event: PointerEvent) => {
    const now = gesture.current;
    if (!now) return;
    if (now.kind === "pan") {
      view.current!.scrollLeft = now.left - (event.clientX - now.x);
      view.current!.scrollTop = now.top - (event.clientY - now.y);
      return;
    }
    const p = point(event);
    let next: Item = now.start;
    if (now.kind === "move") {
      let [dx, dy] = [p.x - now.from.x, p.y - now.from.y];
      if (event.shiftKey) [dx, dy] = Math.abs(dx) > Math.abs(dy) ? [dx, 0] : [0, dy]; // one axis
      next = moved(now.start, dx, dy);
    } else if (now.start.kind !== "text") {
      const shape = now.start;
      // Drawing moves the second corner; a handle moves its own corner, the opposite one staying put.
      const [xKey, yKey]: Handle = now.handle ?? ["x2", "y2"];
      const fixed = { x: shape[xKey === "x1" ? "x2" : "x1"], y: shape[yKey === "y1" ? "y2" : "y1"] };
      const q = event.shiftKey ? held(shape.kind, fixed, p) : p;
      next = { ...shape, [xKey]: q.x, [yKey]: q.y };
    }
    now.moved = true;
    setActive(true);
    setItems(items.map((item) => (item.id === now.id ? next : item)));
  };

  const onUp = () => {
    const now = gesture.current;
    gesture.current = undefined;
    setActive(false);
    if (!now || now.kind === "pan") return;
    if (now.kind === "draw") {
      const drawn = items.find((item) => item.id === now.id);
      // A click without a drag draws nothing.
      if (!drawn || tiny(drawn)) {
        setItems(now.before);
        setSelected(null);
        return;
      }
    }
    if (now.moved) commit(items, now.before);
  };

  /** Applies a setting of the floating settings to the selected item, and makes it the tool's next one. */
  const restyle = (change: Partial<Arrow> & Partial<Rect> & Partial<Text>, record = true) => {
    if (!one) return;
    const next = items.map((item) => (item.id === one.id ? ({ ...item, ...change } as Item) : item));
    if (change.color) remember({ color: change.color });
    if (change.width) remember({ [one.kind]: change.width });
    if (change.size) remember({ text: change.size });
    if (record && !typingRef.current) commit(next);
    else setItems(next);
  };
  const slideStart = () => (sliding.current ??= items);
  const slideEnd = () => {
    if (sliding.current) commit(items, sliding.current);
    sliding.current = null;
  };

  const remove = () => {
    if (!one) return;
    commit(items.filter((item) => item.id !== one.id));
    setSelected(null);
  };

  /** Sends the flat image out; marks the annotations as kept once it left. */
  const out = async (action: EditorOutput) => {
    if (!base) return;
    const image = flatten(base, items, scale).getImageData(0, 0, base.width, base.height);
    if (action === "done") clean.current = items;
    try {
      const file = await editorOutput(action, image);
      if (action === "copy") setStatus("thumb.copied");
      if (action === "save" || action === "save_as") {
        if (!file) return; // the dialog was cancelled
        setStatus("thumb.saved");
      }
      clean.current = items;
    } catch (error) {
      console.error(`editor ${action}:`, error);
      setStatus("editor.failed");
    }
  };

  // Ctrl+P: the flat image alone, fitted to one page.
  const print = async () => {
    if (!base) return;
    const blob = await flatten(base, items, scale).canvas.convertToBlob({ type: "image/png" });
    setPrinted((previous) => {
      if (previous) URL.revokeObjectURL(previous);
      return URL.createObjectURL(blob);
    });
  };

  const choose = (next: Tool) => {
    endTyping();
    setTool(next);
    if (next !== "select") setSelected(null);
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (typingRef.current) return; // the text field takes every key
      if (event.code === "Space") {
        if ((event.target as Element).closest("input, select, button")) return;
        event.preventDefault();
        return setSpace(event.type === "keydown");
      }
      if (event.type !== "keydown") return;
      const key = event.key.toLowerCase();
      if (event.ctrlKey) {
        const zoomKey = key === "=" || key === "+" || event.code === "NumpadAdd" ? 1
          : key === "-" || event.code === "NumpadSubtract" ? -1
          : event.code === "Digit0" || event.code === "Numpad0" ? 0 : null;
        const action: Record<string, () => unknown> = {
          z: event.shiftKey ? redo : undo,
          y: redo,
          c: () => out("copy"),
          s: () => out(event.shiftKey ? "save_as" : "save"),
          p: print,
          enter: () => out("done"),
        };
        const run = zoomKey !== null ? () => zoomTo(zoomKey ? zoom + zoomKey * ZOOM.step : 1) : action[key];
        if (!run) return;
        event.preventDefault();
        run();
        return;
      }
      if ((event.target as Element).closest("input, select")) return;
      if (key === "delete" || key === "backspace") remove();
      else if (key === "escape") setSelected(null);
      else if (!event.altKey) {
        const picked = TOOLS.find((entry) => entry.key.toLowerCase() === key);
        if (picked) choose(picked.tool);
      }
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKey);
    };
  });

  const typed = items.find((item): item is Text => item.id === typing && item.kind === "text");
  const box = one && bounds(one, scale);
  const cssHeight = base ? base.height * k : 0;
  // The settings sit under the item, or above it when the image ends first.
  const below = box ? (box.y + box.h) * k + 52 < cssHeight : true;
  const cursor = gesture.current?.kind === "pan" ? "grabbing" : space ? "grab" : tool === "text" ? "text" : tool === "select" ? "default" : "crosshair";
  const capsule = "inline-flex items-center gap-0.5 rounded-full bg-gc-fill p-[3px]";
  const plain = "grid h-7 min-w-7 place-items-center rounded-full text-gc-ink-2 enabled:hover:bg-gc-fill-h enabled:hover:text-gc-ink disabled:opacity-40";
  const round = "grid size-8 place-items-center rounded-full bg-gc-fill text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink";
  const shift = t("key.shift");

  return (
    <Glass thickness="thick" className="h-full">
      <div className="gc-screen flex h-full flex-col">
        <header data-tauri-drag-region className="flex items-center gap-2 border-b border-gc-line px-[11px] py-[9px]">
          <div className={capsule}>
            {TOOLS.map((entry) => (
              <button
                key={entry.tool}
                aria-pressed={tool === entry.tool}
                aria-label={t(entry.label)}
                title={`${t(entry.label)} · ${entry.key}`}
                onClick={() => choose(entry.tool)}
                className={tool === entry.tool ? "grid h-7 min-w-7 place-items-center rounded-full bg-gc-primary text-white" : plain}
              >
                {entry.icon}
              </button>
            ))}
          </div>
          <div className={capsule}>
            <button aria-label={t("editor.undo")} title={`${t("editor.undo")} · Ctrl Z`} disabled={!past.length} onClick={undo} className={plain}>
              {icons.undo}
            </button>
            <button aria-label={t("editor.redo")} title={`${t("editor.redo")} · Ctrl ${shift} Z`} disabled={!future.length} onClick={redo} className={plain}>
              {icons.redo}
            </button>
          </div>
          <span data-tauri-drag-region className="flex-1 self-stretch" />
          <button
            title={`Ctrl ${shift} S`}
            disabled={!base}
            onClick={() => out("save_as")}
            className="h-7 rounded-full bg-gc-fill px-3 text-[13px] font-[550] text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line)] enabled:hover:bg-gc-fill-h disabled:opacity-40"
          >
            {t("menu.saveAs")}
          </button>
          <button
            title={`Ctrl ${t("key.enter")}`}
            disabled={!base}
            onClick={() => out("done")}
            className="h-7 rounded-full bg-gc-primary px-3 text-[13px] font-[550] text-white shadow-[0_2px_6px_-1px_rgba(4,24,85,.28),inset_0_6px_14px_0_var(--gc-glow)] enabled:hover:bg-(--gc-primary-h) disabled:opacity-40"
          >
            {t("editor.done")}
          </button>
          <span className="mx-1 h-[18px] w-px bg-gc-line" />
          <button aria-label={t("editor.minimize")} onClick={() => getCurrentWindow().minimize()} className={plain}>
            {icons.minimize}
          </button>
          <button aria-label={t("editor.maximize")} aria-pressed={maximized} onClick={() => getCurrentWindow().toggleMaximize()} className={plain}>
            {icons.maximize}
          </button>
          <button aria-label={t("window.close")} onClick={() => getCurrentWindow().close()} className={plain}>
            {icons.quit}
          </button>
        </header>

        <div
          ref={view}
          className="relative min-h-0 flex-1 overflow-hidden bg-black/20"
          style={{ cursor }}
          onPointerDown={onDown}
          onPointerMove={onMove}
          onPointerUp={onUp}
          onPointerCancel={onUp}
          onDoubleClick={(event) => {
            const p = point(event);
            const text = [...items].reverse().find((item) => item.kind === "text" && hits(item, p, scale, REACH / k));
            if (text) startTyping(text.id, items);
          }}
        >
          {failed && <p className="grid h-full place-items-center text-[14px] text-gc-muted">{t("editor.unreadable")}</p>}
          {base && (
            <div className="grid min-h-full w-max min-w-full place-items-center p-7">
              <div className="relative shadow-[0_10px_30px_rgba(0,0,0,.25)]" style={{ width: base.width * k, height: cssHeight }}>
                <canvas ref={canvas} width={base.width} height={base.height} className="block size-full" />
                {one && one.kind === "text" && typing === null && (
                  <div
                    className="pointer-events-none absolute outline outline-1 outline-(--gc-primary-h)"
                    style={{ left: box!.x * k - 3, top: box!.y * k - 3, width: box!.w * k + 6, height: box!.h * k + 6 }}
                  />
                )}
                {one && !active && typing === null &&
                  handlesOf(one).map((handle) => (
                    <span
                      key={handle.join()}
                      onPointerDown={(event) => onHandle(event, one, handle)}
                      className="absolute size-2.5 -translate-1/2 cursor-move rounded-full bg-white shadow-[0_0_0_2px_var(--gc-primary-h)]"
                      style={{ left: one.kind !== "text" ? one[handle[0]] * k : 0, top: one.kind !== "text" ? one[handle[1]] * k : 0 }}
                    />
                  ))}
                {typed && (
                  <textarea
                    ref={field}
                    value={typed.text}
                    rows={1}
                    spellCheck={false}
                    onPointerDown={(event) => event.stopPropagation()}
                    onChange={(event) => setItems(items.map((item) => (item.id === typed.id ? { ...typed, text: event.target.value } : item)))}
                    onKeyDown={(event) => {
                      event.stopPropagation();
                      if (event.key === "Escape" || (event.key === "Enter" && event.ctrlKey)) {
                        event.preventDefault();
                        endTyping();
                      }
                    }}
                    onBlur={endTyping}
                    className="absolute resize-none overflow-hidden border-0 bg-transparent p-0 whitespace-pre outline outline-1 outline-(--gc-primary-h) [field-sizing:content]"
                    style={{
                      left: typed.x * k,
                      top: typed.y * k,
                      minWidth: typed.size * scale * k,
                      color: typed.color,
                      font: font(typed.size * scale * k),
                      lineHeight: LINE,
                      caretColor: typed.color,
                    }}
                  />
                )}
                {one && box && !active && (
                  <div
                    data-ui
                    onPointerDown={(event) => {
                      event.stopPropagation();
                      // Buttons leave the focus where it is, so a text keeps being typed.
                      if ((event.target as Element).closest("button")) event.preventDefault();
                    }}
                    className="absolute z-10 flex -translate-x-1/2 items-center gap-1 rounded-full bg-(--gc-glass) p-1 shadow-[var(--gc-sh-panel),var(--gc-edge)] backdrop-blur-[28px] backdrop-saturate-[1.8]"
                    style={{
                      left: (box.x + box.w / 2) * k,
                      top: below ? (box.y + box.h) * k + 10 : box.y * k - 10,
                      transform: below ? undefined : "translateY(-100%)",
                      cursor: "default",
                    }}
                  >
                    {COLORS.map((color) => (
                      <button
                        key={color}
                        aria-label={`${t("editor.color")} ${color}`}
                        aria-pressed={one.color === color}
                        onClick={() => restyle({ color })}
                        className={`size-[18px] rounded-full shadow-[inset_0_0_0_1px_rgba(255,255,255,.35)] ${one.color === color ? "outline-2 outline-offset-2 outline-white" : ""}`}
                        style={{ background: color }}
                      />
                    ))}
                    <span className="mx-1 h-[18px] w-px bg-gc-line" />
                    {one.kind === "text" ? (
                      <select
                        aria-label={t("editor.size")}
                        value={one.size}
                        onChange={(event) => restyle({ size: Number(event.target.value) })}
                        className="h-7 rounded-lg bg-gc-fill px-1.5 font-mono text-[12px] text-gc-ink"
                      >
                        {SIZES.map((size) => (
                          <option key={size} value={size}>
                            {size}
                          </option>
                        ))}
                      </select>
                    ) : (
                      <label className="flex items-center gap-1.5 pr-1">
                        <input
                          type="range"
                          min={1}
                          max={20}
                          aria-label={t("editor.thickness")}
                          value={one.width}
                          onPointerDown={slideStart}
                          onKeyDown={slideStart}
                          onChange={(event) => restyle({ width: Number(event.target.value) }, false)}
                          onPointerUp={slideEnd}
                          onKeyUp={slideEnd}
                          className="w-20 accent-(--gc-primary-h)"
                        />
                        <output className="w-5 font-mono text-[12px] text-gc-ink-2 tabular-nums">{one.width}</output>
                      </label>
                    )}
                    <span className="mx-1 h-[18px] w-px bg-gc-line" />
                    <button aria-label={t("editor.delete")} title={`${t("editor.delete")} · ${t("key.delete")}`} onClick={remove} className={plain}>
                      {icons.trash}
                    </button>
                  </div>
                )}
              </div>
            </div>
          )}
        </div>

        <footer className="grid grid-cols-[1fr_auto_1fr] items-center gap-2 border-t border-gc-line px-[11px] py-[9px]">
          <div>
            <button
              popoverTarget="zoom"
              aria-label={t("editor.zoom")}
              style={{ anchorName: "--zoom" } as CSSProperties}
              className="h-7 rounded-lg bg-gc-fill px-2.5 font-mono text-[12px] font-medium text-gc-ink tabular-nums shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"
            >
              {Math.round(zoom * 100)} %
            </button>
            <div
              ref={zoomMenu}
              id="zoom"
              popover="auto"
              role="menu"
              // Opens above the zoom button: a popover sits in the middle of the window unless anchored.
              style={{ positionAnchor: "--zoom", inset: "auto", bottom: "anchor(top)", left: "anchor(left)", margin: "0 0 6px" } as CSSProperties}
              className="w-[200px] rounded-xl bg-(--gc-glass) p-[5px] text-gc-ink shadow-[var(--gc-sh-panel),var(--gc-edge)] backdrop-blur-[28px]"
            >
              {(
                [
                { label: t("editor.zoomIn"), keys: "Ctrl +", run: () => zoomTo(zoom + ZOOM.step) },
                { label: t("editor.zoomOut"), keys: "Ctrl -", run: () => zoomTo(zoom - ZOOM.step) },
                { label: t("editor.fit"), run: fitZoom },
                ...ZOOM.levels.map((level) => ({ label: `${level * 100} %`, keys: level === 1 ? "Ctrl 0" : undefined, run: () => zoomTo(level) })),
                ] as { label: string; keys?: string; run: () => void }[]
              ).map((entry) => (
                <button
                  key={entry.label}
                  role="menuitem"
                  onClick={() => {
                    entry.run();
                    zoomMenu.current?.hidePopover();
                  }}
                  className="flex h-7 w-full items-center rounded-[7px] px-[9px] text-left hover:bg-gc-primary hover:text-white focus-visible:bg-gc-primary focus-visible:text-white"
                >
                  {entry.label}
                  {entry.keys && <span className="ml-auto text-[12px] text-gc-muted">{entry.keys}</span>}
                </button>
              ))}
            </div>
          </div>
          <button
            title={t("editor.dragHint")}
            disabled={!base}
            onPointerDown={(event) => event.button === 0 && out("drag")}
            className="inline-flex h-7 cursor-grab items-center gap-2 rounded-full bg-gc-fill px-3 text-[12px] font-[550] text-gc-ink-2 hover:bg-gc-fill-h"
          >
            {icons.grip}
            {t("editor.drag")}
          </button>
          <div className="flex items-center justify-end gap-1.5">
            {status && (
              <span role="status" className={`mr-1 text-[12.5px] ${status === "editor.failed" ? "text-gc-record" : "text-gc-muted"}`}>
                {t(status)}
              </span>
            )}
            <button aria-label={t("thumb.copy")} title={`${t("thumb.copy")} · Ctrl C`} disabled={!base} onClick={() => out("copy")} className={round}>
              {icons.copy}
            </button>
            <button aria-label={t("thumb.save")} title={`${t("thumb.save")} · Ctrl S`} disabled={!base} onClick={() => out("save")} className={round}>
              {icons.save}
            </button>
          </div>
        </footer>
      </div>
      {printed && <img src={printed} alt="" className="gc-print" onLoad={() => window.print()} />}
    </Glass>
  );
}
