import { getCurrentWindow } from "@tauri-apps/api/window";
import { Fragment, type PointerEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type Mics, type Mode, type ScrollState, type Settings, call, on, studio } from "../commands";
import { useProject } from "./ProjectRecording";
import { QuickSettings } from "./QuickSettings";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { clamp } from "../editor/annotations";
import { rawPixels } from "../files";
import { type Key, t } from "../i18n";
import { appSettings } from "../settings";
import { type Area, RATIOS, fitArea, frameOf, handleDrag, outputSize, recordingFrame, veilOf } from "./selection";

const areaOf = ([x, y, width, height]: number[]): Area => ({ x, y, width, height });
/** A window a click can aim at: its handle, then x, y, width, height in physical pixels of the screen. */
type Aimed = [number, number, number, number, number];
/** Physical pixels to CSS pixels. */
const css = (value: number) => value / devicePixelRatio;
/** A plain selection, the all-in-one bar's screen (a recording starts there too), the area of a scrolling capture,
 * another screen while the bar is open, a recording in progress (the area left clear, or framed), or a scrolling
 * capture in progress (the area left clear, its preview beside it). */
type Role = "trace" | "bar" | "scroll" | "inert" | "recording" | "scrolling";
/**
 * A drag on the overlay, from the area `from`. A side stays where `fx` or `fy` says; a dimension without
 * one keeps its span. `move` drags the whole area from that point; `before` is the area a click restores.
 */
type Grip = { from: Area; fx?: number; fy?: number; move?: { x: number; y: number }; before?: Area; resize?: ReturnType<typeof handleDrag> };

/** Cells across the loupe; the middle one is the pixel under the pointer. */
const CELLS = 11;
const LOUPE = 116;
const ARROWS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
const PRESETS: [Key, number, number][] = [
  ["bar.720p", 1280, 720], ["bar.1080p", 1920, 1080], ["bar.square", 1080, 1080], ["bar.portrait", 1080, 1920],
];
const dimensions = ({ width, height }: { width: number; height: number }) => `${width} × ${height}`;
/** Modes of the bar, keys 1 to 6 in this order. Scrolling starts on the bar's area; OCR copies the text of the area
 * instead of the image; video, last, opens the recording's settings beside it, on the same area. */
const MODES: { label: Key; icon: ReactNode; mode: Mode | "area" | "scroll" | "record" | "ocr"; hint: Key }[] = [
  { label: "bar.area", icon: icons.area, mode: "area", hint: "bar.hintArea" },
  { label: "bar.window", icon: icons.window, mode: "window", hint: "bar.hintWindow" },
  { label: "bar.fullscreen", icon: icons.fullscreen, mode: "fullscreen", hint: "bar.hintScreen" },
  { label: "bar.scrolling", icon: icons.scroll, mode: "scroll", hint: "bar.hintScrolling" },
  { label: "bar.ocr", icon: icons.ocr, mode: "ocr", hint: "bar.hintOcr" },
  { label: "bar.video", icon: icons.record, mode: "record", hint: "bar.hintVideo" },
];
const VIDEO = MODES.findIndex((entry) => entry.mode === "record");
/** The bar's delays, in seconds; 0 for none. */
const DELAYS = [0, 3, 5, 10];
/** The eight handles, by the sides they move, and their cursors. */
const HANDLES: [string, string][] = [
  ["nw", "nwse"], ["n", "ns"], ["ne", "nesw"], ["e", "ew"], ["se", "nwse"], ["s", "ns"], ["sw", "nesw"], ["w", "ew"],
];

/** The screen's size in physical pixels. */
function screenSize() {
  // innerWidth loses a fraction of a CSS pixel at scales such as 150%.
  const { width, height } = document.documentElement.getBoundingClientRect();
  return { width: Math.round(width * devicePixelRatio), height: Math.round(height * devicePixelRatio) };
}

const same = (a: Area, b?: Area) => !!b && a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

/** The area a grip gives with the pointer at (px, py), in physical pixels, inside the screen, held to `ratio` when set. */
function stretch({ from, fx, fy }: Grip, px: number, py: number, ratio: number | null): Area {
  const { width, height } = screenSize();
  [px, py] = [clamp(px, 0, width), clamp(py, 0, height)];
  let [left, right] = fx === undefined ? [from.x, from.x + from.width] : [Math.min(fx, px), Math.max(fx, px)];
  let [top, bottom] = fy === undefined ? [from.y, from.y + from.height] : [Math.min(fy, py), Math.max(fy, py)];
  if (ratio) {
    // A side handle: the other dimension follows. Then both shrink to the ratio, the fixed sides staying put.
    if (fx === undefined) right = Math.min(left + (bottom - top) * ratio, width);
    if (fy === undefined) bottom = Math.min(top + (right - left) / ratio, height);
    const [w, h] = [right - left, bottom - top];
    const [fitW, fitH] = w > h * ratio ? [h * ratio, h] : [w, w / ratio];
    if (fx !== undefined && px < fx) left = right - fitW;
    else right = left + fitW;
    if (fy !== undefined && py < fy) top = bottom - fitH;
    else bottom = top + fitH;
  }
  [left, right, top, bottom] = [left, right, top, bottom].map(Math.round);
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** A typed size moves the area away from either edge before limiting the entry. */
function resized(area: Area | undefined, ratio: number | null, side: "width" | "height", value: number) {
  const screen = screenSize();
  const width = side === "width" ? value : ratio ? value * ratio : area?.width ?? screen.width / 2;
  const height = side === "height" ? value : ratio ? value / ratio : area?.height ?? screen.height / 2;
  return fitArea(screen, area, width, height, !!ratio);
}

type Held = { id: number; from: Area; alone: boolean };

/** Full-screen selection overlay, one per monitor. Kept hidden and empty between captures. */
export function Overlay() {
  const [role, setRole] = useState<Role>();
  const [selection, setArea] = useState<Area>();
  const [fixed, setFixed] = useState(false);
  /** The window whose exact place was the selection, and whether it is filmed alone while it still is. */
  const [held, setHeld] = useState<Held>();
  const [limited, setLimited] = useState(false);
  const ratioButton = useRef<HTMLButtonElement>(null);
  const aim = appSettings();
  /** The pointer, in CSS pixels. */
  const [pointer, setPointer] = useState<{ x: number; y: number }>();
  /** The pointer left for another screen. */
  const [away, setAway] = useState(false);
  const [alt, setAlt] = useState(false);
  /** What the screen showed when the selection began, for the loupe and the frozen screen. */
  const [shot, setShot] = useState<ImageData>();
  const [grip, setGrip] = useState<Grip>();
  /** The bar: its mode (index in `MODES`), its aspect ratio, and the size fields being typed. */
  const [mode, setMode] = useState(0);
  const video = role === "bar" && mode === VIDEO;
  const [project, setProject] = useState(false);
  const [returned, setReturned] = useState(false);
  const frames = useRef(new Map<boolean, { selection?: Area; ratio: number | null; fixed: boolean; limited: boolean; held?: Held }>());
  /** The proportions of the profile already given to this selection. */
  const proportions = useRef<string>(undefined);
  /** The user chose a size since the profile gave its proportions, or was turned on. */
  const own = useRef(false);
  /** The area and proportions given back on leaving a project for a photo. */
  const photo = useRef<{ selection?: Area; ratio: number | null }>(undefined);
  const holds = video && project && fixed && !!held && same(held.from, selection);
  const isolated = holds && held.alone;
  // Switching back to a photo restores even the last odd row or column.
  const area = video && selection ? recordingFrame(selection) : selection;
  const recordable = area && area.width >= 2 && area.height >= 2;
  const output = video && recordable ? outputSize(area, devicePixelRatio, project ? { ...aim, recGif: false } : aim) : undefined;
  const [ratio, setRatio] = useState<number | null>(null);
  const [typed, setTyped] = useState<{ width?: string; height?: string }>({});
  const [listing, setListing] = useState<"ratio" | "delay" | "quick">();
  const quickButton = useRef<HTMLButtonElement>(null);
  /** Seconds the bar waits before it captures or records, for as long as KeenShot runs. */
  const [delay, setDelay] = useState(0);
  /** The windows of this screen, front to back, for a click that captures or records one. */
  const [windows, setWindows] = useState<Aimed[]>([]);
  /** The pointer went down in the bar's Window or Screen mode: its release captures. */
  const pressed = useRef(false);
  /** On another screen than the bar's: the bar's mode and delay. Each selection counts one more `session`. */
  const [followed, setFollowed] = useState<{ mode: string; delay: number }>();
  const [session, setSession] = useState(0);
  /** While recording: the screens dim around the area, or the area is only framed. */
  const [dim, setDim] = useState(true);
  /** The recording in progress is a video project: its frame follows its own settings. */
  const [filmed, setFilmed] = useState(false);
  /** While scrolling: the image so far, and its preview. */
  const [scrolled, setScrolled] = useState<ScrollState>();
  const [preview, setPreview] = useState<ImageData>();
  const frozen = useRef<HTMLCanvasElement>(null);
  const keys = useRef<(event: KeyboardEvent) => void>(undefined);
  /** False in a selection a `keenshot://` link opened until the user clicks in it: Enter starts nothing before. */
  const armed = useRef(true);

  useEffect(() => {
    const clear = () => {
      setGrip(undefined);
      setArea(undefined);
      setHeld(undefined);
      setPointer(undefined);
      setAway(false);
      setAlt(false);
      setShot(undefined);
      setTyped({});
      setListing(undefined);
      setWindows([]);
      setFollowed(undefined);
      setScrolled(undefined);
      setPreview(undefined);
    };
    const listeners = Promise.all([
      on("overlay:show", ({ start, host, area: given, link }) => {
        const here = host === getCurrentWindow().label;
        armed.current = !link;
        // A recording starts from the bar, in its Video mode.
        const role = start === "area" || start === "editor" ? "trace" : !here ? "inert" : start === "record" ? "bar" : start;
        setRole(role);
        setProject(false);
        frames.current.clear();
        proportions.current = undefined;
        own.current = false;
        photo.current = undefined;
        setReturned(false);
        // The bar and a scrolling capture open on the crosshair alone, with no area, unless a link gave one.
        setArea(given ? areaOf(given) : undefined);
        setRatio(null);
        setFixed(false);
        setHeld(undefined);
        setLimited(false);
        setFollowed(undefined);
        setSession((count) => count + 1);
        if (role === "bar") setMode(start === "record" ? VIDEO : 0);
        if (role === "bar" || role === "inert") call("overlay_windows").then(setWindows).catch(console.error);
        const settings = appSettings();
        if (settings.freeze || (settings.crosshair !== "off" && settings.loupe))
          call("overlay_shot").then((buffer) => setShot(rawPixels(buffer))).catch(console.error);
      }),
      on("overlay:record", ({ host, area, dim, only, project }) => {
        clear();
        setDim(dim);
        setFilmed(project);
        if (host === getCurrentWindow().label) {
          setRole("recording");
          setArea(areaOf(area));
        } else if (dim && !only) setRole("recording");
        else {
          setRole(undefined);
          requestAnimationFrame(() => requestAnimationFrame(() => call("overlay_hide")));
        }
      }),
      on("overlay:scroll", ({ host, area }) => {
        clear();
        setDim(true);
        setFilmed(false);
        if (host === getCurrentWindow().label) {
          setRole("scrolling");
          setArea(areaOf(area));
        } else setRole("recording");
      }),
      on("scroll:state", (state) => setScrolled(state.running ? state : undefined)),
      on("overlay:mode", setFollowed),
      on("overlay:reset", () => {
        clear();
        setRole(undefined);
        // A window shown again first displays its last painted frame:
        // let the empty state reach the screen before hiding.
        requestAnimationFrame(() => requestAnimationFrame(() => call("overlay_hide")));
      }),
    ]);
    listeners.then(() => call("overlay_ready"));

    const onKey = (event: KeyboardEvent) => keys.current?.(event);
    const onBlur = () => setAlt(false);
    // The bar's own buttons stop their press from reaching the overlay: arm on the way down.
    const onPress = () => (armed.current = true);
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    window.addEventListener("blur", onBlur);
    window.addEventListener("pointerdown", onPress, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKey);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("pointerdown", onPress, true);
      listeners.then((offs) => offs.forEach((off) => off()));
    };
  }, []);

  useEffect(() => {
    if (shot && aim.freeze) frozen.current?.getContext("2d")?.putImageData(shot, 0, 0);
  }, [shot]);

  // The other screens follow the bar's mode, to aim at a window or a screen there too.
  useEffect(() => {
    if (role === "bar") call("overlay_mode", { mode: MODES[mode].mode, delay }).catch(console.error);
  }, [role, session, mode, delay]);

  // The Demonstration profile gives its proportions once, on entering Project, and again when they change: what is
  // chosen on the bar afterwards stays, on the way back from Quick too. A window keeps its own shape, and the area
  // traced after it gets them, unless a size was chosen since the profile is on.
  const { on: demo, ratio: wanted } = aim.demo;
  useEffect(() => {
    if (!demo) {
      proportions.current = undefined;
      own.current = false;
      return;
    }
    if (!project || !video) return;
    if (fixed) {
      if (!own.current) proportions.current = undefined;
      return;
    }
    const before = proportions.current;
    if (before === wanted) return;
    proportions.current = wanted;
    own.current = false;
    const value = RATIOS.find(([name]) => name === wanted)?.[1] ?? null;
    if (before === undefined && value === null) return;
    setRatio(value);
    if (value && selection) setArea(resized(selection, value, "width", selection.width));
  }, [project, video, demo, wanted, fixed]);
  /** A size chosen on the bar wins over the profile, even before it gave its proportions. */
  const chosen = () => {
    if (!project || !demo) return;
    proportions.current = wanted;
    own.current = true;
  };

  /** OCR captures the area like Area, and the core delivers its text. */
  const ocr = MODES[mode].mode === "ocr";
  useEffect(() => {
    if (role === "bar") call("overlay_text", { on: ocr }).catch(console.error);
  }, [role, session, ocr]);

  // The preview follows the image as it grows, each time the core makes a new one (a few times a second at most).
  useEffect(() => {
    if (role !== "scrolling" || !scrolled) return;
    let live = true;
    call("scroll_preview").then((buffer) => live && buffer.byteLength > 8 && setPreview(rawPixels(buffer))).catch(console.error);
    return () => void (live = false);
  }, [role, scrolled?.previewed]);

  /** The bar's start button: the area, or the chosen mode once the selection is gone. `copy`: Ctrl was held;
   * `plain`: Shift was, the capture leaves without the preset of every capture. */
  const start = (copy: boolean, plain: boolean) => {
    const chosen = MODES[mode].mode;
    if (chosen === "record") record();
    else if (chosen === "scroll") scroll();
    else if (chosen === "area" || chosen === "ocr") {
      if (area && area.width > 0 && area.height > 0) call("selection_capture", { ...area, copy, plain, delay }).catch(console.error);
    } else if (chosen === "fullscreen") call("screen_capture", { copy, plain, delay }).catch(console.error);
    // A window hidden behind others is picked from the grid, which keeps an agent's pending capture (`bar`).
    else call("overlay_dismiss").then(() => call("capture_mode", { mode: chosen, plain, bar: true })).catch(console.error);
  };

  /** The window under a point of this screen, in physical pixels. */
  const aimedAt = (px: number, py: number) => windows.find(([, x, y, width, height]) => px >= x && py >= y && px < x + width && py < y + height);

  /** The bar's mode and delay: its own, or on another screen, the ones it relays. */
  const current = role === "bar" ? MODES[mode].mode : role === "inert" ? followed?.mode : undefined;
  const wait = role === "inert" ? (followed?.delay ?? 0) : delay;

  /** A click in the bar's Window or Screen mode captures the window under it, or this screen. */
  const pick = (px: number, py: number, held: { ctrl: boolean; shift: boolean; alt: boolean }) => {
    if (current === "fullscreen") return void call("screen_capture", { copy: held.ctrl, plain: held.shift, delay: wait }).catch(console.error);
    const hit = aimedAt(px, py);
    if (hit) call("overlay_dismiss").then(() => call("window_capture", { id: hit[0], held, delay: wait })).catch(console.error);
  };


  const giveBack = (to: boolean) => {
    const saved = frames.current.get(to);
    if (!saved) return;
    const box = saved.selection;
    setArea(box && fitArea(screenSize(), box, box.width, box.height));
    setRatio(saved.ratio);
    setFixed(saved.fixed);
    setLimited(saved.limited);
    setHeld(saved.held);
  };
  const changeMode = (next: number) => {
    setListing(undefined);
    // A photo finds what it had before the project, whose own area waits. Without an area then, it keeps this one.
    if (project && video && next !== VIDEO) {
      const { selection: before, ratio: free = null } = frames.current.get(false) ?? {};
      frames.current.set(true, { selection, ratio, fixed, limited, held });
      if (before) giveBack(false);
      else setRatio(free);
      photo.current = { selection: before ?? selection, ratio: free };
    } else if (project && !video && next === VIDEO) {
      const left = photo.current;
      // What was chosen for the photo meanwhile goes on.
      if (left && left.ratio === ratio && (left.selection === selection || (left.selection && selection && same(left.selection, selection)))) giveBack(true);
      else {
        if (demo) proportions.current = wanted;
        frames.current.set(false, { selection, ratio, fixed, limited, held });
      }
    }
    setMode(next);
  };
  const switchRecording = (next: boolean) => {
    if (project === next) return;
    frames.current.set(project, { selection, ratio, fixed, limited, held });
    giveBack(next);
    setTyped({});
    setListing(undefined);
    setReturned(true);
    setProject(next);
  };
  const closeRatios = () => {
    setListing(undefined);
    ratioButton.current?.focus();
  };
  keys.current = (event) => {
    if (listing === "quick") return;
    if (listing === "ratio" && event.type === "keydown") {
      if (event.key === "Escape") return closeRatios();
      if (ARROWS[event.key]) {
        event.preventDefault();
        const items = Array.from(document.querySelectorAll<HTMLButtonElement>("[data-ratios] button"));
        const index = items.indexOf(document.activeElement as HTMLButtonElement);
        const [dx, dy] = ARROWS[event.key];
        items[(index + dx + dy + items.length) % items.length]?.focus();
        return;
      }
    }
    // Escape closes the list of ratios or delays first, then the selection.
    // On the press only: the release would then find the list closed and close the selection too.
    if (event.key === "Escape" && event.type === "keydown") listing ? setListing(undefined) : call("overlay_dismiss");
    if (event.key === "Alt") {
      event.preventDefault(); // the web view would move the focus to a menu bar it does not have
      setAlt(event.type === "keydown");
    }
    if (event.type !== "keydown") return;
    const typing = event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement;
    if (role === "scroll" && event.key === "Enter") {
      event.preventDefault(); // a focused Start button would also take Enter as a click
      if (armed.current) scroll();
    }
    if (role === "bar" && event.key === "Enter" && !listing) {
      if (event.target === quickButton.current || (event.target instanceof HTMLButtonElement && event.target.closest("[data-studio]"))) return;
      event.preventDefault(); // a focused button would also take Enter as a click
      if (typing) (event.target as HTMLElement).blur();
      else if (!armed.current) return;
      else start(event.ctrlKey, event.shiftKey);
    }
    if (role === "bar") {
      // The physical key first: on an AZERTY keyboard, the digit row gives "&", "é"... without Shift.
      const digit = Number(/^(?:Digit|Numpad)(\d)$/.exec(event.code)?.[1] ?? event.key) - 1;
      if (!typing && MODES[digit]) changeMode(digit);
      if (typing) return;
    }
    const by = ARROWS[event.key];
    if (by) {
      event.preventDefault();
      call("cursor_nudge", { dx: by[0], dy: by[1] });
    }
  };

  /** Starts a scrolling capture of the area. */
  const scroll = () => {
    if (area && area.width >= 2 && area.height >= 2) call("scroll_start", area).catch(console.error);
  };

  /** Starts recording the area, an MP4 or a GIF and with the sounds the bar's switches keep. */
  const record = () => {
    if (!area || area.width < 2 || area.height < 2) return;
    if (project) return plan.start(area, delay, isolated ? held.id : null);
    const { recGif, recMic, recSystem } = appSettings();
    call("record_start", { ...area, gif: recGif, mic: recMic, system: recSystem, delay }).catch(console.error);
  };

  const sounds = useSounds(video && !project, returned, () => setReturned(false));
  const plan = useProject(studio && video, project, session, output, isolated ? held.id : null, () => {
    setArea(undefined);
    setHeld(undefined);
    setFixed(false);
    call("overlay_windows").then(setWindows).catch(console.error);
  });
  // An isolated window is filmed whole, even what the screen cuts off: these are the sizes of the film.
  const [film, encoded] = isolated ? [plan.framing?.source, plan.framing?.encoded].map((size) => size && { width: size[0], height: size[1] }) : [area, output];
  const overflows = isolated && !!film && !!area && (film.width > area.width || film.height > area.height);

  if (!role) return null;
  // The bar and the scrolling capture's area hold an area with handles.
  const framed = role === "bar" || role === "scroll";
  /** The bar's Window or Screen mode, on any screen: the area hides, the window or the screen under the pointer lights up. */
  const picking = current === "window" || current === "fullscreen";
  const passing = (role === "inert" && !picking) || role === "recording" || role === "scrolling";
  // In Video mode too, until an area is traced: a click there records that window.
  const aimable = current === "window" || (video && !area && !grip);
  // The bar's screen is lit from the start; another one once the pointer is on it.
  const here = !away && (role === "bar" || !!pointer);
  const lit = current === "fullscreen" ? (here ? "screen" : undefined) : aimable && here && pointer ? aimedAt(pointer.x * devicePixelRatio, pointer.y * devicePixelRatio) : undefined;

  const onDown = (event: PointerEvent) => {
    if (event.button !== 0 || passing) return;
    if (picking) return void (pressed.current = true);
    event.currentTarget.setPointerCapture(event.pointerId);
    const [px, py] = [event.clientX * devicePixelRatio, event.clientY * devicePixelRatio];
    const edges = framed && area ? (event.target as HTMLElement).dataset.grip : undefined;
    setLimited(false);
    setListing(undefined);
    if (area && edges === "move") setGrip({ from: area, move: { x: px, y: py } });
    else if (role === "bar" && area && edges && area.width && area.height) {
      setGrip({ from: area, resize: handleDrag({ from: area, edges, x: px, y: py }, ratio, screenSize(), video) });
    } else if (area && edges) {
      const [right, bottom] = [area.x + area.width, area.y + area.height];
      const fx = edges.includes("w") ? right : edges.includes("e") ? area.x : undefined;
      const fy = edges.includes("n") ? bottom : edges.includes("s") ? area.y : undefined;
      setGrip({ from: area, fx, fy });
    } else setGrip({ from: { x: px, y: py, width: 0, height: 0 }, fx: px, fy: py, before: area });
  };
  const onMove = (event: PointerEvent) => {
    setPointer({ x: event.clientX, y: event.clientY });
    setAway(false);
    if (!grip) return;
    const [px, py] = [event.clientX * devicePixelRatio, event.clientY * devicePixelRatio];
    if (grip.resize) setArea(grip.resize(px, py, event.shiftKey, event.ctrlKey));
    else if (!grip.move) setArea(stretch(grip, px, py, framed ? ratio : null));
    else {
      const { width, height } = screenSize();
      const { from, move } = grip;
      // Whole pixels: at a scale of 125 or 150 %, the pointer's physical position has a fraction the core refuses.
      setArea({ ...from, x: Math.round(clamp(from.x + px - move.x, 0, width - from.width)), y: Math.round(clamp(from.y + py - move.y, 0, height - from.height)) });
    }
  };
  const onUp = (event: PointerEvent) => {
    if (pressed.current) {
      pressed.current = false;
      return pick(event.clientX * devicePixelRatio, event.clientY * devicePixelRatio, { ctrl: event.ctrlKey, shift: event.shiftKey, alt: event.altKey });
    }
    if (!grip) return;
    setGrip(undefined);
    const empty = !selection || selection.width === 0 || selection.height === 0;
    const [px, py] = [event.clientX * devicePixelRatio, event.clientY * devicePixelRatio];
    // Released where it was pressed, off the handles: a click, whether a move was reported in between or not.
    const from = grip.move ?? grip.from;
    const still = Math.hypot(px - from.x, py - from.y) < 4;
    const click = still && grip.from.width === 0 && grip.from.height === 0;
    // In a project, a click on the window already taken gives its choices back, even through the area over it.
    const again = still && project && !!grip.move && !!held && (fixed || held.alone) && aimedAt(px, py)?.[0] === held.id;
    // In Video mode, a click takes the window under it; otherwise it gives back the area there was.
    if (video && (click || empty || again) && !grip.resize) {
      const hit = aimedAt(px, py);
      if (hit) {
        setFixed(true);
        setRatio(null);
        const from = areaOf(hit.slice(1));
        setArea(from);
        setHeld({ id: hit[0], from, alone: held?.id === hit[0] && held.alone });
      } else setArea(grip.before);
    } else if (framed) {
      if (empty) setArea(grip.before);
      else if (!grip.move && !grip.resize) setFixed(false);
    }
    // Alone, a release captures; a click without a drag captures nothing and leaves the selection open.
    else if (!empty) call("selection_capture", { ...selection, copy: event.ctrlKey, plain: event.shiftKey }).catch(console.error);
    else setArea(undefined);
  };

  // The size sits inside the rectangle, or under it when it would not fit.
  const inside = area && css(area.width) >= 96 && css(area.height) >= 36;
  const aiming = !picking && (role === "trace" || (framed && !area) || (grip && !grip.move));
  const crosshair = aiming && pointer && (aim.crosshair === "always" || (aim.crosshair === "alt" && alt));
  const sizing = !picking;

  // Dimmed until there is an area; typing a size without one makes one in the middle of the screen.
  const field = (side: "width" | "height") => (
      <input
        aria-label={t(side === "width" ? "bar.width" : "bar.height")}
        inputMode="numeric"
        disabled={!sizing}
        value={typed[side] ?? film?.[side] ?? ""}
        onChange={(event) => {
          const text = event.target.value.replace(/\D/g, "").slice(0, 5);
          setTyped({ [side]: text });
          if (Number(text) > 0) {
            const next = resized(selection, ratio, side, Number(text));
            chosen();
            setArea(next);
            setLimited(next[side] !== Number(text));
          }
        }}
        onBlur={() => setTyped({})}
        className={`h-7 w-14 rounded-lg bg-gc-fill text-center font-mono text-[13px] font-medium text-gc-ink tabular-nums shadow-[inset_0_0_0_1px_var(--gc-line)] outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)] focus-visible:opacity-100 disabled:opacity-40 ${area ? "" : "opacity-40"}`}
      />
  );

  return (
    // A cross of its own: Windows' crosshair inverts what is under it and vanishes on the grey of the veil.
    <div
      className={`fixed inset-0 overflow-hidden ${passing ? "cursor-default" : "cursor-[url(/cross.svg)_11_11,crosshair]"}`}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onUp}
      onPointerLeave={() => setAway(true)}
    >
      {aim.freeze && shot && (
        <canvas ref={frozen} width={shot.width} height={shot.height} className="absolute inset-0 size-full" />
      )}
      {(!area || picking) && !lit && (role !== "recording" || dim) && (
        <div className="absolute inset-0 bg-gc-veil" style={role === "recording" && filmed ? { background: veilOf(aim.projectLook) } : undefined} />
      )}
      {lit === "screen" && <div className="pointer-events-none absolute inset-0 shadow-[inset_0_0_0_3px_var(--gc-primary)]" />}
      {lit && lit !== "screen" && (
        <div
          className="pointer-events-none absolute shadow-[0_0_0_2px_var(--gc-primary),0_0_0_9999px_var(--gc-veil)]"
          style={{ left: css(lit[1]), top: css(lit[2]), width: css(lit[3]), height: css(lit[4]) }}
        />
      )}
      {area && (role === "recording" || role === "scrolling") && (
        <div
          className={`absolute ${dim ? "shadow-[0_0_0_1px_rgba(255,255,255,.7),0_0_0_9999px_var(--gc-veil)]" : "shadow-[0_0_0_2px_var(--gc-record)]"}`}
          style={{
            left: css(area.x), top: css(area.y), width: css(area.width), height: css(area.height),
            boxShadow: role === "recording" && filmed ? frameOf(aim.projectLook, dim) : undefined,
          }}
        />
      )}
      {area && role === "scrolling" && <Scrolled area={area} state={scrolled} preview={preview} />}
      {area && role === "scroll" && (
        <ScrollStart area={area} onStart={scroll} />
      )}
      {area && !picking && role !== "recording" && role !== "scrolling" && (
        <div
          data-grip={framed ? "move" : undefined}
          className={`absolute shadow-[0_0_0_1px_#fff,0_0_0_9999px_var(--gc-veil)] ${framed ? "cursor-move" : ""}`}
          style={{ left: css(area.x), top: css(area.y), width: css(area.width), height: css(area.height) }}
        >
          <span
            className={`pointer-events-none absolute left-2 rounded-md bg-[rgba(13,13,17,.72)] px-[7px] py-px font-mono text-[11px] leading-[18px] font-medium whitespace-nowrap text-white tabular-nums ${inside ? "top-2" : "top-full mt-2"}`}
          >
            {film && dimensions(film)}
          </span>
          {framed && HANDLES.map(([edges, cursor]) => <Handle key={edges} edges={edges} cursor={cursor} />)}
        </div>
      )}
      {crosshair && (
        <>
          <div className="pointer-events-none absolute inset-x-0 h-px bg-white/90 shadow-[0_0_0_.5px_rgba(0,0,0,.45)]" style={{ top: pointer.y }} />
          <div className="pointer-events-none absolute inset-y-0 w-px bg-white/90 shadow-[0_0_0_.5px_rgba(0,0,0,.45)]" style={{ left: pointer.x }} />
          {aim.loupe && shot && <Loupe shot={shot} x={pointer.x} y={pointer.y} />}
        </>
      )}
      {role === "bar" && (
        // ponytail: always at the bottom of the screen, even over the area; move it aside if that gets in the way.
        <div className="absolute bottom-16 left-1/2 w-max max-w-[calc(100vw-16px)] -translate-x-1/2 cursor-default" onPointerDown={(event) => event.stopPropagation()}>
          {area && !picking && (video || limited) && !listing && (
            <div role="status" className="pointer-events-none absolute bottom-full left-1/2 mb-2 w-max max-w-full -translate-x-1/2 rounded-lg bg-[rgba(13,13,17,.86)] px-3 py-1 text-center text-[12px] leading-5 font-medium text-white tabular-nums">
              {limited && <span className="text-gc-warn">{t("bar.limit")} · </span>}
              {video && !recordable ? t("record.minimum") : (
                <>
                  {video && fixed ? <strong>{t(isolated ? "project.window" : "record.fixed")}</strong> : t("bar.area")} {film && dimensions(film)}
                  {encoded && <> · {t(!project && aim.recGif ? "record.gifFormat" : "record.mp4")} {dimensions(encoded)}</>}
                </>
              )}
              {video && fixed && <p>{t(isolated ? "project.windowHint" : "record.fixedWarning")}</p>}
              {overflows && <p>{t("project.windowOverflow")}</p>}
              {video && project && held?.alone && !holds && <p className="text-gc-warn">{t("project.windowLost")}</p>}
            </div>
          )}
          <Glass thickness="standard" className="rounded-[17px]">
            <div className="flex flex-wrap items-center justify-center gap-1 p-[7px]">
              {MODES.map((entry, index) => {
                const button = (
                  <button
                    aria-pressed={index === mode}
                    title={`${t(entry.label)} · ${index + 1}`}
                    onClick={() => changeMode(index)}
                    className={`flex h-12 w-14 flex-col items-center justify-center gap-[3px] rounded-[10px] text-[11px] leading-[14px] font-semibold ${index === mode ? "bg-gc-fill-h text-gc-ink" : "text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"}`}
                  >
                    {entry.icon}
                    {t(entry.label)}
                  </button>
                );
                return (
                <Fragment key={entry.label}>
                  {/* Among the modes, before OCR, but it applies to the chosen one: its label gives the delay once set. */}
                  {entry.mode === "ocr" && (
                    <button
                      aria-label={t("bar.delay")}
                      title={t("bar.delay")}
                      aria-expanded={listing === "delay"}
                      onClick={() => setListing(listing === "delay" ? undefined : "delay")}
                      className={`flex h-12 w-14 flex-col items-center justify-center gap-[3px] rounded-[10px] text-[11px] leading-[14px] font-semibold tabular-nums hover:bg-gc-fill-h hover:text-gc-ink ${delay || listing === "delay" ? "text-gc-ink" : "text-gc-ink-2"} ${listing === "delay" ? "bg-gc-fill-h" : ""}`}
                    >
                      {icons.timer}
                      {delay > 0 ? t("bar.seconds").replace("{n}", String(delay)) : t("bar.delay")}
                    </button>
                  )}
                  {entry.mode === "record" ? (
                    <>
                      <span className="mx-1 h-[18px] w-px bg-gc-line" />
                      {/* Video and, once chosen, its settings: one block, the bar's height unchanged. */}
                      <div className={`-my-1 flex items-center gap-1 rounded-[12px] p-1 ${video ? "bg-gc-fill shadow-[inset_0_0_0_1px_var(--gc-line)]" : ""}`}>
                        {button}
                        {video && plan.available && (
                          <div data-studio role="group" aria-label={t("project.mode")} className="flex rounded-lg bg-gc-fill p-0.5">
                            {[false, true].map((next) => (
                              <button key={String(next)} aria-pressed={project === next} onClick={() => switchRecording(next)}
                                className="h-7 rounded-[7px] px-2.5 text-xs font-semibold hover:bg-gc-fill aria-pressed:bg-gc-fill-h">
                                {t(next ? "project.title" : "project.quick")}
                              </button>
                            ))}
                          </div>
                        )}
                        {video && !project && sounds.controls}
                      </div>
                    </>
                  ) : (
                    button
                  )}
                </Fragment>
                );
              })}
              <span className="mx-1 h-[18px] w-px bg-gc-line" />
              <div className="flex items-center gap-1">
                {field("width")}
                <span className="text-gc-muted">×</span>
                {field("height")}
                {video && (
                  <button
                    title={t("record.whole")}
                    aria-label={t("record.whole")}
                    onClick={() => {
                      setArea({ x: 0, y: 0, ...screenSize() });
                      setRatio(null);
                      chosen();
                      setFixed(false);
                      setLimited(false);
                      setListing(undefined);
                    }}
                    className="grid size-8 place-items-center rounded-lg text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"
                  >
                    {icons.expand}
                  </button>
                )}
                <button
                  ref={ratioButton}
                  title={t("bar.sizes")}
                  aria-label={t("bar.sizes")}
                  aria-haspopup="menu"
                  aria-expanded={listing === "ratio"}
                  disabled={!sizing}
                  onClick={() => setListing(listing === "ratio" ? undefined : "ratio")}
                  className="flex h-7 items-center gap-1.5 rounded-full px-2 text-[13px] font-semibold text-gc-ink-2 enabled:hover:bg-gc-fill-h disabled:opacity-40"
                >
                  {icons.lock}
                  {RATIOS.find(([, value]) => value === ratio)?.[0] ?? t("bar.free")}
                </button>
                <button
                  ref={quickButton}
                  title={t("bar.quick")}
                  aria-label={t("bar.quick")}
                  aria-haspopup="dialog"
                  aria-expanded={listing === "quick"}
                  onClick={() => setListing("quick")}
                  className="grid size-8 place-items-center rounded-lg text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"
                >
                  {icons.preferences}
                </button>
                {video ? (
                  // The only filled button of the bar, red: it records.
                  <button
                    disabled={!recordable || (project && !plan.allowed)}
                    onClick={record}
                    className="ml-1 flex h-[34px] items-center gap-2 rounded-[11px] bg-gc-record px-3.5 text-[13px] font-semibold text-white enabled:hover:brightness-110 disabled:opacity-40"
                  >
                    <span className="size-2.5 rounded-full bg-white" />
                    {t("record.start")}
                  </button>
                ) : (
                <button
                  disabled={sizing && !area}
                  onClick={(event) => start(event.ctrlKey, event.shiftKey)}
                  className="ml-1 h-[34px] rounded-[11px] bg-gc-primary px-3.5 text-[13px] font-semibold text-white enabled:hover:bg-(--gc-primary-h) disabled:opacity-40"
                >
                  {t(MODES[mode].mode === "scroll" ? "scroll.start" : "bar.capture")}
                </button>
                )}
              </div>
            </div>
            {holds && (
              <div data-studio role="group" aria-label={t("project.framing")} className="flex justify-center gap-1 border-t border-gc-line px-3 py-2 text-xs">
                {[false, true].map((alone) => (
                  <button key={String(alone)} aria-pressed={held.alone === alone} onClick={() => setHeld({ ...held, alone })}
                    className="rounded-lg px-2.5 py-1.5 font-semibold hover:bg-gc-fill-h aria-pressed:bg-gc-fill-h">
                    {t(alone ? "project.window" : "record.fixed")}
                  </button>
                ))}
              </div>
            )}
            {video && project && plan.panel}
          </Glass>
          <p data-hint className="pointer-events-none absolute top-full left-1/2 mt-2 -translate-x-1/2 rounded-md bg-[rgba(13,13,17,.72)] px-2 py-0.5 text-[12px] leading-[18px] font-medium whitespace-nowrap text-white">
            {area && sizing ? t("bar.handles") : t(MODES[mode].hint)}
          </p>
          {video && !project && sounds.warning && (
            <p role="alert" className="absolute top-full left-1/2 mt-9 -translate-x-1/2 rounded-md bg-[rgba(13,13,17,.72)] px-2 py-0.5 text-[12px] leading-[18px] font-medium whitespace-nowrap text-gc-warn">
              {sounds.warning}
            </p>
          )}
          {video && !project && sounds.menu}
          {listing === "quick" && (
            <QuickSettings video={video} project={video && project ? plan : undefined} delay={delay} setDelay={setDelay}
              close={() => {
                setListing(undefined);
                quickButton.current?.focus();
              }} />
          )}
          {listing === "delay" && (
            <div className="absolute bottom-full left-[209px] mb-2 w-[132px]">
              <Glass thickness="standard" className="rounded-xl">
                <div role="menu" className="p-[5px]">
                  {DELAYS.map((value) => (
                    <button
                      key={value}
                      role="menuitemradio"
                      aria-checked={value === delay}
                      autoFocus={value === delay}
                      onClick={() => {
                        setDelay(value);
                        setListing(undefined);
                      }}
                      className="flex h-7 w-full items-center gap-2 rounded-[7px] px-[9px] text-left font-medium tabular-nums outline-none hover:bg-gc-primary hover:text-white focus-visible:bg-gc-primary focus-visible:text-white"
                    >
                      <span className="w-3">{value === delay && "✓"}</span>
                      {value ? t("bar.seconds").replace("{n}", String(value)) : t("bar.delayNone")}
                    </button>
                  ))}
                </div>
              </Glass>
            </div>
          )}
          {listing === "ratio" && (
            // In a box of its own: the glass is always positioned relative.
            <div className="absolute right-0 bottom-full mb-2 w-[364px]">
              <Glass thickness="standard" className="rounded-xl">
                <div role="menu" data-ratios aria-label={t("bar.sizes")} className="max-h-[50vh] overflow-y-auto p-[5px]">
                  <div className="grid grid-cols-2 border-b border-gc-line pb-1">
                    {PRESETS.map(([label, width, height]) => (
                      <button
                        key={label}
                        role="menuitem"
                        onClick={() => {
                          const next = fitArea(screenSize(), area, width, height);
                          setArea(next);
                          setRatio(width / height);
                          chosen();
                          setLimited(next.width !== width || next.height !== height);
                          setFixed(false);
                          closeRatios();
                        }}
                        className="flex h-8 items-center justify-between rounded-[7px] px-2 font-semibold hover:bg-gc-primary hover:text-white focus-visible:bg-gc-primary focus-visible:text-white"
                      >
                        {t(label)} <span className="text-[11px] font-medium tabular-nums">{dimensions({ width, height })}</span>
                      </button>
                    ))}
                  </div>
                  <div role="group" aria-label={t("bar.ratio")} className="grid grid-cols-3 pt-1">
                    {[["", null] as const, ...RATIOS].map(([name, value]) => (
                      <button
                        key={name}
                        role="menuitemradio"
                        aria-checked={value === ratio}
                        autoFocus={value === ratio}
                        onClick={() => {
                          setRatio(value);
                          chosen();
                          if (value && area) {
                            const next = resized(area, value, "width", area.width);
                            setArea(next);
                            setLimited(next.width < area.width);
                          } else setLimited(false);
                          closeRatios();
                        }}
                        className="flex h-7 w-full items-center gap-2 rounded-[7px] px-[9px] text-left font-medium tabular-nums outline-none hover:bg-gc-primary hover:text-white focus-visible:bg-gc-primary focus-visible:text-white"
                      >
                        <span className="w-3">{value === ratio && "✓"}</span>
                        {name || t("bar.free")}
                      </button>
                    ))}
                  </div>
                </div>
              </Glass>
            </div>
          )}
        </div>
      )}
    </div>
  );
}

/** Under the area of a scrolling capture, or inside its bottom when the screen ends first: the start, and what to do then. */
function ScrollStart({ area, onStart }: { area: Area; onStart: () => void }) {
  const width = 300;
  const below = css(area.y + area.height) + 12;
  const top = below + 92 <= innerHeight ? below : css(area.y + area.height) - 104;
  const left = clamp(css(area.x + area.width / 2) - width / 2, 8, innerWidth - width - 8);
  return (
    <div className="absolute cursor-default" style={{ left, top, width }} onPointerDown={(event) => event.stopPropagation()}>
      <Glass thickness="standard" className="rounded-[18px]">
        <div className="grid justify-items-center gap-2 p-3 text-center">
          {/* Not focused: Enter goes through `keys`, which a link-opened selection holds back. */}
          <button onClick={onStart} className="flex h-[34px] items-center gap-2 rounded-[11px] bg-gc-primary px-4 text-[13px] font-semibold text-white outline-none hover:bg-(--gc-primary-h) focus-visible:shadow-[0_0_0_2px_var(--gc-primary-h)]">
            {t("scroll.start")}
            <span className="rounded-md bg-white/20 px-1.5 font-mono text-[11px] leading-5">↵</span>
          </button>
          <p className="text-[12.5px] leading-[18px] text-gc-ink-2">{t("scroll.hint")}</p>
        </div>
      </Glass>
    </div>
  );
}

/** A scrolling capture in progress: the image's size in the area, its preview beside the area (left, else right,
 * else inside), bottom aligned, and a warning when it gets long. None of it shows in the image. */
function Scrolled({ area, state, preview }: { area: Area; state?: ScrollState; preview?: ImageData }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    if (preview) canvas.current?.getContext("2d")?.putImageData(preview, 0, 0);
  }, [preview]);
  const [w, h] = preview ? [css(preview.width), css(preview.height)] : [0, 0];
  const gap = 16;
  const left = css(area.x) - gap - w >= 8 ? css(area.x) - gap - w : css(area.x + area.width) + gap + w <= innerWidth - 8 ? css(area.x + area.width) + gap : css(area.x) + 8;
  const bottom = innerHeight - css(area.y + area.height);
  const size = state && t(state.sideways ? "scroll.wide" : "scroll.tall").replace("{n}", (state.sideways ? state.width : state.height).toLocaleString());
  const warning = state?.full ? t("scroll.full") : state?.long ? t("scroll.long") : undefined;
  return (
    <>
      <span
        className="pointer-events-none absolute grid gap-0.5 rounded-md bg-[rgba(13,13,17,.72)] px-[7px] py-px font-mono text-[11px] leading-[18px] font-medium text-white tabular-nums"
        style={{ left: css(area.x) + 8, top: css(area.y) + 8, maxWidth: Math.max(css(area.width) - 16, 120) }}
      >
        {size}
        {warning && <span role="alert" className="font-sans font-semibold text-gc-warn">{warning}</span>}
      </span>
      {preview && (
        <canvas
          ref={canvas}
          width={preview.width}
          height={preview.height}
          aria-label={t("scroll.preview")}
          className="pointer-events-none absolute rounded-[7px] shadow-[0_8px_22px_rgba(0,0,0,.4),0_0_0_1px_rgba(255,255,255,.5)]"
          style={{ left, bottom, width: w, height: h }}
        />
      )}
    </>
  );
}

/** A handle of the bar's area: a corner bracket or a side tab, in a larger box that takes the pointer. */
function Handle({ edges, cursor }: { edges: string; cursor: string }) {
  const corner = edges.length === 2;
  const at = (side: string, start: string) => (edges.includes(side) ? "100%" : edges.includes(start) ? "0%" : "50%");
  return (
    <span
      data-grip={edges}
      className="absolute grid size-5 -translate-x-1/2 -translate-y-1/2 place-items-center"
      style={{ left: at("e", "w"), top: at("s", "n"), cursor: `${cursor}-resize` }}
    >
      {corner ? (
        <span
          className="pointer-events-none absolute size-[13px] border-white"
          style={{
            left: edges.includes("w") ? 7 : 0,
            top: edges.includes("n") ? 7 : 0,
            borderStyle: "solid",
            borderWidth: `${edges.includes("n") ? 3 : 0}px ${edges.includes("e") ? 3 : 0}px ${edges.includes("s") ? 3 : 0}px ${edges.includes("w") ? 3 : 0}px`,
          }}
        />
      ) : (
        <span className={`pointer-events-none rounded-[2px] bg-white ${edges === "n" || edges === "s" ? "h-[3px] w-4" : "h-4 w-[3px]"}`} />
      )}
    </span>
  );
}

/** Pixels around the pointer, enlarged on a grid, with their coordinates and the color of the middle one. */
function Loupe({ shot, x, y }: { shot: ImageData; x: number; y: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [px, py] = [Math.round(x * devicePixelRatio), Math.round(y * devicePixelRatio)];
  const at = (cx: number, cy: number) => {
    if (cx < 0 || cy < 0 || cx >= shot.width || cy >= shot.height) return [0, 0, 0];
    const index = (cy * shot.width + cx) * 4;
    return [shot.data[index], shot.data[index + 1], shot.data[index + 2]];
  };
  const hex = `#${at(px, py).map((value) => value.toString(16).padStart(2, "0")).join("").toUpperCase()}`;

  useEffect(() => {
    const context = canvas.current!.getContext("2d")!;
    const cell = (LOUPE * devicePixelRatio) / CELLS;
    const half = Math.floor(CELLS / 2);
    for (let row = 0; row < CELLS; row++)
      for (let column = 0; column < CELLS; column++) {
        context.fillStyle = `rgb(${at(px + column - half, py + row - half).join(",")})`;
        context.fillRect(column * cell, row * cell, cell + 1, cell + 1);
      }
    context.strokeStyle = "rgba(255,255,255,.16)";
    context.lineWidth = 1;
    for (let line = 1; line < CELLS; line++) {
      context.beginPath();
      context.moveTo(line * cell, 0);
      context.lineTo(line * cell, CELLS * cell);
      context.moveTo(0, line * cell);
      context.lineTo(CELLS * cell, line * cell);
      context.stroke();
    }
    context.strokeStyle = "#fff";
    context.lineWidth = 2;
    context.strokeRect(half * cell, half * cell, cell, cell);
  });

  // Below and to the right of the pointer, on the other side near an edge.
  const gap = 24;
  const left = x + gap + LOUPE > innerWidth ? x - gap - LOUPE : x + gap;
  const top = y + gap + LOUPE + 30 > innerHeight ? y - gap - LOUPE - 30 : y + gap;
  return (
    <div className="pointer-events-none absolute flex flex-col items-center gap-2" style={{ left, top, width: LOUPE }}>
      <canvas
        ref={canvas}
        width={LOUPE * devicePixelRatio}
        height={LOUPE * devicePixelRatio}
        className="rounded-full shadow-[0_0_0_2px_#fff,0_10px_26px_rgba(0,0,0,.45)]"
        style={{ width: LOUPE, height: LOUPE }}
      />
      <span className="rounded-[7px] bg-[rgba(13,13,17,.78)] px-2 py-0.5 font-mono text-[11px] leading-[18px] font-medium whitespace-nowrap text-white tabular-nums">
        X {px} · Y {py} · {hex}
      </span>
    </div>
  );
}

/**
 * The bar's Video mode, while `on`: MP4 or GIF, then the microphone (its level live, a right click picks one), the
 * PC's sound, the clicks and the keys, each kept in the settings. A GIF is silent: its sound switches grey out.
 * Gives the bar's buttons, the list of microphones, and a warning when the chosen one is missing or muted.
 */
// One `record_meter` at a time, in order: an `off` sent while its `on` still opens the microphone
// would otherwise land first, and leave the microphone on.
let metering = Promise.resolve();
const meter = (on: boolean, device: string | null) =>
  (metering = metering.then(() => call("record_meter", { on, device })).catch(console.error));

function useSounds(on: boolean, returned: boolean, manual: () => void) {
  const settings = appSettings();
  const [mics, setMics] = useState<Mics>();
  const [picking, setPicking] = useState(false);
  const [level, setLevel] = useState(0);
  const gif = settings.recGif;
  const chosen = settings.recMicDevice ?? mics?.default ?? null;
  const mic = mics?.list.find((one) => one.id === chosen);
  const set = (change: Partial<Settings>) => call("settings_set", { settings: { ...appSettings(), ...change } }).catch(console.error);

  useEffect(() => {
    if (on) call("record_microphones").then(setMics).catch(console.error);
    else setPicking(false);
  }, [on]);

  // The level of the chosen microphone, while it is on.
  const listening = on && !returned && !gif && settings.recMic && !!mic;
  useEffect(() => {
    if (!listening) return;
    let live = true;
    meter(true, settings.recMicDevice);
    const timer = setInterval(() => call("record_level").then((value) => live && setLevel(value)), 100);
    return () => {
      live = false;
      clearInterval(timer);
      setLevel(0);
      meter(false, null);
    };
  }, [listening, settings.recMicDevice, mic?.id]);

  const warning = !gif && settings.recMic && mics ? (!mic ? t("record.micMissing") : mic.muted ? t("record.micMuted") : undefined) : undefined;
  const button = "relative grid size-8 place-items-center rounded-lg text-gc-ink-2 enabled:hover:bg-gc-fill-h enabled:hover:text-gc-ink disabled:opacity-40";
  const lit = "text-gc-ink! after:absolute after:bottom-0.5 after:size-1 after:rounded-full after:bg-gc-success";
  const format = (value: boolean, label: Key) => (
    <button
      aria-pressed={gif === value}
      onClick={() => set({ recGif: value })}
      className={`h-7 rounded-[7px] px-2.5 text-[12px] font-bold ${gif === value ? "bg-gc-fill-h text-gc-ink" : "text-gc-ink-2 hover:text-gc-ink"}`}
    >
      {t(label)}
    </button>
  );
  const row = "flex h-7 w-full items-center gap-2 rounded-[7px] px-[9px] text-left outline-none hover:bg-gc-primary hover:text-white focus-visible:bg-gc-primary focus-visible:text-white";

  const controls = (
    <>
      <div role="group" aria-label={t("record.format")} className="flex rounded-[9px] bg-gc-fill p-0.5">
        {format(false, "record.mp4")}
        {format(true, "record.gifFormat")}
      </div>
      <button
        // The level takes the place of the dot when the microphone is there.
        className={`${button} ${settings.recMic && !mic ? lit : settings.recMic ? "text-gc-ink!" : ""}`}
        aria-label={t("record.mic")}
        aria-pressed={settings.recMic}
        disabled={gif}
        title={gif ? t("record.gifSilent") : `${mic?.name ?? t("record.mic")} · ${t("record.micPick")}`}
        onClick={() => { manual(); set({ recMic: !settings.recMic }); }}
        onContextMenu={() => !gif && setPicking(!picking)}
      >
        {icons.mic}
        {listening && <Level value={level} />}
      </button>
      {(
        [
          ["recSystem", icons.sound, t("record.system"), gif],
          ["recClicks", icons.click, t("record.clicks"), false],
          ["recKeys", icons.keys, `${t("record.keys")} · ${t("prefs.recKeysHint")}`, false],
        ] as const
      ).map(([key, icon, title, silent]) => (
        <button
          key={key}
          className={`${button} ${settings[key] && !silent ? lit : ""}`}
          aria-label={title}
          aria-pressed={settings[key]}
          disabled={silent}
          title={silent ? t("record.gifSilent") : title}
          onClick={() => set({ [key]: !settings[key] })}
        >
          {icon}
        </button>
      ))}
    </>
  );

  // In a box of its own: the glass is always positioned relative.
  const menu = picking && mics && (
    <div className="absolute bottom-full left-[486px] mb-2 w-[290px]">
      <Glass thickness="standard" className="rounded-xl">
        <div role="menu" className="p-[5px] font-medium">
          {[{ id: null as string | null, name: t("record.micDefault") }, ...mics.list].map((one) => (
            <button
              key={one.id ?? ""}
              role="menuitemradio"
              aria-checked={settings.recMic && settings.recMicDevice === one.id}
              onClick={() => {
                manual();
                set({ recMic: true, recMicDevice: one.id });
                setPicking(false);
              }}
              className={row}
            >
              <span className="w-3 shrink-0">{settings.recMic && settings.recMicDevice === one.id && "✓"}</span>
              <span className="truncate">{one.name}</span>
              {settings.recMic && settings.recMicDevice === one.id && <span className="ml-auto"><Level value={level} wide /></span>}
            </button>
          ))}
          <hr className="mx-[9px] my-[5px] h-px border-0 bg-gc-line" />
          <button
            role="menuitemradio"
            aria-checked={!settings.recMic}
            onClick={() => {
              set({ recMic: false });
              setPicking(false);
            }}
            className={row}
          >
            <span className="w-3 shrink-0">{!settings.recMic && "✓"}</span>
            {t("record.noMic")}
          </button>
        </div>
      </Glass>
    </div>
  );

  return { controls, menu, warning };
}

/** A microphone's level, 0 to 1, as a green bar. */
function Level({ value, wide }: { value: number; wide?: boolean }) {
  return (
    <span
      role="meter"
      aria-label={t("record.level")}
      aria-valuenow={Math.round(value * 100)}
      className={`block h-1 overflow-hidden rounded-full bg-gc-fill-h ${wide ? "w-[46px]" : "absolute bottom-0.5 w-5"}`}
    >
      <span className="block h-full rounded-full bg-gc-success transition-[width] duration-100" style={{ width: `${Math.min(100, Math.sqrt(value) * 100)}%` }} />
    </span>
  );
}
