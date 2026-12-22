import { getCurrentWindow } from "@tauri-apps/api/window";
import { type CSSProperties, type DragEvent, type PointerEvent, type ReactNode, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { type EditorOutput, type ImageAction, type NoteChange, call, editorFeedback, editorOutput, editorProject, editorSensitive, editorWords, on as onEvent } from "../commands";
import { GLASS, Glass, anchoredBelow } from "../components/Glass";
import { WindowButtons, icons } from "../components/icon";
import {
  ALIGNS,
  ARROW_STYLES,
  type Align,
  type Box,
  COLORED,
  FONTS,
  type HandleKey,
  type Item,
  type Kind,
  LINE,
  MASK_MODES,
  type Point,
  SETTINGS,
  STEPS,
  type Scene,
  type Settings,
  SPOT_SHAPES,
  type Stack,
  TEXT_STYLES,
  type Words,
  highlightBand,
  bounds,
  notesOf,
  centre,
  clamp,
  dragged,
  drawn,
  flatten,
  font,
  fontOf,
  frame,
  handlesOf,
  hits,
  inside,
  isMono,
  isPoint,
  make,
  moved,
  passage,
  type Run,
  everything,
  runs,
  bands,
  textOf,
  unmasked,
  render,
  restacked,
  setSmoothPencil,
  shadowable,
  textLayout,
  tiny,
} from "../editor/annotations";
import { BeforeAfter } from "../editor/BeforeAfter";
import { ColorPicker, FIXED, MINE, RECENT, rgbOf } from "../editor/ColorPicker";
import { EmojiPicker } from "../editor/EmojiPicker";
import { decode, encode } from "../editor/project";
import { ResizeDialog } from "../editor/ResizeDialog";
import { DEFAULT_ID, type Style, balanced, layout, loadSaved, paintFront, paintUnder, pictureOf, presetStyle } from "../editor/style";
import { StylePanel } from "../editor/StylePanel";
import {
  type Band,
  MIN,
  type Reshaped,
  type Side,
  borderColor,
  cropped,
  cssColor,
  cutOut,
  edgeLines,
  flipped,
  joined,
  middleBand,
  reframed,
  resized,
  sideOf,
  spanned,
  turnedLeft,
} from "../editor/transform";
import { aligned, guideLines, measureEnd, snappedHandle, snapTo } from "../editor/guides";
import { rawBitmap, rawPixels } from "../files";
import { useAfter } from "../hooks";
import { type Key, t } from "../i18n";
import { appSettings } from "../settings";
import { Seg } from "./Preferences";

/** `textsel` selects the words the OCR reads, to copy them: nothing of it goes out with the image. */
export type Tool = Kind | "select" | "eraser" | "crop" | "cut" | "background" | "textsel";
type Gesture =
  | { kind: "pan"; x: number; y: number; left: number; top: number }
  | { kind: "marquee"; from: Point; add: boolean; base: number[] }
  | { kind: "draw"; id: number; from: Point; start: Item; before: Item[]; moved: boolean }
  /** The highlighter: on text from the press, the words up to the pointer; elsewhere a straight band. */
  | { kind: "highlight"; from: Point; start: Item; before: Item[]; ids: number[]; text: boolean }
  | { kind: "move"; ids: number[]; from: Point; starts: Item[]; before: Item[]; moved: boolean; copy: boolean }
  | { kind: "handle"; id: number; key: HandleKey; from: Point; start: Item; before: Item[]; moved: boolean }
  | { kind: "crop"; key: string; from: Point; start: Box }
  | { kind: "band"; key: "move" | "a" | "b" | "new"; from: Point; start: Band }
  | { kind: "words"; from: Point };
/** One state of the undo history: the annotations and the image under them; the look too, for a revert to the original. */
type Step = { items: Item[]; scene: Scene; look?: Style | null; presetId?: string };

/** The pixels of earlier images the undo history keeps, the image shown left out: each crop, cut, turn or
 * resize keeps a whole copy, and a few turns of a long scrolling capture would fill the page's memory. */
// ponytail: counts the ImageData only; the base canvas of each image about doubles it.
const KEPT_PIXELS = 256 * 1024 * 1024;

/** `past` without its oldest images, and the steps drawn on them, while the others weigh more than KEPT_PIXELS. */
function bounded(past: Step[], shown: Scene): Step[] {
  const weight = (steps: Step[]) =>
    [...new Set(steps.map((step) => step.scene))].reduce((sum, scene) => sum + (scene === shown ? 0 : scene.pixels.data.byteLength), 0);
  let kept = past;
  while (kept.length && weight(kept) > KEPT_PIXELS) {
    const next = kept.findIndex((step) => step.scene !== kept[0].scene);
    // Even a single oversized image must be recoverable after a revert or reshape.
    if (next < 0) return kept.slice(-1);
    kept = kept.slice(next);
  }
  return kept;
}

/** The 25 tools; `keyOf` gives each one's letter (`editorKeys`, Preferences › Shortcuts; factory ones in `settings.rs`). */
export const TOOLS: { tool: Tool; label: Key; icon: ReactNode }[] = [
  { tool: "select", label: "editor.select", icon: icons.select },
  { tool: "rect", label: "editor.rect", icon: icons.rect },
  { tool: "rectf", label: "editor.rectf", icon: icons.rectf },
  { tool: "ell", label: "editor.ell", icon: icons.ell },
  { tool: "ellf", label: "editor.ellf", icon: icons.ellf },
  { tool: "line", label: "editor.line", icon: icons.line },
  { tool: "path", label: "editor.path", icon: icons.path },
  { tool: "arrow", label: "editor.arrow", icon: icons.arrow },
  { tool: "measure", label: "editor.measure", icon: icons.measure },
  { tool: "text", label: "editor.text", icon: icons.text },
  { tool: "bubble", label: "editor.bubble", icon: icons.bubble },
  { tool: "count", label: "editor.count", icon: icons.count },
  { tool: "emoji", label: "editor.emoji", icon: icons.emoji },
  { tool: "pencil", label: "editor.pencil", icon: icons.pencil },
  { tool: "hl", label: "editor.hl", icon: icons.hl },
  { tool: "textsel", label: "editor.textSelect", icon: icons.ocr },
  { tool: "eraser", label: "editor.eraser", icon: icons.eraser },
  { tool: "mask", label: "editor.mask", icon: icons.mask },
  { tool: "spot", label: "editor.spot", icon: icons.spot },
  { tool: "zoom", label: "editor.loupe", icon: icons.loupe },
  { tool: "note", label: "editor.note", icon: icons.note },
  { tool: "crop", label: "editor.crop", icon: icons.crop },
  { tool: "cut", label: "editor.cut", icon: icons.cut },
  { tool: "image", label: "editor.image", icon: icons.image },
  { tool: "background", label: "editor.background", icon: icons.background },
];
const entryOf = (tool: Tool) => TOOLS.find((entry) => entry.tool === tool)!;
/** The letter that picks `tool`. */
export const keyOf = (tool: Tool) => appSettings().editorKeys[tool];
/** Tools that share one button, which shows the last one chosen. */
export const FAMILIES = { shapes: ["rect", "rectf", "ell", "ellf", "path"], lines: ["arrow", "line", "measure"] } satisfies Record<string, Tool[]>;
export type Family = keyof typeof FAMILIES;
const familyOf = (tool: Tool) => (Object.keys(FAMILIES) as Family[]).find((family) => (FAMILIES[family] as Tool[]).includes(tool));
export const PINS = 4;
const TEXT_SIZES = [8, 10, 12, 14, 16, 18, 24, 32, 48, 64, 72];
/** Zoom bounds, the menu's fixed levels, and the step of the keys and of the menu. */
const ZOOM = { min: 0.25, max: 4, step: 0.1, levels: [0.5, 0.75, 1, 1.25, 1.5, 1.75, 2] };
/** Room around the image inside the canvas area, in CSS pixels; wider while cropping, to reach past the image. */
const PAD = 28;
const TRIM_PAD = 64;
/** The crop proportions, width by height; "free" keeps none. */
const RATIOS = ["free", "1:1", "4:3", "3:2", "16:9"] as const;
type Ratio = (typeof RATIOS)[number];
/** How close to a line of the image a crop edge snaps, in CSS pixels. */
const MAGNET = 8;
/** The crop handles, and where each sits on the box. */
const CROP_HANDLES: [string, number, number][] = [
  ["nw", 0, 0], ["n", 0.5, 0], ["ne", 1, 0], ["e", 1, 0.5], ["se", 1, 1], ["s", 0.5, 1], ["sw", 0, 1], ["w", 0, 0.5],
];
/** A transparent area, and the thirds drawn over the crop box. */
const CHECKER = "repeating-conic-gradient(#c8c8cc 0 25%, #ffffff 0 50%) 0 0 / 16px 16px";
const THIRDS = [33.333, 66.667]
  .flatMap((at) => [`linear-gradient(#fff6, #fff6) ${at}% 0 / 1px 100% no-repeat`, `linear-gradient(#fff6, #fff6) 0 ${at}% / 100% 1px no-repeat`])
  .join(", ");
/** How far from an annotation a click still takes it, in CSS pixels. */
const REACH = 6;
/** How close to a path's first point a click closes it, in CSS pixels. */
const SNAP = 10;

/** The colour shared by all tools, each tool's last settings, the toolbar's choices and the user's colours, kept between
 * sessions. The preferences window changes some of them too: an open editor follows. */
export type Prefs = {
  color: string;
  tools: Partial<Record<Kind, Settings>>;
  families: Record<Family, Tool>;
  pins: Tool[];
  mine: string[];
  recent: string[];
  emojis: string[];
  /** Crop edges snap to the image's lines; Alt does the other. */
  magnet: boolean;
  /** What fills a crop past the image: the colour found on its border, or nothing. */
  fill: "color" | "none";
  /** The pencil's strokes are smoothed. */
  smooth: boolean;
  /** The background panel opens again if it was open when the last editor closed (`panelOpen`). */
  reopenPanel: boolean;
  panelOpen: boolean;
};
export const PREFS = "keenshot.editor";
// Copied annotations, notes' text included, were kept here before they moved to the core's memory: none left behind.
localStorage.removeItem("keenshot.annotations");
export function loadPrefs(): Prefs {
  return {
    color: "#ff4f8b",
    tools: {},
    families: { shapes: "rect", lines: "arrow" },
    pins: [],
    mine: [],
    recent: [],
    emojis: [],
    magnet: true,
    fill: "color",
    smooth: true,
    reopenPanel: false,
    panelOpen: false,
    ...JSON.parse(localStorage.getItem(PREFS) ?? "{}"),
  };
}

const isKind = (tool: Tool): tool is Kind => !["select", "textsel", "eraser", "crop", "cut", "background"].includes(tool);
/** The marks of a text, the look of their button and their key with Ctrl while typing. */
const MARKS: { field: "bold" | "italic" | "underline" | "strike"; look: CSSProperties; keys?: string }[] = [
  { field: "bold", look: { fontWeight: 700 }, keys: "B" },
  { field: "italic", look: { fontStyle: "italic", fontFamily: "Georgia, serif" }, keys: "I" },
  { field: "underline", look: { textDecorationLine: "underline" }, keys: "U" },
  { field: "strike", look: { textDecorationLine: "line-through" } },
];
const MARK_KEYS: Record<string, (typeof MARKS)[number]["field"]> = { b: "bold", i: "italic", u: "underline" };

/** `items` with what an agent's reply, or a mark, changed in its notes: their state, the reply, the capture after. */
const withChanges = (items: Item[], changes: NoteChange[]) => {
  const by = new Map(changes.map((change) => [change.id, change]));
  return items.map((item) => {
    const change = item.kind === "note" ? by.get(item.id) : undefined;
    return change ? { ...item, state: change.state, reply: change.reply, after: change.after, afterArea: change.after_area } : item;
  });
};
const toggled = (list: number[], id: number) => (list.includes(id) ? list.filter((other) => other !== id) : [...list, id]);
const hexOf = (pixels: ImageData, x: number, y: number) => {
  if (x < 0 || y < 0 || x >= pixels.width || y >= pixels.height) return "#000000";
  const i = (y * pixels.width + x) * 4;
  return `#${[0, 1, 2].map((ch) => pixels.data[i + ch].toString(16).padStart(2, "0")).join("")}`.toUpperCase();
};

/**
 * The image editor: a top bar (image tools, annotation tools, undo and redo, the colour, the main action),
 * the canvas, which zooms and pans, and a bottom bar (zoom, the handle that drags the image out, copy and save).
 * An annotation stays editable until the image leaves; its settings float next to it.
 */
export function Editor() {
  const [scene, setScene] = useState<Scene>();
  const [failed, setFailed] = useState(false);
  /** No image: the empty editor, and whether a file is dragged over it. */
  const [empty, setEmpty] = useState(false);
  const [hovered, setHovered] = useState(false);
  const [items, setItems] = useState<Item[]>([]);
  const [past, setPast] = useState<Step[]>([]);
  const [future, setFuture] = useState<Step[]>([]);
  const [tool, setTool] = useState<Tool>("arrow");
  const [selection, setSelection] = useState<number[]>([]);
  const [typing, setTyping] = useState<number | null>(null);
  const [zoom, setZoom] = useState(1);
  const [prefs, setPrefs] = useState(loadPrefs);
  const [status, setStatus] = useState<{ text: string; error?: boolean } | null>(null);
  /** The words of the image and their text, read once the highlighter or the text selection is picked: what the
   * highlighter snaps to and the selection takes. Empty while they are read. */
  const words = useRef<{ pixels: ImageData; words: Words; texts: string[][] } | null>(null);
  /** The words the text selection holds, line by line. */
  const [taken, setTaken] = useState<{ runs: Run[]; pixels: ImageData; maskKey: string } | null>(null);
  /** Logs what failed and says so in the status line. */
  const fail = (what: string, key: Key = "editor.failed") => (error: unknown) => {
    console.error(`editor ${what}:`, error);
    setStatus({ text: t(key), error: true });
  };
  useEffect(() => {
    if ((tool !== "hl" && tool !== "textsel") || !scene || words.current?.pixels === scene.pixels) return;
    // A crop, a cut, a turn or a resize gives other pixels: they are read again.
    const pixels = scene.pixels;
    words.current = { pixels, words: [], texts: [] };
    editorWords(pixels)
      .then((read) => void (words.current?.pixels === pixels && (words.current = { pixels, ...read })))
      .catch((error) => (error === "no OCR language" ? setStatus({ text: t("toast.noOcrLanguage") }) : console.error("editor words:", error)));
  }, [tool, scene]);
  /** The words the text selection may take: none a mask touches, so what the user hid is never copied. A mask that
   * comes or goes changes the words, so it lets go of what was taken. */
  const masks = items.filter((item) => item.kind === "mask");
  const maskKey = JSON.stringify(masks);
  const chosenText = taken && taken.pixels === scene?.pixels && taken.maskKey === maskKey ? taken.runs : null;
  if (taken && !chosenText) setTaken(null);
  const setChosenText = (runs: Run[] | null) => setTaken(runs?.length && scene ? { runs, pixels: scene.pixels, maskKey } : null);
  const readable = () =>
    unmasked(words.current?.words ?? [], words.current?.texts ?? [], masks.map((item) => bounds(item, scale)));
  const [printed, setPrinted] = useState<string>();
  const [space, setSpace] = useState(false);
  const [active, setActive] = useState(false);
  const [maximized, setMaximized] = useState(false);
  const [marquee, setMarquee] = useState<Box | null>(null);
  /** The eraser: the annotation under the pointer, and those Shift-clicked to go together. */
  const [hover, setHover] = useState<number | null>(null);
  const [marked, setMarked] = useState<number[]>([]);
  /** The colour picker: on, and the pixel it aims at, of the image or, `shown`, of the canvas as shown (tilted). */
  const [pipette, setPipette] = useState(false);
  const [aim, setAimState] = useState<{ cx: number; cy: number; x: number; y: number; hex: string; shown?: boolean } | null>(null);
  /** The aimed pixel as of the last pointer move, for a Tab pressed before the next render. */
  const aimRef = useRef(aim);
  const setAim = (next: typeof aim) => {
    aimRef.current = next;
    setAimState(next);
  };
  const [snap, setSnap] = useState(false);
  /** Cropping: the box kept, in image pixels, which may reach past the image; its proportions. Cutting: the strip taken out. */
  const [crop, setCrop] = useState<Box | null>(null);
  const [ratio, setRatio] = useState<Ratio>("free");
  const [portrait, setPortrait] = useState(false);
  const [band, setBand] = useState<Band | null>(null);
  /** The look around the capture, `null` for none; the background panel, open or not; the image of a wallpaper or picture background. */
  const [look, setLook] = useState<Style | null>(null);
  // Shared presets seed a new editor. Its selection survives closing the panel and changes in other windows.
  const [presetId, setPresetId] = useState(() => loadSaved().last);
  const [panel, setPanel] = useState(() => prefs.reopenPanel && prefs.panelOpen);
  const [picture, setPicture] = useState<ImageBitmap | null>(null);
  /** The side an image being dragged over the canvas would join; the lines a moved image lines up with. */
  const [dropSide, setDropSide] = useState<Side | null>(null);
  const [guides, setGuides] = useState<{ xs: number[]; ys: number[] } | null>(null);

  const canvas = useRef<HTMLCanvasElement>(null);
  /** The capture's place on the canvas: the annotations, their handles and the pointer use its coordinates. */
  const stage = useRef<HTMLDivElement>(null);
  /** The annotated capture, drawn there first when a look surrounds it. */
  const layer = useRef<OffscreenCanvasRenderingContext2D>(undefined);
  /** What `layer` was last painted from, and the version that names its pixels for `paintFront`. */
  const layerFrom = useRef<{ inputs: unknown[]; version: object }>({ inputs: [], version: {} });
  const view = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLTextAreaElement>(null);
  const emojiMenu = useRef<HTMLDivElement>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const loupe = useRef<HTMLCanvasElement>(null);
  const gesture = useRef<Gesture>(undefined);
  const nextId = useRef(1);
  const pictures = useRef(new Map<number, ImageBitmap>());
  /** The last picture key given: a key let go is never given again, so a copied annotation never finds another picture. */
  const lastSrc = useRef(0);
  /** The pictures of the annotations this editor copied last: a paste may still need them. */
  const copiedSrcs = useRef(new Set<number>());
  /** Saves in progress that read the pictures. */
  const saving = useRef(0);
  /** The last action that succeeded, offered again but never run by itself, and whether the window then closes. */
  const [last, setLast] = useState<ImageAction>(appSettings().imageAction);
  const [closes, setCloses] = useState(appSettings().imageClose);
  /** The feedback folder the project's notes went to, kept from the project it opened. */
  const feedback = useRef(0);
  /** How many agents wait for feedback: the main button of the notes then sends to them. */
  const [agents, setAgents] = useState(0);
  /** Which notes the panel lists. */
  const [noteFilter, setNoteFilter] = useState<"open" | "done" | "all">("all");
  /** Items and image when the image last left the editor: closing with others asks first. */
  const clean = useRef<{ items: Item[]; base?: Scene["base"]; look?: Style | null }>({ items: [] });
  /** Whether closing would lose changes: worked out only when asked, not at every render. */
  const dirty = useRef<() => boolean>(() => false);
  const screen = useRef<HTMLDivElement>(null);
  /** The text being typed, read synchronously: the field's blur and a click both end the typing. */
  const typingRef = useRef<{ id: number; before: Item[] } | null>(null);
  /** What the files last said of each sent note (the agent's reply, the user's mark), by note id: a state put back by
   * an undo, a redo, or the end of a gesture started before a reply keeps it. */
  const answered = useRef(new Map<number, NoteChange>());
  const current = (list: Item[]) => (answered.current.size ? withChanges(list, [...answered.current.values()]) : list);
  /** The path being drawn point by point; its last point follows the pointer. */
  const draft = useRef<{ id: number; before: Item[] } | null>(null);
  /** Items before a slider of the settings started moving. */
  const sliding = useRef<Item[] | null>(null);
  /** A search for sensitive values is under way. */
  const seeking = useRef(false);
  /** The image point to keep under the pointer when the zoom changes. */
  const anchor = useRef<{ ix: number; iy: number; cx: number; cy: number }>(undefined);
  /** The scale of the screen the editor opened on, or the one a project was drawn at. */
  const scaleRef = useRef(devicePixelRatio);
  const scale = scaleRef.current;
  /** The scale of the capture's screen, which sizes the look as it is on the capture; this screen's when unknown. */
  const [lookScale, setLookScale] = useState(scale);
  const resizeMenu = useRef<HTMLDivElement>(null);
  /** The image the editor opened, which a revert to the original puts back. */
  const original = useRef<Scene>(undefined);

  const base = scene?.base;
  const trimming = tool === "crop" || tool === "cut";
  const pad = trimming ? TRIM_PAD : PAD;
  const ratioOf = (pick: Ratio) => {
    if (pick === "free") return null;
    const [w, h] = pick.split(":").map(Number);
    return portrait ? h / w : w / h;
  };
  const kept = ratioOf(ratio);
  // The lines a crop edge or a measure's end snaps to and the colour a crop past the image takes, read once per image.
  const snapsToLines = trimming || tool === "measure" || items.some((item) => item.kind === "measure");
  const lines = useMemo(() => (snapsToLines && scene ? edgeLines(scene.pixels) : null), [snapsToLines, scene]);
  const found = useMemo(() => (scene ? borderColor(scene.pixels) : 0), [scene]);
  /** CSS pixels per image pixel. */
  const k = zoom / devicePixelRatio;
  // The look: where everything goes, and what lies under the capture, drawn once per change of the look.
  const trimBox = look?.balance && scene ? balanced(scene.pixels) : undefined;
  const at = useMemo(() => (look && base ? layout(base.width, base.height, look, lookScale, trimBox) : null), [look, base, lookScale, trimBox]);
  // A saved look can also stop fitting after a resize. Keep it in the project for when it fits again.
  useEffect(() => {
    if (base && look && !at) setStatus({ text: t("editor.lookTooLarge"), error: true });
  }, [base, look, at]);
  /** The look shows, except while cropping or cutting: those change the capture alone. */
  const dressed = trimming ? null : at;
  // One annotates flat: the tilt shows while the background panel is open, and every image that leaves has it.
  const tilted = !!dressed && panel && !!look && look.tilt !== "none";
  const shownLook = useMemo(() => (look && look.tilt !== "none" && !tilted ? { ...look, tilt: "none" as const } : look), [look, tilted]);
  const insetColor = look?.insetColor ?? cssColor(found);
  const underOf = (style: Style, around: NonNullable<typeof at>) => {
    const ctx = new OffscreenCanvas(around.w, around.h).getContext("2d")!;
    paintUnder(ctx, around, style, lookScale, insetColor, picture);
    return ctx.canvas;
  };
  const backdrop = useMemo(() => (at && shownLook ? underOf(shownLook, at) : null), [at, shownLook, lookScale, found, picture]); // what `underOf` reads
  const [outerW, outerH] = dressed ? [dressed.w, dressed.h] : base ? [base.width, base.height] : [0, 0];
  const [ox, oy] = dressed ? [dressed.content.x - dressed.trim.x, dressed.content.y - dressed.trim.y] : [0, 0];
  dirty.current = () =>
    JSON.stringify(items) !== JSON.stringify(clean.current.items) ||
    (!!clean.current.base && base !== clean.current.base) ||
    JSON.stringify(look) !== JSON.stringify(clean.current.look ?? null);
  const chosen = items.filter((item) => selection.includes(item.id));
  const one = chosen.length === 1 ? chosen[0] : undefined;

  useEffect(() => {
    (async () => {
      const info = await call("editor_info");
      if (info.empty) return setEmpty(true);
      const bytes = await call("editor_image");
      let bitmap: ImageBitmap;
      // A project: its image, its annotations and its look, as they were saved.
      const project = info.project ? await decode(bytes) : null;
      if (project) {
        bitmap = project.image;
        scaleRef.current = project.scale;
        for (const [src, picture] of project.pictures) pictures.current.set(src, picture);
        feedback.current = project.feedback;
        // What the agent answered since, read from the feedback while it is kept.
        const changes = project.feedback ? await call("editor_feedback_state", { feedback: project.feedback }).catch(() => null) : null;
        if (changes) {
          project.items = withChanges(project.items, changes);
          for (const change of changes) answered.current.set(change.id, change);
        }
        nextId.current = Math.max(0, ...project.items.map((item) => item.id)) + 1;
        setItems(project.items);
      } else if (info.file) bitmap = await createImageBitmap(new Blob([bytes]));
      else bitmap = await rawBitmap(rawPixels(bytes));
      const reader = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d", { willReadFrequently: true })!;
      reader.drawImage(bitmap, 0, 0);
      const pixels = reader.getImageData(0, 0, bitmap.width, bitmap.height);
      // The look the capture already wore, or the one of the preset that dresses every capture.
      const worn: Style | null = project ? project.look : info.style ? JSON.parse(info.style) : info.preset ? presetStyle(info.preset) : null;
      const wornScale = project?.lookScale ?? info.scale ?? scaleRef.current;
      const outer = (worn && layout(bitmap.width, bitmap.height, worn, wornScale, worn.balance ? balanced(pixels) : undefined)) ?? { w: bitmap.width, h: bitmap.height };
      const box = view.current!.getBoundingClientRect();
      const fit = Math.min((box.width - 2 * PAD) / outer.w, (box.height - 2 * PAD) / outer.h) * devicePixelRatio;
      // At 100 %, an image pixel is a screen pixel; a larger image opens whole.
      setZoom(clamp(Math.min(1, Math.floor(fit * 100) / 100), ZOOM.min, ZOOM.max));
      clean.current = { items: project?.items ?? [], base: bitmap, look: worn };
      setLook(worn);
      if (worn) setPresetId(info.preset ?? DEFAULT_ID);
      setLookScale(wornScale);
      original.current = { base: bitmap, pixels, scale: scaleRef.current, pictures: pictures.current };
      setScene(original.current);
    })().catch((error) => {
      console.error("editor image:", error);
      setFailed(true);
    });
  }, []);

  /** Draws the canvas: the annotated capture, inside its look (`worn`, over `under`) when it has one. */
  const draw = (ctx: CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D, shown: Scene, typed?: number, around = dressed, worn = shownLook, under = backdrop) => {
    if (!around || !under || !worn) return render(ctx, shown, items, typed);
    const { width, height } = shown.base;
    // Painted again only when what it shows changed: a tilted look then keeps its front from one draw to the next.
    const inputs = [shown, items, typed, prefs.smooth];
    if (layer.current?.canvas.width !== width || layer.current.canvas.height !== height || inputs.some((input, i) => input !== layerFrom.current.inputs[i])) {
      if (layer.current?.canvas.width !== width || layer.current.canvas.height !== height) layer.current = new OffscreenCanvas(width, height).getContext("2d")!;
      render(layer.current, shown, items, typed);
      layerFrom.current = { inputs, version: {} };
    }
    ctx.clearRect(0, 0, around.w, around.h);
    ctx.drawImage(under, 0, 0);
    paintFront(ctx, around, worn, lookScale, insetColor, layer.current.canvas, layerFrom.current.version);
  };
  useLayoutEffect(() => {
    const ctx = canvas.current?.getContext("2d");
    if (ctx && scene) draw(ctx, scene, typing ?? undefined);
  }, [scene, items, typing, backdrop, dressed, prefs.smooth]); // what `draw` reads, the pencil's smoothing included

  // The image of a wallpaper or picture background, read when the look asks for it.
  const fillKey = JSON.stringify(look?.fill ?? null);
  useEffect(() => {
    let live = true;
    pictureOf(JSON.parse(fillKey) ?? { kind: "transparent" }).then((image) => live && setPicture(image));
    return () => void (live = false);
  }, [fillKey]);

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

  useAfter(status, 1500, () => setStatus(null));

  // The picker's loupe: the image's pixels around the aimed one, enlarged.
  useLayoutEffect(() => {
    const ctx = loupe.current?.getContext("2d");
    const source = aim?.shown ? canvas.current : base;
    if (!ctx || !aim || !source) return;
    ctx.imageSmoothingEnabled = false;
    ctx.fillStyle = "#000";
    ctx.fillRect(0, 0, 112, 112);
    ctx.drawImage(source, aim.x - 7, aim.y - 7, 15, 15, 0, 0, 112, 112);
    ctx.strokeStyle = "#fff";
    ctx.lineWidth = 1.5;
    ctx.strokeRect(52.3, 52.3, 7.4, 7.4);
  }, [aim, base]);

  useEffect(() => {
    const current = getCurrentWindow();
    const offClose = current.onCloseRequested((event) => {
      if (screen.current?.inert || (dirty.current() && !confirm(t("editor.discard")))) event.preventDefault();
    });
    const offResize = current.onResized(() => current.isMaximized().then(setMaximized));
    // A link or file dropped where nothing takes it would load in this window and lose the unsaved work.
    // A field still takes dropped text.
    const refuse = (event: globalThis.DragEvent) => {
      if (event.defaultPrevented) return;
      const files = event.dataTransfer?.types.includes("Files");
      if (!files && (event.target as Element).closest?.("input, textarea, [contenteditable]")) return;
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "none";
    };
    window.addEventListener("dragover", refuse);
    window.addEventListener("drop", refuse);
    return () => {
      offClose.then((off) => off());
      offResize.then((off) => off());
      window.removeEventListener("dragover", refuse);
      window.removeEventListener("drop", refuse);
    };
  }, []);

  const zoomTo = (next: number, at?: Point) => {
    const box = canvas.current?.getBoundingClientRect();
    const area = view.current!.getBoundingClientRect();
    const c = at ?? { x: area.left + area.width / 2, y: area.top + area.height / 2 };
    if (box) anchor.current = { ix: (c.x - box.left) / k, iy: (c.y - box.top) / k, cx: c.x, cy: c.y };
    setZoom(clamp(Math.round(next * 100) / 100, ZOOM.min, ZOOM.max));
  };
  const fitZoom = (room = pad) => {
    if (!base) return;
    const area = view.current!.getBoundingClientRect();
    zoomTo(Math.min((area.width - 2 * room) / outerW, (area.height - 2 * room) / outerH) * devicePixelRatio);
  };
  // The panel takes room and a look makes the image larger: when either comes, an image that no longer fits shows whole.
  const grown = `${panel} ${!!look} ${base?.width}x${base?.height}`;
  useEffect(() => {
    const area = view.current?.getBoundingClientRect();
    if (area && base && (outerW * k > area.width - 2 * pad || outerH * k > area.height - 2 * pad)) fitZoom();
  }, [grown]); // only when the panel or the look comes or goes, or the image changes size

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

  // The preferences window writes the same store: follow it.
  useEffect(() => {
    const follow = (event: StorageEvent) => event.key === PREFS && setPrefs(loadPrefs());
    window.addEventListener("storage", follow);
    return () => window.removeEventListener("storage", follow);
  }, []);
  setSmoothPencil(prefs.smooth);
  useEffect(() => {
    if (panel !== prefs.panelOpen) updatePrefs((now) => ({ ...now, panelOpen: panel }));
  }, [panel]); // only when the panel opens or closes

  const addMine = (color: string) => updatePrefs((now) => ({ ...now, mine: [...now.mine, color].slice(-MINE) }));
  const updatePrefs = (change: (now: Prefs) => Prefs) =>
    setPrefs((now) => {
      const next = change(now);
      localStorage.setItem(PREFS, JSON.stringify(next));
      return next;
    });
  /** Makes a setting the next one of its tool; a colour becomes the colour of every tool, the loupe's ring excepted. */
  const remember = (kind: Kind, change: Partial<Item>) =>
    updatePrefs((now) => {
      const kept = Object.fromEntries(Object.entries(change).filter(([key]) => (SETTINGS as readonly string[]).includes(key)));
      const tools = { ...now.tools, [kind]: { ...now.tools[kind], ...kept, ...(kind === "zoom" && change.color ? { color: change.color } : {}) } };
      return { ...now, tools, color: change.color && kind !== "zoom" ? change.color : now.color };
    });
  /** A colour outside the fixed palette goes first in the recent ones; its opacity is not part of it. */
  const addRecent = (color: string) => {
    const rgb = rgbOf(color);
    if (FIXED.includes(rgb)) return;
    updatePrefs((now) => ({ ...now, recent: [rgb, ...now.recent.filter((other) => other !== rgb)].slice(0, RECENT) }));
  };
  const settingsFor = (kind: Kind): Settings => ({ ...prefs.tools[kind], ...(COLORED.includes(kind) ? { color: prefs.color } : {}) });

  /** Records a change for undo: `before` is what the items were. */
  const commit = (next: Item[], before: Item[] = items) => {
    next = current(next);
    before = current(before);
    setItems(next);
    if (JSON.stringify(next) === JSON.stringify(before)) return;
    setPast([...past, { items: before, scene: scene! }]);
    setFuture([]);
  };
  /** Records a change of the image itself, one undo step; tells how many annotations it took away. */
  const reshape = (next: Reshaped) => {
    setPast(bounded([...past, { items, scene: scene! }], next.scene));
    setFuture([]);
    setScene(next.scene);
    setItems(next.items);
    setSelection([]);
    if (next.removed) setStatus({ text: t(next.removed > 1 ? "editor.removedMany" : "editor.removedOne").replace("{n}", String(next.removed)) });
  };
  /** Whether there is anything to take away to get back to the image the editor opened. */
  const revertible = !!original.current && (items.length > 0 || !!look || scene !== original.current);
  /** Takes every annotation and the look away and puts back the image the editor opened: one undo step. */
  const revert = () => {
    if (!revertible) return;
    // A path being drawn goes, as with Escape; a text being typed stays, unless empty. Undo brings back the rest.
    const typed = typingRef.current;
    const kept = draft.current ? current(draft.current.before) : items.filter((item) => item.id !== typed?.id || item.text.trim() !== "");
    draft.current = null;
    setSnap(false);
    typingRef.current = null;
    setTyping(null);
    setPast(bounded([...past, { items: kept, scene: scene!, look, presetId }], original.current!));
    setFuture([]);
    setScene(original.current);
    setItems([]);
    setLook(null);
    setSelection([]);
  };
  /** Puts back an earlier or a later state; the selection keeps the annotations it still finds. */
  const restore = (step: Step) => {
    setItems(current(step.items));
    setScene(step.scene);
    if (step.look !== undefined) setLook(step.look);
    if (step.presetId !== undefined) setPresetId(step.presetId);
    setSelection(selection.filter((id) => step.items.some((item) => item.id === id)));
  };
  /** The state shown, as the undo history keeps it to come back from `step`: with the look when `step` carries one. */
  const shownFor = (step: Step): Step => ({ items, scene: scene!, ...(step.look !== undefined ? { look, presetId } : {}) });
  const undo = () => {
    if (!past.length) return;
    setFuture([shownFor(past[past.length - 1]), ...future]);
    restore(past[past.length - 1]);
    setPast(past.slice(0, -1));
  };
  const redo = () => {
    if (!future.length) return;
    setPast([...past, shownFor(future[0])]);
    restore(future[0]);
    setFuture(future.slice(1));
  };

  // A picture no state can show again (undone then drawn over, or dropped from a bounded history) is let go, unless a
  // paste or a save in progress may still read it.
  useEffect(() => {
    if (!scene || saving.current) return;
    const used = new Set(copiedSrcs.current);
    for (const item of [items, ...past.map((step) => step.items), ...future.map((step) => step.items)].flat()) if (item.kind === "image") used.add(item.src);
    for (const [src, picture] of pictures.current)
      if (!used.has(src)) {
        picture.close();
        pictures.current.delete(src);
      }
  }, [scene, items, past, future]);

  // Each image, and each entry into a mode, starts from a fresh frame: the whole image, or a strip across its middle.
  useEffect(() => {
    setCrop(tool === "crop" && base ? { x: 0, y: 0, w: base.width, h: base.height } : null);
    setBand(tool === "cut" && base ? middleBand(base.width, base.height) : null);
  }, [tool, base]);

  /** Snaps a crop edge or a strip edge to the image's lines, unless Alt says otherwise. */
  const snapper = (alt: boolean) => (v: number, vertical: boolean) =>
    prefs.magnet !== alt && lines ? snapTo(v, vertical ? lines.cols : lines.rows, MAGNET / k) : v;
  /** Where a measure's end pointed at `p` lands, its other end at `o`: held level or upright with Shift, on the image's
   * lines unless Alt says otherwise. */
  const measureAt = (o: Point, p: Point, event: { shiftKey: boolean; altKey: boolean }) =>
    measureEnd(o, p, event.shiftKey, prefs.magnet !== event.altKey ? lines : null, MAGNET / k);
  /** A crop reaches at most one image past each side. */
  const limited = (box: Box): Box => {
    if (!base) return box;
    const [l, t, r, b] = [
      clamp(box.x, -base.width, 2 * base.width - MIN),
      clamp(box.y, -base.height, 2 * base.height - MIN),
      clamp(box.x + box.w, -base.width + MIN, 2 * base.width),
      clamp(box.y + box.h, -base.height + MIN, 2 * base.height),
    ];
    return { x: l, y: t, w: Math.max(r - l, MIN), h: Math.max(b - t, MIN) };
  };
  const rounded = (box: Box): Box => {
    const [x, y] = [Math.round(box.x), Math.round(box.y)];
    return { x, y, w: Math.round(box.x + box.w) - x, h: Math.round(box.y + box.h) - y };
  };
  /** The size the image will have once the crop or the cut applies. */
  const result = !base ? null
    : crop ? rounded(crop)
    : band ? { x: 0, y: 0, w: band.dir === "v" ? base.width - (band.b - band.a) : base.width, h: band.dir === "h" ? base.height - (band.b - band.a) : base.height }
    : null;
  const applyTrim = () => {
    if (!scene || !base) return;
    if (crop) {
      const box = rounded(crop);
      if (box.x || box.y || box.w !== base.width || box.h !== base.height) reshape(cropped(scene, items, box, prefs.fill === "color" ? found : null));
    } else if (band) reshape(cutOut(scene, items, band));
  };
  const leaveTrim = () => setTool("select");
  /** Applies a proportion to the crop box, about its middle, its width kept. */
  const reratio = (next: Ratio, upright = portrait) => {
    setRatio(next);
    setPortrait(upright);
    if (!crop || next === "free") return;
    const [w, h] = next.split(":").map(Number);
    const height = crop.w / (upright ? h / w : w / h);
    setCrop(limited({ ...crop, y: crop.y + (crop.h - height) / 2, h: height }));
  };
  /** The width or the height typed in the bar; with a proportion, the other side follows. */
  const resizeCrop = (side: "w" | "h", value: number) => {
    if (!crop || !(value >= MIN)) return;
    const next = { ...crop, [side]: value };
    if (kept) {
      if (side === "w") next.h = value / kept;
      else next.w = value * kept;
    }
    setCrop(limited(next));
  };
  const onTrimHandle = (event: PointerEvent, key: string) => {
    event.stopPropagation();
    if (event.button !== 0 || !base) return;
    view.current!.setPointerCapture(event.pointerId);
    const p = point(event);
    if (crop) return void (gesture.current = { kind: "crop", key, from: p, start: crop });
    if (!band) return;
    if (key !== "flip") return void (gesture.current = { kind: "band", key: key as "a" | "b", from: p, start: band });
    // A handle on a short side turns the strip the other way, its thickness kept, under the pointer.
    const dir = band.dir === "h" ? "v" : "h";
    const length = dir === "h" ? base.height : base.width;
    if (length < 3 * MIN) return;
    const thick = clamp(band.b - band.a, MIN, length - 2 * MIN);
    const a = Math.round(clamp((dir === "h" ? p.y : p.x) - thick / 2, MIN, length - MIN - thick));
    const turned = { dir, a, b: a + thick } as Band;
    setBand(turned);
    gesture.current = { kind: "band", key: "move", from: p, start: turned };
  };

  const endTyping = () => {
    const typed = typingRef.current;
    if (!typed) return;
    typingRef.current = null;
    setTyping(null);
    // A text or a bubble left empty disappears.
    const next = items.filter((item) => item.id !== typed.id || item.text.trim() !== "");
    if (!next.some((item) => item.id === typed.id)) setSelection([]);
    commit(next, typed.before);
  };
  const startTyping = (id: number, before: Item[]) => {
    if (tilted) setPanel(false);
    typingRef.current = { id, before };
    setSelection([id]);
    setTyping(id);
  };

  /** Ends the path being drawn, open or closed; fewer than two points draw nothing. */
  const finishPath = (close: boolean) => {
    const drafted = draft.current;
    if (!drafted) return;
    draft.current = null;
    setSnap(false);
    const item = items.find((other) => other.id === drafted.id);
    // The last point follows the pointer: it goes, and so do points clicked twice (a double-click).
    const points = (item?.points.slice(0, -1) ?? []).filter((p, i, all) => !i || Math.hypot(p.x - all[i - 1].x, p.y - all[i - 1].y) > 0.5);
    if (!item || points.length < 2) return setItems(current(drafted.before));
    commit(items.map((other) => (other.id === item.id ? { ...item, points, closed: close || item.closed } : other)), drafted.before);
    setSelection([item.id]);
  };

  const point = (event: { clientX: number; clientY: number }): Point => {
    const box = stage.current!.getBoundingClientRect();
    return { x: (event.clientX - box.left) / k, y: (event.clientY - box.top) / k };
  };
  const under = (p: Point) => [...items].reverse().filter((item) => hits(item, p, scale, REACH / k));

  const copyColor = (hex: string) => {
    setPipette(false);
    setAim(null);
    navigator.clipboard.writeText(hex).then(
      () => setStatus({ text: `${t("thumb.copied")} ${hex}` }),
      () => setStatus({ text: t("editor.failed"), error: true }),
    );
    updatePrefs((now) => ({ ...now, color: hex.toLowerCase() }));
  };

  /** Copies the text of the words taken, a line of text per line read. */
  const copyText = (taken: Run[]) =>
    navigator.clipboard.writeText(textOf(readable().texts, taken)).then(() => setStatus({ text: t("thumb.copied") }), fail("text"));

  const onDown = (event: PointerEvent) => {
    if (!scene) return;
    const area = view.current!;
    if (event.button === 1 || (event.button === 0 && space)) {
      event.preventDefault();
      area.setPointerCapture(event.pointerId);
      gesture.current = { kind: "pan", x: event.clientX, y: event.clientY, left: area.scrollLeft, top: area.scrollTop };
      return;
    }
    if (event.button !== 0) return;
    if (pipette) {
      if (aimRef.current) copyColor(aimRef.current.hex);
      return;
    }
    if (typingRef.current) {
      event.preventDefault(); // the field keeps the focus until the typing ends
      endTyping();
      return;
    }
    // The tilted canvas is a preview: no pointer is worked out through the perspective.
    if (tilted) return setStatus({ text: t("editor.tiltFlat") });
    const p = point(event);
    if (trimming) {
      if (!base) return;
      const onImage = p.x >= 0 && p.y >= 0 && p.x <= base.width && p.y <= base.height;
      const inCrop = crop && p.x >= crop.x && p.y >= crop.y && p.x <= crop.x + crop.w && p.y <= crop.y + crop.h;
      // A click beside the image leaves the mode; inside the frame it moves it, elsewhere it draws a new one.
      if (!onImage && !inCrop) return leaveTrim();
      area.setPointerCapture(event.pointerId);
      if (crop) gesture.current = { kind: "crop", key: inCrop ? "move" : "new", from: p, start: crop };
      else if (band) {
        const at = band.dir === "h" ? p.y : p.x;
        gesture.current = { kind: "band", key: at >= band.a && at <= band.b ? "move" : "new", from: p, start: band };
      }
      return;
    }
    if (draft.current) {
      // A path: each click adds a point; a click on the first one closes it.
      const item = items.find((other) => other.id === draft.current!.id)!;
      const points = item.points.slice(0, -1);
      if (points.length >= 3 && Math.hypot(p.x - points[0].x, p.y - points[0].y) <= SNAP / k) return finishPath(true);
      setItems(items.map((other) => (other.id === item.id ? { ...item, points: [...points, p, p] } : other)));
      return;
    }
    area.setPointerCapture(event.pointerId);
    if (tool === "textsel") {
      // A click on a word takes it, elsewhere nothing; a drag from anywhere takes the words it goes over.
      gesture.current = { kind: "words", from: p };
      return setChosenText(runs(readable().words, p, p));
    }
    const found = under(p);
    if (tool === "eraser") {
      // The eraser takes annotations off, never the image: a click takes one, with those Shift-clicked before.
      const target = found[0];
      if (!target) return;
      if (event.shiftKey) return setMarked(toggled(marked, target.id));
      const gone = new Set([...marked, target.id]);
      commit(items.filter((item) => !gone.has(item.id)));
      setSelection(selection.filter((id) => !gone.has(id)));
      setMarked([]);
      return;
    }
    // Alt-click again on the same spot takes the next annotation under it.
    let target = found[0];
    if (event.altKey && one && found.length > 1) target = found[(found.findIndex((item) => item.id === one.id) + 1) % found.length];
    if (target && !event.ctrlKey) {
      let ids = selection.includes(target.id) && !event.shiftKey ? selection : [target.id];
      if (event.shiftKey) ids = toggled(selection, target.id);
      setSelection(ids);
      if (!ids.includes(target.id)) return;
      gesture.current = {
        kind: "move",
        ids,
        from: p,
        starts: items.filter((item) => ids.includes(item.id)),
        before: items,
        moved: false,
        copy: event.altKey,
      };
      return;
    }
    // A frame from an empty spot selects: dragged right, what it holds; left, what it touches.
    if (tool === "select" || event.ctrlKey) {
      gesture.current = { kind: "marquee", from: p, add: event.shiftKey, base: event.shiftKey ? selection : [] };
      if (!event.shiftKey) setSelection([]);
      return;
    }
    if (!isKind(tool) || tool === "emoji" || tool === "image") return;
    const item = make(tool, nextId.current++, prefs.color, settingsFor(tool), tool === "measure" ? measureAt(p, p, { shiftKey: false, altKey: event.altKey }) : p);
    if (tool === "text") {
      event.preventDefault(); // the focus goes to the new text field
      setItems([...items, item]);
      return startTyping(item.id, items);
    }
    if (tool === "count") {
      commit([...items, item]);
      setSelection([item.id]);
      return;
    }
    if (tool === "path") {
      draft.current = { id: item.id, before: items };
      setItems([...items, { ...item, points: [p, p] }]);
      return;
    }
    if (tool === "hl") {
      setSelection([]);
      gesture.current = { kind: "highlight", from: p, start: item, before: items, ids: [item.id], text: !!passage(words.current?.words ?? [], p, p) };
      return;
    }
    const start = tool === "pencil" ? { ...item, points: [p] } : item;
    setItems([...items, start]);
    setSelection([item.id]);
    gesture.current = { kind: "draw", id: item.id, from: p, start, before: items, moved: false };
  };

  const onHandle = (event: PointerEvent, item: Item, key: HandleKey) => {
    event.stopPropagation();
    if (event.button !== 0) return;
    view.current!.setPointerCapture(event.pointerId);
    gesture.current = { kind: "handle", id: item.id, key, from: point(event), start: item, before: items, moved: false };
  };

  /** The bands of a highlighter gesture with the pointer at `p`: the words passed, or one straight band, none when too short. */
  const highlighted = (now: Extract<Gesture, { kind: "highlight" }>, p: Point) => {
    const size = now.start.size * scale;
    const boxes = now.text ? (passage(words.current?.words ?? [], now.from, p) ?? [])
      : Math.abs(p.x - now.from.x) < 3 ? []
      : [{ x: Math.min(now.from.x, p.x), y: now.from.y - size / 2, w: Math.abs(p.x - now.from.x), h: size }];
    return boxes.map((box, i) => highlightBand({ ...now.start, id: (now.ids[i] ??= nextId.current++) }, box, scale));
  };

  const onMove = (event: PointerEvent) => {
    const now = gesture.current;
    if (pipette && scene) {
      // Tilted, the image is not where the flat one would be: the colour is the one shown under the pointer.
      if (tilted && canvas.current) {
        const box = canvas.current.getBoundingClientRect();
        const [x, y] = [Math.floor(((event.clientX - box.left) * canvas.current.width) / box.width), Math.floor(((event.clientY - box.top) * canvas.current.height) / box.height)];
        const inside = x >= 0 && y >= 0 && x < canvas.current.width && y < canvas.current.height;
        const hex = inside ? hexOf(canvas.current.getContext("2d")!.getImageData(x, y, 1, 1), 0, 0) : "#000000";
        setAim({ cx: event.clientX, cy: event.clientY, x, y, hex, shown: true });
        return;
      }
      const p = point(event);
      const [x, y] = [Math.floor(p.x), Math.floor(p.y)];
      setAim({ cx: event.clientX, cy: event.clientY, x, y, hex: hexOf(scene.pixels, x, y) });
      return;
    }
    if (!now) {
      if (!scene) return;
      const p = point(event);
      if (draft.current) {
        const item = items.find((other) => other.id === draft.current!.id)!;
        const first = item.points[0];
        const near = item.points.length >= 4 && Math.hypot(p.x - first.x, p.y - first.y) <= SNAP / k;
        setSnap(near);
        setItems(items.map((other) => (other.id === item.id ? { ...item, points: [...item.points.slice(0, -1), near ? first : p] } : other)));
      } else if (tool === "eraser") setHover(under(p)[0]?.id ?? null);
      return;
    }
    if (now.kind === "pan") {
      view.current!.scrollLeft = now.left - (event.clientX - now.x);
      view.current!.scrollTop = now.top - (event.clientY - now.y);
      return;
    }
    const p = point(event);
    if (now.kind === "crop") {
      const snap = snapper(event.altKey);
      const d = { x: p.x - now.from.x, y: p.y - now.from.y };
      const next = now.key === "move" ? { ...now.start, x: now.start.x + d.x, y: now.start.y + d.y }
        : now.key === "new" ? spanned(now.from, { x: snap(p.x, true), y: snap(p.y, false) }, kept)
        : reframed(now.start, now.key, d, kept, snap);
      setCrop(limited(next));
      return;
    }
    if (now.kind === "band") {
      if (!base) return;
      const snap = snapper(event.altKey);
      const { dir, a, b } = now.start;
      const vertical = dir === "v";
      const length = vertical ? base.width : base.height;
      const along = (q: Point) => (vertical ? q.x : q.y);
      const delta = along(p) - along(now.from);
      let [from, to] = [a, b];
      if (now.key === "move") {
        from = clamp(a + delta, MIN, length - MIN - (b - a));
        to = from + (b - a);
      } else if (now.key === "a") from = clamp(snap(a + delta, vertical), MIN, b - MIN);
      else if (now.key === "b") to = clamp(snap(b + delta, vertical), a + MIN, length - MIN);
      else {
        [from, to] = [Math.min(along(now.from), along(p)), Math.max(along(now.from), along(p))].map((v) => snap(v, vertical));
        from = clamp(from, MIN, length - 2 * MIN);
        to = clamp(to, from + MIN, length - MIN);
      }
      setBand({ dir, a: Math.round(from), b: Math.round(to) });
      return;
    }
    if (now.kind === "marquee") {
      setMarquee({ x: Math.min(now.from.x, p.x), y: Math.min(now.from.y, p.y), w: Math.abs(p.x - now.from.x), h: Math.abs(p.y - now.from.y) });
      return;
    }
    if (now.kind === "words") return setChosenText(runs(readable().words, now.from, p, true));
    if (now.kind === "highlight") {
      setActive(true);
      setItems([...current(now.before), ...highlighted(now, p)]);
      return;
    }
    let next = items;
    if (now.kind === "move") {
      if (now.copy && !now.moved) {
        // Alt + drag moves copies, the originals staying where they were.
        const copies = now.starts.map((item) => ({ ...item, id: nextId.current++ }));
        next = [...items, ...copies];
        now.starts = copies;
        now.ids = copies.map((item) => item.id);
        setSelection(now.ids);
      }
      let [dx, dy] = [p.x - now.from.x, p.y - now.from.y];
      if (event.shiftKey) [dx, dy] = Math.abs(dx) > Math.abs(dy) ? [dx, 0] : [0, dy]; // one axis
      // The moved annotations line up with the canvas's edges and middle, and with the other annotations: guides show
      // the lines they meet. Alt moves them freely.
      if (base && !event.altKey) {
        const boxes = now.starts.map((item) => bounds(item, scale));
        const [l, t, r, b] = [Math.min(...boxes.map((f) => f.x)), Math.min(...boxes.map((f) => f.y)), Math.max(...boxes.map((f) => f.x + f.w)), Math.max(...boxes.map((f) => f.y + f.h))];
        const all = guideLines(base.width, base.height, items.filter((item) => !now.ids.includes(item.id)).map((item) => bounds(item, scale)));
        const lines = { xs: event.shiftKey && !dx ? [] : all.xs, ys: event.shiftKey && !dy ? [] : all.ys };
        const fit = aligned({ x: l, y: t, w: r - l, h: b - t }, { x: dx, y: dy }, lines, MAGNET / k);
        [dx, dy] = [fit.d.x, fit.d.y];
        setGuides(fit.xs.length || fit.ys.length ? fit : null);
      } else setGuides(null);
      const starts = new Map(now.starts.map((item) => [item.id, item]));
      next = next.map((item) => (starts.has(item.id) ? moved(starts.get(item.id)!, dx, dy) : item));
    } else {
      next = items.map((item) => {
        if (item.id !== now.id) return item;
        if (now.kind === "handle" && now.start.kind === "measure" && (now.key === "a" || now.key === "b")) {
          const other = now.key === "a" ? { x: now.start.x2, y: now.start.y2 } : { x: now.start.x1, y: now.start.y1 };
          return dragged(now.start, now.key, now.from, measureAt(other, p, event), false, scale);
        }
        if (now.kind === "handle") {
          // A side, a corner or a line's end lines up as a move does, unless Alt, Shift or a turn says otherwise.
          let q = p;
          if (base && !event.altKey && !event.shiftKey && !now.start.rot) {
            const lines = guideLines(base.width, base.height, items.filter((other) => other.id !== item.id).map((other) => bounds(other, scale)));
            // The stroke's half, so that the outer edge meets the line, as when moving.
            const [f, out] = [frame(now.start, scale), bounds(now.start, scale)];
            const pad = Math.min(f.x - out.x, f.y - out.y, out.x + out.w - f.x - f.w, out.y + out.h - f.y - f.h);
            const fit = snappedHandle(p, now.key, lines, MAGNET / k, pad);
            q = fit.p;
            setGuides(fit.xs.length || fit.ys.length ? fit : null);
          } else setGuides(null);
          return dragged(now.start, now.key, now.from, q, event.shiftKey, scale);
        }
        if (item.kind === "pencil") {
          const last = item.points[item.points.length - 1];
          return Math.hypot(p.x - last.x, p.y - last.y) < 1 ? item : { ...item, points: [...item.points, p] };
        }
        // A bubble is placed where the pointer goes, its tail on the point pressed.
        if (item.kind === "bubble") return { ...item, x1: p.x, y1: p.y, x2: p.x, y2: p.y };
        if (item.kind === "measure") {
          const end = measureAt({ x: now.start.x1, y: now.start.y1 }, p, event);
          return { ...now.start, x2: end.x, y2: end.y };
        }
        return drawn(now.start, now.from, p, event.shiftKey);
      });
    }
    now.moved = true;
    setActive(true);
    setItems(next);
  };

  const onUp = (event: PointerEvent) => {
    const now = gesture.current;
    gesture.current = undefined;
    setActive(false);
    setGuides(null);
    if (!now || now.kind === "pan" || now.kind === "crop" || now.kind === "band" || now.kind === "words") return;
    if (now.kind === "marquee") {
      setMarquee(null);
      const p = point(event);
      const area = { x: Math.min(now.from.x, p.x), y: Math.min(now.from.y, p.y), w: Math.abs(p.x - now.from.x), h: Math.abs(p.y - now.from.y) };
      if (area.w < 2 && area.h < 2) return;
      const picked = items.filter((item) => inside(item, area, scale, p.x < now.from.x)).map((item) => item.id);
      setSelection([...new Set([...now.base, ...picked])]);
      return;
    }
    if (now.kind === "highlight") {
      // A click on a word highlights it; a passage goes into the history as one step, its bands selected together.
      const made = highlighted(now, point(event));
      if (!made.length) return setItems(current(now.before));
      commit([...now.before, ...made], now.before);
      setSelection(made.map((item) => item.id));
      return;
    }
    if (now.kind === "draw") {
      let item = items.find((other) => other.id === now.id);
      if (item?.kind === "note") {
        // A click marks a point, a drag an area; then the note is written.
        const [x1, y1, x2, y2] = tiny(item) ? [item.x1, item.y1, item.x1, item.y1]
          : [Math.min(item.x1, item.x2), Math.min(item.y1, item.y2), Math.max(item.x1, item.x2), Math.max(item.y1, item.y2)];
        const placed = { ...item, x1, y1, x2, y2 };
        setItems(items.map((other) => (other.id === now.id ? placed : other)));
        return startTyping(now.id, now.before);
      }
      if (item?.kind === "bubble") {
        if (!now.moved) {
          // A click without a drag: a bubble above the point, or under it when there is no room above.
          const box = textLayout(item, scale).box;
          const gap = box.h / 2 + 28 * scale;
          item = { ...item, y1: item.ty - gap - box.h / 2 >= 0 ? item.ty - gap : item.ty + gap };
        }
        setItems(items.map((other) => (other.id === now.id ? item! : other)));
        return startTyping(now.id, now.before);
      }
      // Shift at the release straightens a freehand line.
      if (item && item.kind === "pencil" && event.shiftKey && item.points.length > 1) {
        item = { ...item, points: [item.points[0], item.points[item.points.length - 1]] };
      }
      // A click without a drag draws nothing.
      if (!item || tiny(item)) {
        setItems(current(now.before));
        setSelection([]);
        return;
      }
      commit(items.map((other) => (other.id === now.id ? item! : other)), now.before);
      return;
    }
    if (now.moved) commit(items, now.before);
  };

  /** Applies a setting of the floating settings to the selected item, and makes it the tool's next one. */
  const restyle = (change: Partial<Item>, record = true) => {
    if (!one) return;
    // A spotlight's darkness, and a counter's first number and letters, are the same for all of them.
    const shared = (one.kind === "spot" && "value" in change) || (one.kind === "count" && ("value" in change || "letters" in change));
    const next = items.map((item) => (item.id === one.id || (shared && item.kind === one.kind) ? { ...item, ...change } : item));
    remember(one.kind, change);
    if (record && !typingRef.current) commit(next);
    else setItems(next);
  };
  const slideStart = () => (sliding.current ??= items);
  const slideEnd = () => {
    if (sliding.current) commit(items, sliding.current);
    sliding.current = null;
  };
  /** A colour from the picker: on the selected annotation, or the next colour of every tool. */
  const pickColor = (color: string, final: boolean) => {
    if (final) addRecent(color);
    if (!one) return updatePrefs((now) => ({ ...now, color }));
    if (final && !sliding.current) return restyle({ color });
    slideStart();
    restyle({ color }, false);
    if (final) slideEnd();
  };

  const remove = () => {
    if (!selection.length) return;
    commit(items.filter((item) => !selection.includes(item.id)));
    setSelection([]);
  };
  const duplicate = () => {
    if (!chosen.length) return;
    const copies = chosen.map((item) => ({ ...moved(item, 12 * scale, 12 * scale), id: nextId.current++ }));
    commit([...items, ...copies]);
    setSelection(copies.map((item) => item.id));
  };
  /** Ctrl+] and Ctrl+[: one step up or down within the annotation's layer; with Shift, to its top or bottom. */
  const restack = (how: Stack) => selection.length && commit(restacked(items, selection, how));
  /** Copies the selected annotations for Ctrl+V in any editor, in the core's memory only; `cut` removes them too. */
  const copyItems = async (cut: boolean) => {
    copiedSrcs.current = new Set(chosen.flatMap((item) => (item.kind === "image" ? [item.src] : [])));
    await call("annotations_copy", { items: JSON.stringify(chosen) });
    if (cut) remove();
  };
  /** Pastes the copied annotations, offset like a duplicate and kept on the image, unless something was copied since. */
  const paste = async () => {
    const json = await call("annotations_paste");
    const copied: Item[] = json ? JSON.parse(json) : [];
    if (!copied.length || !base) return;
    const shifted = copied.map((item) => moved(item, 12 * scale, 12 * scale));
    const boxes = shifted.map((item) => bounds(item, scale));
    // The shift that brings the group back on the image, its start first when it is larger than the image.
    const back = (start: number, end: number, room: number) => Math.max(-start, Math.min(0, room - end));
    const dx = back(Math.min(...boxes.map((box) => box.x)), Math.max(...boxes.map((box) => box.x + box.w)), base.width);
    const dy = back(Math.min(...boxes.map((box) => box.y)), Math.max(...boxes.map((box) => box.y + box.h)), base.height);
    const copies = shifted.map((item) => ({ ...moved(item, dx, dy), id: nextId.current++ }));
    commit([...items, ...copies]);
    setSelection(copies.map((item) => item.id));
  };
  const nudge = (dx: number, dy: number) => {
    if (!selection.length) return;
    commit(items.map((item) => (selection.includes(item.id) ? moved(item, dx, dy) : item)));
  };
  /** Keys 1 to 6: the size of the selected annotations, or the next size of the tool. */
  const step = (index: number) => {
    const resized = (item: Item) => {
      const steps = STEPS[item.kind];
      if (!steps) return item;
      const value = steps.values[index];
      if (steps.field === "value" || (item.kind !== "emoji" && item.kind !== "zoom")) return { ...item, [steps.field]: value };
      const c = centre(frame(item, scale));
      const half = (value * scale) / 2;
      return { ...item, size: value, x1: c.x - half, y1: c.y - half, x2: c.x + half, y2: c.y + half };
    };
    if (chosen.length) {
      commit(items.map((item) => (selection.includes(item.id) ? resized(item) : item)));
      for (const item of chosen) {
        const steps = STEPS[item.kind];
        if (steps) remember(item.kind, { [steps.field]: steps.values[index] } as Partial<Item>);
      }
    } else if (isKind(tool)) {
      const steps = STEPS[tool];
      if (steps) remember(tool, { [steps.field]: steps.values[index] } as Partial<Item>);
    }
  };

  /** Masks each sensitive value the OCR reads in the image, of the kinds the settings check: one undo step. One
   * search at a time: each sends the whole image. */
  const maskSensitive = () => {
    if (!scene || seeking.current) return;
    seeking.current = true;
    const pixels = scene.pixels;
    editorSensitive(pixels)
      .then((boxes) => masksRef.current(pixels, boxes))
      .catch((error) =>
        error === "no OCR language" ? setStatus({ text: t("toast.noOcrLanguage"), error: true })
        : error === "no kinds" ? setStatus({ text: t("editor.sensitiveNoKinds"), error: true })
        : fail("sensitive")(error))
      .finally(() => (seeking.current = false));
  };
  /** Lays the masks the OCR found, on the latest state, but not twice; dropped when the image changed meanwhile. */
  const placeMasks = (pixels: ImageData, boxes: [number, number, number, number][]) => {
    if (scene?.pixels !== pixels) return;
    const said = boxes.length === 0 ? "editor.sensitiveNone" : boxes.length === 1 ? "editor.sensitiveOne" : "editor.sensitiveMany";
    setStatus({ text: t(said).replace("{n}", String(boxes.length)) });
    const laid = new Set(items.filter((item) => item.kind === "mask").map((item) => [item.x1, item.y1, item.x2, item.y2].join()));
    const masks = boxes
      .filter(([x, y, w, h]) => !laid.has([x, y, x + w, y + h].join()))
      .map(([x, y, w, h]) => ({ ...make("mask", nextId.current++, prefs.color, settingsFor("mask"), { x, y }), x2: x + w, y2: y + h }));
    if (!masks.length) return;
    // A gesture under way ends on the state it started from: the masks join that state, one undo step before it.
    const now = gesture.current;
    const under = [now && "before" in now ? now : null, draft.current, typingRef.current].filter((held) => !!held);
    const start = under[0]?.before ?? sliding.current ?? items;
    for (const held of under) held.before = [...held.before, ...masks];
    if (sliding.current) sliding.current = [...sliding.current, ...masks];
    commit([...items, ...masks], start);
  };
  const masksRef = useRef(placeMasks);
  masksRef.current = placeMasks;

  const placeEmoji = (emoji: string) => {
    emojiMenu.current?.hidePopover();
    if (!base) return;
    const side = (prefs.tools.emoji?.size ?? 64) * scale;
    const c = { x: base.width / 2, y: base.height / 2 };
    const item = { ...make("emoji", nextId.current++, prefs.color, settingsFor("emoji"), c), text: emoji, x1: c.x - side / 2, y1: c.y - side / 2, x2: c.x + side / 2, y2: c.y + side / 2 };
    commit([...items, item]);
    setSelection([item.id]);
    setTool("select");
    updatePrefs((now) => ({ ...now, emojis: [emoji, ...now.emojis.filter((other) => other !== emoji)].slice(0, 16) }));
  };
  const nextSrc = () => (lastSrc.current = Math.max(lastSrc.current, ...pictures.current.keys()) + 1);
  /** Joins a picture to the image on `side`, where the canvas grows, as an image item that moves and lines up: one undo step. */
  const join = (picture: ImageBitmap, side: Side) => {
    if (!scene) return;
    endTyping();
    finishPath(false);
    const src = nextSrc();
    const next = joined(scene, items, side, picture.width, picture.height, nextId.current, src, settingsFor("image"));
    if (!next) return setStatus({ text: t("editor.tooLarge"), error: true });
    nextId.current++;
    pictures.current.set(src, picture);
    reshape(next);
    setSelection([next.added.id]);
    setTool("select");
  };
  // The capture asked for with the button comes in while the page is idle: the latest `join` takes it.
  const joinRef = useRef(join);
  joinRef.current = join;
  useEffect(() => {
    const off = getCurrentWindow().listen("editor:capture", () =>
      call("editor_added")
        .then((bytes) => rawBitmap(rawPixels(bytes)))
        .then((picture) => joinRef.current(picture, "bottom"))
        .catch(fail("capture")),
    );
    return () => void off.then((stop) => stop());
  }, []);
  // The empty editor: Windows gives the core the files dropped on it; the page shows the drag and a refusal.
  useEffect(() => {
    if (!empty) return;
    const stops = [
      getCurrentWindow().listen<boolean>("editor:hover", ({ payload }) => setHovered(payload)),
      getCurrentWindow().listen("editor:refused", () => setStatus({ text: t("editor.dropRefused"), error: true })),
    ];
    return () => stops.forEach((off) => void off.then((stop) => stop()));
  }, [empty]);
  const fill = (from: "file" | "clipboard") => {
    setStatus(null);
    call("editor_fill", { from }).catch(fail("open"));
  };
  // An agent's replies, and agents starting or stopping to wait.
  useEffect(() => {
    const stops = [
      onEvent("feedback:changed", ({ feedback: id, notes }) => {
        if (id !== feedback.current) return;
        // Not a change of the user's: closing does not ask about it, and an undo or a redo keeps it.
        for (const change of notes) answered.current.set(change.id, change);
        setItems((now) => withChanges(now, notes));
        clean.current = { ...clean.current, items: withChanges(clean.current.items, notes) };
      }),
      onEvent("agents:waiting", setAgents),
    ];
    call("agents_waiting").then(setAgents, console.error);
    return () => stops.forEach((stop) => void stop.then((off) => off()));
  }, []);
  const addCapture = () => {
    endTyping();
    finishPath(false);
    call("editor_capture").catch(fail("capture"));
  };
  /** A file dragged over the canvas: the side it would join shows; dropped, it joins there. */
  const dragsFile = (event: DragEvent) => !!base && !trimming && event.dataTransfer.types.includes("Files");
  const onDragOver = (event: DragEvent) => {
    if (!dragsFile(event)) return;
    event.preventDefault();
    // The tilted canvas is a preview: no side is worked out through the perspective.
    event.dataTransfer.dropEffect = tilted ? "none" : "copy";
    setDropSide(tilted ? null : sideOf(point(event), base!.width, base!.height));
  };
  const onDrop = (event: DragEvent) => {
    setDropSide(null);
    if (!dragsFile(event)) return;
    event.preventDefault();
    if (tilted) return setStatus({ text: t("editor.tiltFlat") });
    const side = sideOf(point(event), base!.width, base!.height);
    const file = event.dataTransfer.files[0];
    if (!file) return;
    createImageBitmap(file).then((picture) => join(picture, side), fail("drop", "editor.unreadable"));
  };

  /** Saves the project: the image, every annotation and the look, to open again later with all of them editable. */
  const saveProject = async () => {
    if (!scene) return;
    endTyping();
    saving.current++;
    try {
      const file = await editorProject(await encode(scene.pixels, scale, items, pictures.current, look, lookScale, feedback.current));
      if (!file) return; // the dialog was cancelled
      clean.current = { items, base: scene.base, look };
      setStatus({ text: t("editor.projectSaved") });
    } catch (error) {
      fail("project")(error);
    } finally {
      saving.current--;
    }
  };

  /**
   * Copies the notes for an agent. The image leaves twice at its own size, without the look, so the notes' positions
   * are the image's: annotated, loupes reading the masked image; and as it is under the annotations, its pictures
   * and masks kept. The core reads the text under each note on the second, writes the feedback folder and copies the
   * text to paste; the project goes with them, to reopen this feedback later.
   */
  const copyForAgent = async () => {
    if (!scene) return;
    // What the button said as it was clicked, and when: a copy stays a copy, and an agent that starts waiting while the
    // project is encoded gets nothing.
    const clicked = agents > 0 ? Date.now() : 0;
    endTyping();
    const { width, height } = scene.base;
    const annotated = flatten(scene, items, true).getImageData(0, 0, width, height);
    const masked = items.filter((item) => item.kind === "image" || item.kind === "mask");
    const original = flatten(scene, masked, true).getImageData(0, 0, width, height);
    const listed = notes.map((note) => {
      const point = isPoint(note);
      return {
        id: note.id,
        x: Math.round(Math.min(note.x1, note.x2)),
        y: Math.round(Math.min(note.y1, note.y2)),
        width: point ? 0 : Math.round(Math.abs(note.x2 - note.x1)),
        height: point ? 0 : Math.round(Math.abs(note.y2 - note.y1)),
        text: note.text,
        state: note.state,
        reply: note.reply,
        after: note.after,
        after_area: note.afterArea,
      };
    });
    saving.current++;
    try {
      const project = await encode(scene.pixels, scale, items, pictures.current, look, lookScale, feedback.current).finally(() => saving.current--);
      const sending = await editorFeedback(annotated, original, listed, project, feedback.current, clicked);
      feedback.current = sending.feedback;
      if (sending.rev === 1) {
        const detach = (list: Item[]) => list.map((item) =>
          item.kind === "note" && (item.after || item.afterArea) ? { ...item, after: 0, afterArea: null } : item);
        const detachSteps = (steps: Step[]) => steps.map((step) => ({ ...step, items: detach(step.items) }));
        answered.current.clear();
        clean.current.items = detach(clean.current.items);
        setItems(detach);
        setPast(detachSteps);
        setFuture(detachSteps);
      }
      const said = sending.agents > 1 ? "editor.sentToAgents" : sending.sent ? "editor.sentToAgent" : "editor.copiedForAgent";
      setStatus({ text: t(said).replace("{n}", String(sending.agents)) });
    } catch (error) {
      fail("feedback")(error);
    }
  };

  /** The user marks a note done, or opens it again; a feedback already sent says so too. */
  const markNote = (note: Item) => {
    const state = note.state === "done" ? "open" : "done";
    // The files take the mark too: what is put back later keeps it, as it keeps a reply.
    const sent = answered.current.get(note.id);
    if (sent) answered.current.set(note.id, { ...sent, state });
    commit(items.map((item) => (item.id === note.id ? { ...item, state } : item)));
    if (feedback.current) call("editor_feedback_mark", { feedback: feedback.current, note: note.id, state }).catch(fail("feedback"));
  };

  const placePicture = async (file: File) => {
    if (!base) return;
    try {
      const picture = await createImageBitmap(file);
      const src = nextSrc();
      pictures.current.set(src, picture);
      // A picture larger than most of the image is shown smaller; it resizes by its handles.
      const fit = Math.min(1, (base.width * 0.6) / picture.width, (base.height * 0.6) / picture.height);
      const [w, h] = [picture.width * fit, picture.height * fit];
      const c = { x: base.width / 2, y: base.height / 2 };
      const item = { ...make("image", nextId.current++, prefs.color, settingsFor("image"), c), src, x1: c.x - w / 2, y1: c.y - h / 2, x2: c.x + w / 2, y2: c.y + h / 2 };
      commit([...items, item]);
      setSelection([item.id]);
      setTool("select");
    } catch (error) {
      fail("picture", "editor.unreadable")(error);
    }
  };

  /**
   * The image that leaves: the canvas itself, drawn again without the text being typed, so the file is the
   * canvas. While cropping, the look is drawn apart, as it will be once the mode ends; a tilt the canvas does not
   * show (the panel closed) too.
   */
  const flat = (shown: Scene) => {
    if (!at || !look) return flatten(shown, items).getImageData(0, 0, shown.base.width, shown.base.height);
    const shownAsIs = !!dressed && shownLook === look;
    const ctx = shownAsIs ? canvas.current!.getContext("2d")! : new OffscreenCanvas(at.w, at.h).getContext("2d")!;
    draw(ctx, shown, undefined, at, look, shownLook === look ? backdrop : underOf(look, at));
    return ctx.getImageData(0, 0, at.w, at.h);
  };

  /**
   * Sends the flat image out; marks the annotations and the look as kept once it left. Done sends the project too, when
   * there is something to edit again and history is enabled. Rust destroys the window after a successful Done.
   */
  const out = async (action: EditorOutput) => {
    const root = screen.current;
    if (!scene || !root || root.inert) return;
    if (action === "done") root.inert = true;
    saving.current++;
    try {
      const image = flat(scene);
      const project =
        action === "done" && appSettings().historyDays > 0 && (items.length > 0 || look)
          ? await encode(scene.pixels, scale, items, pictures.current, look, lookScale, feedback.current)
          : undefined;
      const file = await editorOutput(action, image, closes, project);
      if (action === "done") return;
      if (action === "copy") {
        setLast("copy");
        setStatus({ text: t("thumb.copied") });
        if (appSettings().editorHideAfterCopy && !closes) getCurrentWindow().minimize();
      }
      if (action === "save" || action === "save_as") {
        if (!file) return; // the dialog was cancelled
        setLast("save");
        setStatus({ text: t("thumb.saved") });
      }
      clean.current = { items, base: scene.base, look };
      // What changed while the image left is not in it: the window stays.
      if (closes && action !== "drag" && !dirty.current()) await getCurrentWindow().close();
    } catch (error) {
      if (action === "done") root.inert = false;
      fail(action)(error);
    } finally {
      saving.current--;
    }
  };

  // Ctrl+P: the flat image alone, fitted to one page.
  const print = async () => {
    if (!scene) return;
    const image = flat(scene);
    const sheet = new OffscreenCanvas(image.width, image.height);
    sheet.getContext("2d")!.putImageData(image, 0, 0);
    const blob = await sheet.convertToBlob({ type: "image/png" });
    setPrinted((previous) => {
      if (previous) URL.revokeObjectURL(previous);
      return URL.createObjectURL(blob);
    });
  };

  const choose = (next: Tool) => {
    // The background opens or closes its panel; the tool in hand stays.
    if (next === "background") return setPanel(!panel);
    endTyping();
    finishPath(false);
    setPipette(false);
    setMarked([]);
    setHover(null);
    setChosenText(null);
    // The emoji and the image tools ask what to place, then leave the selection tool on.
    if (next === "emoji") return emojiMenu.current?.showPopover();
    if (next === "image") return fileInput.current?.click();
    const family = familyOf(next);
    if (family) updatePrefs((now) => ({ ...now, families: { ...now.families, [family]: next } }));
    // Cropping shows the whole image, with room around it to reach past it.
    if ((next === "crop" || next === "cut") && base) {
      const area = view.current!.getBoundingClientRect();
      if (base.width * k > area.width - 2 * TRIM_PAD || base.height * k > area.height - 2 * TRIM_PAD) fitZoom(TRIM_PAD);
    }
    setTool(next);
    if (next !== "select") setSelection([]);
  };
  const togglePin = (pinned: Tool) =>
    updatePrefs((now) => ({
      ...now,
      pins: now.pins.includes(pinned) ? now.pins.filter((other) => other !== pinned) : now.pins.length < PINS ? [...now.pins, pinned] : now.pins,
    }));
  const togglePipette = () => {
    if (pipette && aimRef.current) return copyColor(aimRef.current.hex);
    endTyping();
    setAim(null);
    setPipette(!pipette);
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (screen.current?.inert) return;
      if (typingRef.current) return; // the text field takes every key
      const target = event.target as Element;
      if (target.closest("dialog")) return; // a dialog over the editor keeps its keys, Escape closing it
      if (event.code === "Space") {
        if (target.closest("input, select, button")) return;
        event.preventDefault();
        return setSpace(event.type === "keydown");
      }
      if (event.type !== "keydown") return;
      const key = event.key.toLowerCase();
      // A text field keeps its own keys, Ctrl ones included.
      if (target.closest("input:not([type=range]), textarea")) return;
      if (event.ctrlKey) {
        const zoomKey = key === "=" || key === "+" || event.code === "NumpadAdd" ? 1
          : key === "-" || event.code === "NumpadSubtract" ? -1
          : event.code === "Digit0" || event.code === "Numpad0" ? 0 : null;
        const action: Record<string, () => unknown> = {
          z: event.shiftKey ? redo : undo,
          y: redo,
          a: () => (tool === "textsel" ? setChosenText(everything(readable().words)) : setSelection(items.map((item) => item.id))),
          d: duplicate,
          // With a selection, the text or the annotations; without, the image.
          c: () => (chosenText?.length ? copyText(chosenText) : selection.length ? copyItems(false) : out("copy")),
          x: () => selection.length && copyItems(true),
          v: paste,
          s: () => (event.altKey ? saveProject() : out(event.shiftKey ? "save_as" : "save")),
          p: print,
          r: () => event.shiftKey && !event.repeat && maskSensitive(),
          enter: () => out("done"),
        };
        // By the key's place as well as its character: Shift turns "]" into "}", and AZERTY types it with AltGr.
        const up = event.code === "BracketRight" || key === "]" || key === "}";
        const down = event.code === "BracketLeft" || key === "[" || key === "{";
        if (up || down) action[key] = () => restack(event.shiftKey ? (up ? "front" : "back") : up ? "forward" : "backward");
        const run = zoomKey !== null ? () => zoomTo(zoomKey ? zoom + zoomKey * ZOOM.step : 1) : action[key];
        if (!run) return;
        event.preventDefault();
        run();
        return;
      }
      if (target.closest("input, select, [popover]")) return;
      // Tab picks a colour, unless a control has the focus: then it moves on. Shift+Tab always moves on,
      // the keyboard's way into the controls.
      if (key === "tab") {
        if (event.shiftKey || target.closest("button")) return;
        event.preventDefault();
        return togglePipette();
      }
      if (trimming && key === "escape") return leaveTrim();
      // Enter on a focused button presses it; anywhere else it applies the crop or the cut.
      if (trimming && key === "enter") return target.closest("button") ? undefined : applyTrim();
      if (key === "escape") {
        if (pipette) return setPipette(false);
        if (draft.current) {
          setItems(current(draft.current.before));
          draft.current = null;
          return setSnap(false);
        }
        setMarked([]);
        setChosenText(null);
        return setSelection([]);
      }
      if (key === "enter") return finishPath(false);
      if (key === "delete" || key === "backspace") return remove();
      const arrows: Record<string, [number, number]> = { arrowleft: [-1, 0], arrowright: [1, 0], arrowup: [0, -1], arrowdown: [0, 1] };
      if (arrows[key]) {
        event.preventDefault();
        const by = event.shiftKey ? 10 : 1;
        return nudge(arrows[key][0] * by, arrows[key][1] * by);
      }
      const digit = /^(Digit|Numpad)([1-6])$/.exec(event.code);
      if (digit) return step(Number(digit[2]) - 1);
      if (event.altKey) return;
      const picked = TOOLS.find((entry) => keyOf(entry.tool).toLowerCase() === key);
      if (picked) choose(picked.tool);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKey);
    };
  });

  const typed = items.find((item) => item.id === typing && (item.kind === "text" || item.kind === "bubble"));
  /** The note being written, and the notes in their numbered order. */
  const noting = items.find((item) => item.id === typing && item.kind === "note");
  const notes = notesOf(items);
  const noteBox = noting && bounds(noting, scale);
  /** Selects a note and brings it to the middle of the view. */
  const showNote = (item: Item) => {
    setSelection([item.id]);
    const f = bounds(item, scale);
    const [s, v] = [stage.current!.getBoundingClientRect(), view.current!.getBoundingClientRect()];
    view.current!.scrollLeft += s.left + (f.x + f.w / 2) * k - (v.left + v.width / 2);
    view.current!.scrollTop += s.top + (f.y + f.h / 2) * k - (v.top + v.height / 2);
  };
  const box = one && bounds(one, scale);
  const cssHeight = base ? base.height * k : 0;
  // The settings sit under the item, or above it when the image ends first.
  const below = box ? (box.y + box.h) * k + 52 < cssHeight : true;
  const cursor = pipette ? "crosshair"
    : gesture.current?.kind === "pan" ? "grabbing"
    : space ? "grab"
    : tool === "text" || tool === "textsel" ? "text"
    : tool === "select" || tool === "eraser" ? "default"
    : "crosshair";
  const capsule = "inline-flex items-center gap-0.5 rounded-full bg-gc-fill p-[3px]";
  const plain = "grid h-7 min-w-7 place-items-center rounded-full text-gc-ink-2 enabled:hover:bg-gc-fill-h enabled:hover:text-gc-ink disabled:opacity-40";
  const on = "grid h-7 min-w-7 place-items-center rounded-full bg-gc-primary text-white";
  const round = "grid size-8 place-items-center rounded-full bg-gc-fill text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink";
  const menu = "rounded-xl bg-(--gc-glass) p-[5px] text-gc-ink shadow-[var(--gc-sh-panel),var(--gc-edge)] backdrop-blur-[28px]";
  const row = "flex h-7 w-full items-center gap-2 rounded-[7px] px-[9px] text-left hover:bg-gc-primary hover:text-white focus-visible:bg-gc-primary focus-visible:text-white";
  const sep = <span className="mx-0.5 h-[18px] w-px bg-gc-line" />;
  const shift = t("key.shift");

  const toolButton = (pick: Tool) => {
    const entry = entryOf(pick);
    return (
      <button
        key={pick}
        aria-pressed={pick === "background" ? panel : tool === pick}
        aria-label={t(entry.label)}
        title={`${t(entry.label)} · ${keyOf(pick)}`}
        onClick={() => choose(pick)}
        style={pick === "emoji" ? ({ anchorName: "--emoji" } as CSSProperties) : undefined}
        className={(pick === "background" ? panel : tool === pick) ? on : plain}
      >
        {entry.icon}
      </button>
    );
  };
  const familyButton = (family: Family) => (
    <span className="inline-flex items-center">
      {toolButton(prefs.families[family])}
      <button
        popoverTarget={`family-${family}`}
        aria-label={t(`editor.${family}`)}
        title={t(`editor.${family}`)}
        style={{ anchorName: `--family-${family}` } as CSSProperties}
        className="grid h-7 w-3.5 place-items-center rounded-full text-gc-muted hover:text-gc-ink"
      >
        {icons.chevron}
      </button>
      <div id={`family-${family}`} popover="auto" role="menu" style={anchoredBelow(`--family-${family}`)} className={`w-[220px] ${menu}`}>
        {FAMILIES[family].map((member) => {
          const entry = entryOf(member);
          const pinned = prefs.pins.includes(member);
          return (
            <div key={member} className="flex items-center gap-0.5">
              <button role="menuitem" popoverTarget={`family-${family}`} popoverTargetAction="hide" onClick={() => choose(member)} className={row}>
                {entry.icon}
                {t(entry.label)}
                <span className="ml-auto text-[12px] opacity-70">{keyOf(member)}</span>
              </button>
              <button
                aria-pressed={pinned}
                aria-label={t(pinned ? "editor.unpin" : "editor.pin")}
                title={t(pinned ? "editor.unpin" : prefs.pins.length < PINS ? "editor.pin" : "editor.pinsFull")}
                disabled={!pinned && prefs.pins.length >= PINS}
                onClick={() => togglePin(member)}
                className={pinned ? "grid size-7 shrink-0 place-items-center rounded-full text-gc-primary-text" : `${plain} w-7 shrink-0`}
              >
                {icons.pin}
              </button>
            </div>
          );
        })}
      </div>
    </span>
  );

  /** The settings of the selected annotation that float next to it. */
  const settings = (item: Item) => {
    const slider = (label: Key, field: "size" | "value", min: number, max: number, stepBy = 1) => (
      <label className="flex items-center gap-1.5 pr-1" title={t(label)}>
        <input
          type="range"
          min={min}
          max={max}
          step={stepBy}
          aria-label={t(label)}
          value={item[field]}
          onPointerDown={slideStart}
          onKeyDown={slideStart}
          onChange={(event) => restyle({ [field]: Number(event.target.value) } as Partial<Item>, false)}
          onPointerUp={slideEnd}
          onKeyUp={slideEnd}
          className="w-20 accent-(--gc-primary-h)"
        />
        <output className="w-6 font-mono text-[12px] text-gc-ink-2 tabular-nums">{item[field]}</output>
      </label>
    );
    const toggle = (label: Key, on: boolean, flip: () => void) => (
      <button aria-pressed={on} onClick={flip} className={`h-7 rounded-full px-2.5 text-[12px] whitespace-nowrap ${on ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "bg-gc-fill text-gc-ink-2 hover:text-gc-ink"}`}>
        {t(label)}
      </button>
    );
    const select = (label: Key, options: { value: string | number; label: string }[], current: string | number, apply: (value: string) => void) => (
      <select
        aria-label={t(label)}
        title={t(label)}
        value={current}
        onChange={(event) => apply(event.target.value)}
        className="h-7 rounded-lg bg-gc-fill px-1.5 text-[12px] text-gc-ink"
      >
        {options.map((option) => (
          <option key={option.value} value={option.value}>
            {option.label}
          </option>
        ))}
      </select>
    );
    const cornerSeg = <Seg small label={t("editor.corners")} options={[0, 1, 2].map((value) => [value, t(`corner.${value}` as Key)])} value={item.corner} onChange={(corner) => restyle({ corner })} />;
    // How a text or a bubble is written: four marks, each drawn the way it writes, and the alignment.
    const writing = [
      <span key="marks" className="inline-flex gap-0.5 rounded-[11px] bg-gc-fill p-[3px]">
        {MARKS.map(({ field, look, keys }) => (
          <button
            key={field}
            aria-label={t(`editor.${field}`)}
            title={keys ? `${t(`editor.${field}`)} · Ctrl ${keys}` : t(`editor.${field}`)}
            aria-pressed={item[field]}
            onClick={() => restyle({ [field]: !item[field] })}
            style={look}
            className={`h-6 min-w-6 rounded-lg px-1.5 text-[12.5px] ${item[field] ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "text-gc-ink-2 hover:bg-gc-fill-h"}`}
          >
            {t(`editor.${field}Mark`)}
          </button>
        ))}
      </span>,
      select("editor.align", ALIGNS.map((align, i) => ({ value: align, label: t(`style.align${3 + i}` as Key) })), item.align, (align) => restyle({ align: align as Align })),
      // The mono styles keep their own typeface.
      ...(isMono(item) ? [] : [select("editor.font", FONTS.map((name) => ({ value: name, label: name })), fontOf(item), (name) => restyle({ font: name }))]),
    ];
    const sizes = (label: Key) =>
      select(label, TEXT_SIZES.map((size) => ({ value: size, label: String(size) })), item.size, (size) => restyle({ size: Number(size) }));
    const colored = COLORED.includes(item.kind) || item.kind === "zoom";
    const parts: ReactNode[] = [];
    if (colored) {
      parts.push(
        <span key="color">
          <button
            popoverTarget="colors"
            aria-label={t(item.kind === "zoom" ? "editor.ring" : "editor.color")}
            title={t(item.kind === "zoom" ? "editor.ring" : "editor.color")}
            className="grid size-7 place-items-center rounded-full hover:bg-gc-fill-h"
            style={{ anchorName: "--colors" } as CSSProperties}
          >
            <span className="size-[18px] rounded-full shadow-[inset_0_0_0_1px_rgba(255,255,255,.35)]" style={{ background: item.color }} />
          </button>
          <div
            id="colors"
            popover="auto"
            style={anchoredBelow("--colors")}
            className={GLASS}
          >
            <ColorPicker
              value={item.color}
              mine={prefs.mine}
              recent={prefs.recent}
              onPick={pickColor}
              onAddMine={addMine}
            />
          </div>
        </span>,
      );
    }
    switch (item.kind) {
      case "rect":
        parts.push(slider("editor.thickness", "size", 1, 20), cornerSeg);
        break;
      case "rectf":
        parts.push(cornerSeg);
        break;
      case "ell":
      case "line":
      case "measure":
      case "pencil":
        parts.push(slider("editor.thickness", "size", 1, 20));
        break;
      case "hl":
        parts.push(slider("editor.thickness", "size", 4, 60));
        break;
      case "arrow":
        parts.push(
          slider("editor.thickness", "size", 1, 20),
          select("editor.arrowStyle", ARROW_STYLES.map((style) => ({ value: style, label: t(`arrow.${style}`) })), item.style, (style) =>
            // Curved bends a straight arrow; straight flattens a bent one.
            restyle({ style, bend: style === "straight" ? 0 : style === "curved" && !item.bend ? Math.hypot(item.x2 - item.x1, item.y2 - item.y1) / 5 : item.bend }),
          ),
        );
        break;
      case "path":
        parts.push(
          slider("editor.thickness", "size", 1, 20),
          toggle("editor.closed", item.closed, () => restyle({ closed: !item.closed })),
          toggle("editor.filled", item.fill, () => restyle({ fill: !item.fill, closed: item.closed || !item.fill })),
        );
        break;
      case "text":
        parts.push(
          sizes("editor.size"),
          select("editor.textStyle", TEXT_STYLES.map((style) => ({ value: style, label: t(`textStyle.${style}`) })), item.style, (style) => restyle({ style })),
          ...writing,
        );
        break;
      case "bubble":
        parts.push(sizes("editor.size"), slider("editor.border", "value", 1, 8), cornerSeg, ...writing);
        break;
      case "count":
        parts.push(
          slider("editor.size", "size", 16, 64),
          <Seg small label={t("editor.numbering")} options={[[false, "1 2 3"], [true, "A B C"]]} value={item.letters} onChange={(letters) => restyle({ letters })} />,
          <label key="start" className="flex items-center gap-1 text-[12px] text-gc-ink-2" title={t("editor.start")}>
            {t("editor.start")}
            <input
              type="number"
              min={0}
              max={999}
              aria-label={t("editor.start")}
              value={item.value}
              onChange={(event) => restyle({ value: clamp(Math.round(Number(event.target.value)) || 0, 0, 999) })}
              className="h-7 w-12 rounded-lg bg-gc-fill px-1.5 font-mono text-[12px] text-gc-ink"
            />
          </label>,
        );
        break;
      case "mask":
        parts.push(
          <Seg small label={t("editor.maskMode")} options={MASK_MODES.map((mode) => [mode as string, t(`mask.${mode}`)])} value={item.style} onChange={(style) => restyle({ style })} />,
          ...(item.style === "black" ? [] : [slider("editor.strength", "value", 1, 10)]),
        );
        break;
      case "spot":
        parts.push(
          <Seg small label={t("editor.spotShape")} options={SPOT_SHAPES.map((shape) => [shape as string, t(shape === "rect" ? "editor.rect" : "editor.ell")])} value={item.style === "ellipse" ? "ellipse" : "rect"} onChange={(style) => restyle({ style })} />,
          slider("editor.darkness", "value", 10, 90, 5),
        );
        break;
      case "zoom":
        parts.push(slider("editor.magnify", "value", 1.5, 5, 0.5));
        break;
    }
    if (shadowable(item)) parts.push(toggle("editor.shadow", item.shadow, () => restyle({ shadow: !item.shadow })));
    return parts.map((part, index) => (
      <span key={index} className="contents">
        {part}
      </span>
    ));
  };

  /** Where the text field sits over a text or a bubble being typed, and how it looks. */
  const fieldStyle = (item: Item): CSSProperties => {
    const layout = textLayout(item, scale);
    const c = centre(layout.box);
    const [left, top] = [(layout.box.x + layout.pad.x) * k, (layout.box.y + layout.pad.y) * k];
    return {
      left,
      top,
      minWidth: item.size * scale * k * 0.34,
      // Given a width, the field wraps its lines as the canvas does: at the spaces, or inside a word too long.
      ...(layout.wrap ? { width: layout.wrap * k, whiteSpace: "pre-wrap", overflowWrap: "anywhere" } : {}),
      color: item.kind === "bubble" ? "#161618" : item.style === "fill" ? "#ffffff" : item.color,
      caretColor: item.kind === "bubble" ? "#161618" : item.style === "fill" ? "#ffffff" : item.color,
      font: font(layout.size * k, layout.mono, item.bold, item.italic, layout.family),
      textAlign: item.align,
      textDecorationLine: [item.underline && "underline", item.strike && "line-through"].filter(Boolean).join(" ") || "none",
      lineHeight: LINE,
      transform: item.rot ? `rotate(${item.rot}rad)` : undefined,
      transformOrigin: `${c.x * k - left}px ${c.y * k - top}px`,
    };
  };

  const history = (
    <div className={capsule}>
      <button aria-label={t("editor.undo")} title={`${t("editor.undo")} · Ctrl Z`} disabled={!past.length} onClick={undo} className={plain}>
        {icons.undo}
      </button>
      <button aria-label={t("editor.redo")} title={`${t("editor.redo")} · Ctrl ${shift} Z`} disabled={!future.length} onClick={redo} className={plain}>
        {icons.redo}
      </button>
      <button aria-label={t("editor.revert")} title={t("editor.revert")} disabled={!revertible} onClick={revert} className={plain}>
        {icons.previous}
      </button>
    </div>
  );
  const numberField = "h-7 w-[60px] rounded-full bg-transparent px-2 font-mono text-[12px] text-gc-ink tabular-nums hover:bg-gc-fill-h";
  /** The bar while cropping or cutting: the mode, the crop's proportions and size, then turn, flip and resize. */
  const trimBar = (
    <>
      <div role="group" aria-label={t("editor.trim")} className={capsule}>
        {(["crop", "cut"] as Tool[]).map((mode) => (
          <button
            key={mode}
            aria-pressed={tool === mode}
            title={`${t(entryOf(mode).label)} · ${keyOf(mode)}`}
            onClick={() => choose(mode)}
            className={`flex h-7 items-center gap-1.5 rounded-full px-2.5 text-[13px] font-[550] ${tool === mode ? "bg-gc-primary text-white" : "text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"}`}
          >
            {entryOf(mode).icon}
            {t(entryOf(mode).label)}
          </button>
        ))}
      </div>
      {crop && (
        <div className={capsule}>
          <select
            aria-label={t("editor.ratio")}
            title={t("editor.ratio")}
            value={ratio}
            onChange={(event) => reratio(event.target.value as Ratio)}
            className="h-7 rounded-full bg-transparent px-2 text-[12px] text-gc-ink hover:bg-gc-fill-h"
          >
            {RATIOS.map((option) => (
              <option key={option} value={option}>
                {option === "free" ? t("editor.free") : portrait ? option.split(":").reverse().join(":") : option}
              </option>
            ))}
          </select>
          <input type="number" min={MIN} aria-label={t("editor.width")} title={t("editor.width")} value={Math.round(crop.w)} onChange={(event) => resizeCrop("w", Number(event.target.value))} className={numberField} />
          <button
            aria-label={t("editor.swap")}
            title={t("editor.swap")}
            onClick={() => {
              setPortrait(!portrait);
              setCrop(limited({ x: crop.x + (crop.w - crop.h) / 2, y: crop.y + (crop.h - crop.w) / 2, w: crop.h, h: crop.w }));
            }}
            className={plain}
          >
            {icons.swap}
          </button>
          <input type="number" min={MIN} aria-label={t("editor.height")} title={t("editor.height")} value={Math.round(crop.h)} onChange={(event) => resizeCrop("h", Number(event.target.value))} className={numberField} />
          {sep}
          <span
            className="ml-1 size-4 shrink-0 rounded-full shadow-[inset_0_0_0_1px_var(--gc-line)]"
            style={{ background: prefs.fill === "color" ? cssColor(found) : CHECKER }}
          />
          <select
            aria-label={t("editor.fill")}
            title={t("editor.fill")}
            value={prefs.fill}
            onChange={(event) => updatePrefs((now) => ({ ...now, fill: event.target.value as Prefs["fill"] }))}
            className="h-7 rounded-full bg-transparent px-2 text-[12px] text-gc-ink hover:bg-gc-fill-h"
          >
            <option value="color">{t("editor.fillColor")}</option>
            <option value="none">{t("editor.fillNone")}</option>
          </select>
        </div>
      )}
      <div className={capsule}>
        <button aria-label={t("editor.turnLeft")} title={t("editor.turnLeft")} disabled={!scene} onClick={() => scene && reshape(turnedLeft(scene, items))} className={plain}>
          {icons.rotate}
        </button>
        <button aria-label={t("editor.flip")} title={t("editor.flip")} disabled={!scene} onClick={() => scene && reshape(flipped(scene, items))} className={plain}>
          {icons.flip}
        </button>
        <button
          popoverTarget="resize"
          title={t("editor.imageSize")}
          disabled={!base}
          style={{ anchorName: "--resize" } as CSSProperties}
          className="flex h-7 items-center gap-1 rounded-full px-2 font-mono text-[12px] text-gc-ink-2 tabular-nums enabled:hover:bg-gc-fill-h enabled:hover:text-gc-ink disabled:opacity-40"
        >
          {base && `${base.width} × ${base.height} px`}
          {icons.chevron}
        </button>
        <div
          id="resize"
          ref={resizeMenu}
          popover="auto"
          style={anchoredBelow("--resize")}
          className={GLASS}
        >
          {base && (
            <ResizeDialog
              key={`${base.width}x${base.height}`}
              width={base.width}
              height={base.height}
              onApply={(w, h, flat) => {
                resizeMenu.current?.hidePopover();
                if (scene) reshape(resized(scene, items, w, h, flat));
              }}
              onCancel={() => resizeMenu.current?.hidePopover()}
            />
          )}
        </div>
      </div>
      {history}
    </>
  );

  // No frame around an annotation being drawn: it shows once the pointer is released.
  const outlined = active && gesture.current?.kind === "draw" ? [] : chosen.filter((item) => !(one && ["line", "arrow", "measure", "path"].includes(item.kind)));
  const flagged = items.filter((item) => item.id === hover || marked.includes(item.id));

  return (
    <Glass thickness="thick" className="h-full">
      <div ref={screen} className="gc-screen flex h-full flex-col">
        <header data-tauri-drag-region className="flex items-start gap-2 border-b border-gc-line px-[11px] py-[9px]">
          {/* The tools go to a second line when the window is narrow; the actions stay on the first one. */}
          <div data-tauri-drag-region className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
            {trimming ? trimBar : (
            <>
            <div className={capsule}>
              {toolButton("crop")}
              {toolButton("image")}
              <button aria-label={t("editor.addCapture")} title={t("editor.addCapture")} disabled={!base} onClick={addCapture} className={plain}>
                {icons.addCapture}
              </button>
              {toolButton("background")}
            </div>
            <div className={capsule}>
              {toolButton("select")}
              {familyButton("shapes")}
              {familyButton("lines")}
              {sep}
              {(["text", "bubble", "count", "emoji"] as Tool[]).map(toolButton)}
              {sep}
              {(["pencil", "hl", "textsel", "eraser"] as Tool[]).map(toolButton)}
              {sep}
              <span className="inline-flex items-center">
                {toolButton("mask")}
                <button
                  popoverTarget="mask-modes"
                  aria-label={t("editor.maskMode")}
                  title={t("editor.maskMode")}
                  style={{ anchorName: "--mask-modes" } as CSSProperties}
                  className="grid h-7 w-3.5 place-items-center rounded-full text-gc-muted hover:text-gc-ink"
                >
                  {icons.chevron}
                </button>
                <div id="mask-modes" popover="auto" role="menu" style={anchoredBelow("--mask-modes")} className={`w-[220px] ${menu}`}>
                  {MASK_MODES.map((style) => {
                    const current = (prefs.tools.mask?.style ?? "pixels") === style;
                    const pick = () => {
                      remember("mask", { style });
                      // The menu switches every mask of the capture at once; the floating settings switch one.
                      if (items.some((item) => item.kind === "mask" && item.style !== style)) {
                        commit(items.map((item) => (item.kind === "mask" ? { ...item, style } : item)));
                      }
                      choose("mask");
                    };
                    return (
                      <button key={style} role="menuitemradio" aria-checked={current} popoverTarget="mask-modes" popoverTargetAction="hide" onClick={pick} className={row}>
                        {t(`mask.${style}`)}
                        {current && <span className="ml-auto">✓</span>}
                      </button>
                    );
                  })}
                </div>
              </span>
              <button aria-label={t("editor.sensitive")} title={`${t("editor.sensitive")} · Ctrl ${shift} R`} disabled={!base} onClick={maskSensitive} className={plain}>
                {icons.sensitive}
              </button>
              {(["spot", "zoom"] as Tool[]).map(toolButton)}
              {sep}
              {toolButton("note")}
            </div>
            {prefs.pins.length > 0 && (
              <div className={capsule} aria-label={t("editor.pinned")}>
                {prefs.pins.map(toolButton)}
              </div>
            )}
            {history}
            <div className={capsule}>
              <button
                popoverTarget="current-color"
                aria-label={t("editor.color")}
                title={t("editor.color")}
                style={{ anchorName: "--current-color" } as CSSProperties}
                className="grid size-7 place-items-center rounded-full hover:bg-gc-fill-h"
              >
                <span className="size-[16px] rounded-full shadow-[inset_0_0_0_1px_rgba(255,255,255,.35)]" style={{ background: prefs.color }} />
              </button>
              <div
                id="current-color"
                popover="auto"
                style={anchoredBelow("--current-color")}
                className={GLASS}
              >
                {!one && (
                  <ColorPicker
                    value={prefs.color}
                    mine={prefs.mine}
                    recent={prefs.recent}
                    onPick={pickColor}
                    onAddMine={addMine}
                  />
                )}
              </div>
              <button
                aria-pressed={pipette}
                title={t(pipette ? "editor.pickerCopy" : "editor.pickerHint")}
                onClick={togglePipette}
                className={`flex h-7 items-center gap-1.5 rounded-full px-2 font-mono text-[12px] tabular-nums ${pipette ? "bg-gc-primary text-white" : "text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"}`}
              >
                {icons.picker}
                {pipette && aim ? aim.hex : rgbOf(prefs.color).toUpperCase()}
                <span className="rounded-[4px] px-1 text-[10.5px] opacity-70 shadow-[inset_0_0_0_1px_currentColor]">Tab</span>
              </button>
            </div>
            </>
            )}
          </div>
          <div className="flex shrink-0 items-center gap-2">
            {trimming ? (
              <>
                <button
                  title={t("key.escape")}
                  onClick={leaveTrim}
                  className="h-7 rounded-full bg-gc-fill px-3 text-[13px] font-[550] text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"
                >
                  {t("editor.cancel")}
                </button>
                <button
                  title={t("key.enter")}
                  disabled={!result}
                  onClick={applyTrim}
                  className="h-7 rounded-full bg-gc-primary px-3 text-[13px] font-[550] text-white shadow-[0_2px_6px_-1px_rgba(4,24,85,.28),inset_0_6px_14px_0_var(--gc-glow)] enabled:hover:bg-(--gc-primary-h) disabled:opacity-40"
                >
                  {t("editor.apply")}
                </button>
              </>
            ) : (
              <>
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
              </>
            )}
            <span className="mx-1 h-[18px] w-px bg-gc-line" />
            <WindowButtons className={plain} maximized={maximized} />
          </div>
          <div id="emoji-picker" ref={emojiMenu} popover="auto" style={anchoredBelow("--emoji")} className={GLASS}>
            <EmojiPicker recent={prefs.emojis} onPick={placeEmoji} />
          </div>
          <input
            ref={fileInput}
            type="file"
            accept="image/png,image/jpeg,image/webp,image/avif,image/bmp,image/gif"
            hidden
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) placePicture(file);
            }}
          />
        </header>

        <div className="flex min-h-0 flex-1">
        {panel && (
          <StylePanel
            onSaveError={fail("background")}
            look={look}
            presetId={presetId}
            onLook={(next, id) => {
              if (next && scene && !layout(scene.base.width, scene.base.height, next, lookScale, next.balance ? balanced(scene.pixels) : undefined)) {
                setStatus({ text: t("editor.lookTooLarge"), error: true });
                return false;
              }
              setLook(next);
              if (id !== undefined) setPresetId(id);
              return true;
            }}
            mine={prefs.mine}
            recent={prefs.recent}
            onAddMine={addMine}
          />
        )}
        <div
          ref={view}
          className="relative min-w-0 flex-1 overflow-hidden bg-black/20"
          style={{ cursor }}
          onPointerDown={onDown}
          onPointerMove={onMove}
          onPointerUp={onUp}
          onPointerCancel={onUp}
          onPointerLeave={() => setAim(null)}
          onDragOver={onDragOver}
          onDragLeave={(event) => !view.current!.contains(event.relatedTarget as Node) && setDropSide(null)}
          onDrop={onDrop}
          onDoubleClick={(event) => {
            if (!stage.current || tilted) return;
            if (draft.current) return finishPath(false);
            const target = under(point(event)).find((item) => item.kind === "text" || item.kind === "bubble" || item.kind === "note");
            if (target && tool !== "eraser") startTyping(target.id, items);
          }}
        >
          {failed && <p className="grid h-full place-items-center text-[14px] text-gc-muted">{t("editor.unreadable")}</p>}
          {empty && (
            <div className="grid h-full place-items-center p-9">
              <div
                data-drop-zone
                className={`flex size-full max-h-[420px] max-w-[640px] flex-col items-center justify-center gap-3 rounded-2xl border-2 border-dashed text-center transition-colors ${hovered ? "border-gc-primary bg-gc-primary/10" : "border-gc-line"}`}
              >
                <span className="text-gc-ink-2 [&_svg]:size-8">{icons.image}</span>
                <p className="text-[16px] font-[600] text-gc-ink">{t("editor.dropHere")}</p>
                <p className="text-[13px] text-gc-muted">{t("editor.dropHint")}</p>
                <div className="mt-2 flex gap-2">
                  <button
                    onClick={() => fill("file")}
                    className="h-8 rounded-full bg-gc-primary px-4 text-[13px] font-[550] text-white shadow-[0_2px_6px_-1px_rgba(4,24,85,.28),inset_0_6px_14px_0_var(--gc-glow)] hover:bg-(--gc-primary-h)"
                  >
                    {t("editor.openFile")}
                  </button>
                  <button
                    onClick={() => fill("clipboard")}
                    className="h-8 rounded-full bg-gc-fill px-4 text-[13px] font-[550] text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"
                  >
                    {t("editor.paste")}
                  </button>
                </div>
              </div>
            </div>
          )}
          {base && (
            <div className="grid min-h-full w-max min-w-full place-items-center" style={{ padding: pad }}>
              <div
                className="relative shadow-[0_10px_30px_rgba(0,0,0,.25)]"
                // A checkerboard shows through what is transparent: the area a joined image left empty, a transparent look.
                style={{ width: outerW * k, height: outerH * k, background: CHECKER }}
              >
                {crop && (
                  // Behind the image: what fills the crop past it.
                  <div
                    className="absolute"
                    style={{ left: crop.x * k, top: crop.y * k, width: crop.w * k, height: crop.h * k, background: prefs.fill === "color" ? cssColor(found) : CHECKER }}
                  />
                )}
                <canvas ref={canvas} width={outerW} height={outerH} className="relative block size-full" />
                {/* The capture's place, inside its look: what follows is drawn in the capture's coordinates. */}
                <div ref={stage} className={`absolute ${tilted ? "invisible" : ""}`} style={{ left: ox * k, top: oy * k, width: base.width * k, height: cssHeight }}>
                {crop && (
                  <>
                    <div
                      className="pointer-events-none absolute shadow-[0_0_0_9999px_rgba(13,13,17,.55)] outline outline-1 outline-white/90"
                      style={{ left: crop.x * k, top: crop.y * k, width: crop.w * k, height: crop.h * k, background: THIRDS }}
                    />
                    {CROP_HANDLES.map(([key, fx, fy]) => (
                      <span
                        key={key}
                        onPointerDown={(event) => onTrimHandle(event, key)}
                        className="absolute size-2.5 -translate-1/2 rounded-full bg-white shadow-[0_0_0_2px_var(--gc-primary-h)]"
                        style={{ left: (crop.x + crop.w * fx) * k, top: (crop.y + crop.h * fy) * k, cursor: `${key}-resize` }}
                      />
                    ))}
                  </>
                )}
                {band &&
                  (() => {
                    const across = band.dir === "h";
                    const [a, b, middle] = [band.a * k, band.b * k, ((band.a + band.b) / 2) * k];
                    const [w, h] = [base.width * k, cssHeight];
                    const handles: [string, number, number][] = across
                      ? [["a", w / 2, a], ["b", w / 2, b], ["flip", 0, middle], ["flip", w, middle]]
                      : [["a", a, h / 2], ["b", b, h / 2], ["flip", middle, 0], ["flip", middle, h]];
                    return (
                      <>
                        <div
                          className={`pointer-events-none absolute border-dashed border-[#ff4f8b] ${across ? "border-y-[1.5px]" : "border-x-[1.5px]"}`}
                          style={{
                            ...(across ? { left: 0, top: a, width: w, height: b - a } : { left: a, top: 0, width: b - a, height: h }),
                            background: "repeating-linear-gradient(135deg, rgba(255, 79, 139, .32) 0 6px, transparent 6px 12px)",
                          }}
                        />
                        {handles.map(([key, x, y], index) => (
                          <span
                            key={index}
                            title={key === "flip" ? t("editor.turnStrip") : undefined}
                            onPointerDown={(event) => onTrimHandle(event, key)}
                            className="absolute size-2.5 -translate-1/2 rounded-full bg-white shadow-[0_0_0_2px_var(--gc-primary-h)]"
                            style={{ left: x, top: y, cursor: key === "flip" ? "pointer" : across ? "ns-resize" : "ew-resize" }}
                          />
                        ))}
                      </>
                    );
                  })()}
                {typing === null &&
                  outlined.map((item) => {
                    // A highlighter's frame is the line through its middle: its outline takes the band's height.
                    let f = frame(item, scale);
                    if (item.kind === "hl") f = { ...f, y: f.y - (item.size * scale) / 2, h: f.h + item.size * scale };
                    return (
                      <div
                        key={item.id}
                        className="pointer-events-none absolute outline outline-1 outline-(--gc-primary-h)"
                        style={{ left: f.x * k - 3, top: f.y * k - 3, width: f.w * k + 6, height: f.h * k + 6, transform: `rotate(${item.rot}rad)` }}
                      />
                    );
                  })}
                {flagged.map((item) => {
                  const f = bounds(item, scale);
                  return (
                    <div
                      key={item.id}
                      className="pointer-events-none absolute rounded-[3px] outline-2 outline-gc-record outline-dashed"
                      style={{ left: f.x * k - 3, top: f.y * k - 3, width: f.w * k + 6, height: f.h * k + 6 }}
                    />
                  );
                })}
                {guides && (
                  <>
                    {guides.xs.map((x) => (
                      <div key={`x${x}`} className="pointer-events-none absolute top-0 w-px bg-[#ff4f8b]" style={{ left: x * k, height: cssHeight }} />
                    ))}
                    {guides.ys.map((y) => (
                      <div key={`y${y}`} className="pointer-events-none absolute left-0 h-px bg-[#ff4f8b]" style={{ top: y * k, width: base.width * k }} />
                    ))}
                  </>
                )}
                {dropSide && (
                  // Where a dropped image joins: a band along that side, its quarter of the image.
                  <div
                    className="pointer-events-none absolute grid place-items-center border-2 border-dashed border-(--gc-primary-h) bg-(--gc-primary-h)/20"
                    style={{
                      left: dropSide === "right" ? base.width * k * 0.75 : 0,
                      top: dropSide === "bottom" ? cssHeight * 0.75 : 0,
                      width: dropSide === "left" || dropSide === "right" ? base.width * k * 0.25 : base.width * k,
                      height: dropSide === "top" || dropSide === "bottom" ? cssHeight * 0.25 : cssHeight,
                    }}
                  >
                    <span className="rounded-full bg-gc-primary px-2.5 py-1 text-[12.5px] font-[550] whitespace-nowrap text-white">{t(`editor.join.${dropSide}` as Key)}</span>
                  </div>
                )}
                {/* The text selection: over the image, never in it. */}
                {chosenText &&
                  words.current &&
                  bands(readable().words, chosenText, 0.1).map((box, i) => (
                    <div
                      key={i}
                      data-text-selection
                      className="pointer-events-none absolute rounded-[2px] bg-gc-primary/35"
                      style={{ left: box.x * k, top: box.y * k, width: box.w * k, height: box.h * k }}
                    />
                  ))}
                {marquee && (
                  <div
                    className="pointer-events-none absolute border border-dashed border-(--gc-primary-h) bg-(--gc-primary-h)/10"
                    style={{ left: marquee.x * k, top: marquee.y * k, width: marquee.w * k, height: marquee.h * k }}
                  />
                )}
                {snap && draft.current && (
                  <span
                    className="pointer-events-none absolute size-4 -translate-1/2 rounded-full shadow-[0_0_0_2px_var(--gc-primary-h)]"
                    style={{ left: items.find((item) => item.id === draft.current!.id)!.points[0].x * k, top: items.find((item) => item.id === draft.current!.id)!.points[0].y * k }}
                  />
                )}
                {one && !active && typing === null &&
                  handlesOf(one, scale, 22 / k).map(({ key, p }) => (
                    <span
                      key={key}
                      title={key === "rot" ? `${t("editor.rotate")} · ${shift} 15°` : undefined}
                      onPointerDown={(event) => onHandle(event, one, key)}
                      className={`absolute size-2.5 -translate-1/2 rounded-full bg-white shadow-[0_0_0_2px_var(--gc-primary-h)] ${key === "rot" ? "cursor-grab" : "cursor-move"}`}
                      style={{ left: p.x * k, top: p.y * k }}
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
                      const mark = event.ctrlKey && !event.altKey && !event.shiftKey ? MARK_KEYS[event.key.toLowerCase()] : undefined;
                      if (mark) {
                        // The typing's commit, at its end, takes the change with the text.
                        event.preventDefault();
                        const change = { [mark]: !typed[mark] };
                        remember(typed.kind, change);
                        setItems(items.map((item) => (item.id === typed.id ? { ...typed, ...change } : item)));
                        return;
                      }
                      if (event.key === "Escape" || (event.key === "Enter" && event.ctrlKey)) {
                        event.preventDefault();
                        endTyping();
                      }
                    }}
                    onBlur={endTyping}
                    className="absolute resize-none overflow-hidden border-0 bg-transparent p-0 whitespace-pre outline outline-1 outline-(--gc-primary-h) [field-sizing:content]"
                    style={fieldStyle(typed)}
                  />
                )}
                {noting && noteBox && (
                  // The note is written under its mark; Enter keeps it, Shift+Enter goes to the next line.
                  <div
                    onPointerDown={(event) => event.stopPropagation()}
                    className="absolute z-10 w-[260px] rounded-xl bg-(--gc-glass) p-2 shadow-[var(--gc-sh-panel),var(--gc-edge)] backdrop-blur-[28px]"
                    style={{ left: noteBox.x * k, top: (noteBox.y + noteBox.h) * k + 8, cursor: "default" }}
                  >
                    <textarea
                      ref={field}
                      value={noting.text}
                      rows={2}
                      aria-label={`${t("editor.note")} ${notes.indexOf(noting) + 1}`}
                      placeholder={t("editor.notePlaceholder")}
                      onChange={(event) => setItems(items.map((item) => (item.id === noting.id ? { ...noting, text: event.target.value } : item)))}
                      onKeyDown={(event) => {
                        event.stopPropagation();
                        if (event.nativeEvent.isComposing) return;
                        if (event.key === "Escape" || (event.key === "Enter" && !event.shiftKey)) {
                          event.preventDefault();
                          endTyping();
                        }
                      }}
                      onBlur={endTyping}
                      className="block max-h-40 min-h-12 w-full resize-none rounded-lg bg-gc-fill px-2 py-1.5 text-[13px] text-gc-ink outline-none [field-sizing:content]"
                    />
                    <p className="mt-1 px-0.5 text-[11.5px] text-gc-muted">{t("editor.noteHint")}</p>
                  </div>
                )}
                {one && box && !active && !noting && (
                  <div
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
                    {settings(one)}
                    {sep}
                    <button aria-label={t("editor.duplicate")} title={`${t("editor.duplicate")} · Ctrl D`} onClick={duplicate} className={plain}>
                      {icons.duplicate}
                    </button>
                    {(
                      [
                        ["forward", "Ctrl ]"],
                        ["backward", "Ctrl ["],
                        ["front", `Ctrl ${shift} ]`],
                        ["back", `Ctrl ${shift} [`],
                      ] as const
                    ).map(([how, keys]) => (
                      <button
                        key={how}
                        aria-label={t(`editor.${how}`)}
                        title={`${t(`editor.${how}`)} · ${keys}\n${t("editor.stackHint")}`}
                        onClick={() => restack(how)}
                        className={plain}
                      >
                        {icons[how]}
                      </button>
                    ))}
                    <button aria-label={t("editor.delete")} title={`${t("editor.delete")} · ${t("key.delete")}`} onClick={remove} className={plain}>
                      {icons.trash}
                    </button>
                  </div>
                )}
                </div>
              </div>
            </div>
          )}
        </div>
        {notes.length > 0 && !trimming && (
          <aside aria-label={t("editor.notes")} className="flex w-[272px] shrink-0 flex-col border-l border-gc-line">
            <h2 className="flex items-center gap-1.5 px-3 pt-3 pb-2 text-[12.5px] font-[650] text-gc-ink">
              {t("editor.notes")}
              <span className="font-mono font-normal text-gc-muted tabular-nums">{notes.length}</span>
            </h2>
            <div className="px-3 pb-2">
              <Seg
                small
                label={t("editor.notesShown")}
                value={noteFilter}
                onChange={setNoteFilter}
                options={[
                  ["open", `${t("editor.notesOpen")} ${notes.filter((note) => note.state !== "done").length}`],
                  ["done", `${t("editor.notesDone")} ${notes.filter((note) => note.state === "done").length}`],
                  ["all", `${t("editor.notesAll")} ${notes.length}`],
                ]}
              />
            </div>
            <ol className="min-h-0 flex-1 overflow-y-auto px-1.5 pb-2">
              {notes.map((note, index) => ({ note, n: index + 1 })).filter(({ note }) => noteFilter === "all" || (note.state === "done") === (noteFilter === "done")).map(({ note, n }) => (
                <li key={note.id} className={`flex flex-wrap items-start gap-1 rounded-lg p-1 ${selection.includes(note.id) ? "bg-gc-fill-h" : "hover:bg-gc-fill"}`}>
                  <button onClick={() => showNote(note)} className="flex min-h-7 min-w-0 flex-1 items-start gap-2 rounded-md p-0.5 text-left">
                    <span className={`mt-px grid size-5 shrink-0 place-items-center rounded-full text-[11px] font-bold text-white ${note.state === "done" ? "opacity-50" : ""}`} style={{ background: note.color }}>
                      {n}
                    </span>
                    <span className="min-w-0 flex-1 pt-px text-[12.5px] break-words whitespace-pre-wrap">
                      <span className={note.text ? (note.state === "done" ? "text-gc-ink-2" : "text-gc-ink") : "text-gc-muted italic"}>{note.text || t("editor.notePlaceholder")}</span>
                      {note.reply && (
                        <span className="mt-1 block text-[12px] font-[450] text-gc-ink-2">
                          <span className="font-[650]">{t("editor.noteReply")}</span> {note.reply}
                        </span>
                      )}
                    </span>
                  </button>
                  <button
                    aria-label={t(note.state === "done" ? "editor.noteReopen" : "editor.noteDone")}
                    title={t(note.state === "done" ? "editor.noteReopen" : "editor.noteDone")}
                    onClick={() => markNote(note)}
                    className={`${plain} shrink-0 ${note.state === "done" ? "text-gc-success" : ""}`}
                  >
                    {note.state === "done" ? icons.undo : icons.check}
                  </button>
                  <button
                    aria-label={t("editor.noteEdit")}
                    title={t("editor.noteEdit")}
                    onClick={() => {
                      showNote(note);
                      startTyping(note.id, items);
                    }}
                    className={`${plain} shrink-0`}
                  >
                    {icons.pencil}
                  </button>
                  <button
                    aria-label={t("editor.delete")}
                    title={t("editor.delete")}
                    onClick={() => {
                      commit(items.filter((item) => item.id !== note.id));
                      setSelection(selection.filter((id) => id !== note.id));
                    }}
                    className={`${plain} shrink-0`}
                  >
                    {icons.trash}
                  </button>
                  {note.after > 0 && base && feedback.current > 0 && (
                    <div className="basis-full pl-7">
                      <BeforeAfter base={base} note={note} n={n} feedback={feedback.current} onMark={() => markNote(note)} />
                    </div>
                  )}
                </li>
              ))}
            </ol>
            <div className="border-t border-gc-line p-2.5">
              <button
                title={t(agents ? "editor.sendToAgentHint" : "editor.copyForAgentHint")}
                disabled={!base}
                onClick={copyForAgent}
                className="h-8 w-full rounded-full bg-gc-primary px-3 text-[13px] font-[550] text-white shadow-[0_2px_6px_-1px_rgba(4,24,85,.28),inset_0_6px_14px_0_var(--gc-glow)] enabled:hover:bg-(--gc-primary-h) disabled:opacity-40"
              >
                {t(agents ? "editor.sendToAgent" : "editor.copyForAgent").replace("{n}", String(notes.length))}
              </button>
            </div>
          </aside>
        )}
        </div>
        {pipette && aim && (
          <div className="pointer-events-none fixed z-20 grid gap-1 text-center" style={{ left: aim.cx + 18, top: aim.cy + 18 }}>
            <canvas ref={loupe} width={112} height={112} className="size-28 rounded-full shadow-[0_0_0_2px_#fff,var(--gc-sh-panel)]" />
            <span className="rounded-full bg-(--gc-glass) px-2 font-mono text-[11.5px] text-gc-ink backdrop-blur-[28px]">{aim.hex}</span>
          </div>
        )}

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
              id="zoom"
              popover="auto"
              role="menu"
              // Opens above the zoom button: a popover sits in the middle of the window unless anchored.
              style={{ positionAnchor: "--zoom", inset: "auto", bottom: "anchor(top)", left: "anchor(left)", margin: "0 0 6px" } as CSSProperties}
              className={`w-[200px] ${menu}`}
            >
              {(
                [
                { label: t("editor.zoomIn"), keys: "Ctrl +", run: () => zoomTo(zoom + ZOOM.step) },
                { label: t("editor.zoomOut"), keys: "Ctrl -", run: () => zoomTo(zoom - ZOOM.step) },
                { label: t("editor.fit"), run: fitZoom },
                ...ZOOM.levels.map((level) => ({ label: `${level * 100} %`, keys: level === 1 ? "Ctrl 0" : undefined, run: () => zoomTo(level) })),
                ] as { label: string; keys?: string; run: () => void }[]
              ).map((entry) => (
                <button key={entry.label} role="menuitem" popoverTarget="zoom" popoverTargetAction="hide" onClick={() => entry.run()} className={row}>
                  {entry.label}
                  {entry.keys && <span className="ml-auto text-[12px] text-gc-muted">{entry.keys}</span>}
                </button>
              ))}
            </div>
          </div>
          {trimming ? (
            <label className="flex items-center gap-2 text-[12.5px] font-medium text-gc-ink">
              <input
                type="checkbox"
                checked={prefs.magnet}
                onChange={(event) => updatePrefs((now) => ({ ...now, magnet: event.target.checked }))}
                className="accent-(--gc-primary-h)"
              />
              {t("editor.magnet")}
              <span className="rounded-[4px] px-1 text-[10.5px] text-gc-ink-2 shadow-[inset_0_0_0_1px_currentColor]">{t("editor.altInverts")}</span>
            </label>
          ) : (
          <button
            title={t("editor.dragHint")}
            disabled={!base}
            onPointerDown={(event) => event.button === 0 && out("drag")}
            className="inline-flex h-7 cursor-grab items-center gap-2 rounded-full bg-gc-fill px-3 text-[12px] font-[550] text-gc-ink-2 hover:bg-gc-fill-h"
          >
            {icons.grip}
            {t("editor.drag")}
          </button>
          )}
          <div className="flex items-center justify-end gap-1.5">
            {dressed && look && look.tilt !== "none" && isKind(tool) && (
              // One draws flat: the tilt is put on the image as it leaves.
              <span className="mr-1 flex h-6 items-center rounded-full bg-gc-fill px-2.5 text-[12px] font-[550] whitespace-nowrap text-gc-ink-2 shadow-[inset_0_0_0_1px_var(--gc-line)]">
                {t("editor.tiltBadge")}
              </span>
            )}
            {status && (
              <span role="status" className={`mr-1 text-[12.5px] ${status.error ? "text-gc-record" : "text-gc-muted"}`}>
                {status.text}
              </span>
            )}
            {/* The size after the crop or the cut, down here: the top bar keeps its height while a frame is dragged. */}
            {trimming ? (
              result && (
                <span className="flex h-8 items-center font-mono text-[12px] text-gc-ink-2 tabular-nums">
                  {t("editor.result")} {result.w} × {result.h} px
                </span>
              )
            ) : (
              <>
              <button aria-label={t("editor.saveProject")} title={`${t("editor.saveProject")} · Ctrl Alt S`} disabled={!base} onClick={saveProject} className={round}>
                {icons.project}
              </button>
              <button aria-label={t("thumb.copy")} title={`${t("thumb.copy")} · Ctrl C`} disabled={!base} onClick={() => out("copy")} className={round}>
                {icons.copy}
              </button>
              <button aria-label={t("thumb.save")} title={`${t("thumb.save")} · Ctrl S`} disabled={!base} onClick={() => out("save")} className={round}>
                {icons.save}
              </button>
              <span className="flex h-8 items-center rounded-full bg-gc-fill" style={{ anchorName: "--last-action" } as CSSProperties}>
                <button disabled={!base} onClick={() => out(last)} className="h-8 rounded-l-full pr-2 pl-3 text-[12.5px] font-[550] text-gc-ink enabled:hover:bg-gc-fill-h disabled:opacity-40">
                  {t(closes ? (last === "copy" ? "editor.copyClose" : "editor.saveClose") : last === "copy" ? "thumb.copy" : "thumb.save")}
                </button>
                <button aria-label={t("editor.lastAction")} title={t("editor.lastAction")} popoverTarget="last-action" className="grid h-8 w-7 place-items-center rounded-r-full text-gc-ink-2 hover:bg-gc-fill-h">
                  {icons.chevron}
                </button>
              </span>
              <div id="last-action" popover="auto" style={anchoredBelow("--last-action")} className={`w-[220px] ${menu}`}>
                {(["copy", "save"] as const).map((action) => (
                  <label key={action} className={row}>
                    <input type="radio" name="last-action" checked={last === action} onChange={() => setLast(action)} className="accent-(--gc-primary-h)" />
                    {t(action === "copy" ? "thumb.copy" : "thumb.save")}
                  </label>
                ))}
                <label className={`mt-1 border-t border-gc-line ${row}`}>
                  <input type="checkbox" checked={closes} onChange={(event) => setCloses(event.target.checked)} className="accent-(--gc-primary-h)" />
                  {t("editor.closeAfter")}
                </label>
              </div>
              </>
            )}
          </div>
        </footer>
      </div>
      {printed && <img src={printed} alt="" className="gc-print" onLoad={() => window.print()} />}
    </Glass>
  );
}
