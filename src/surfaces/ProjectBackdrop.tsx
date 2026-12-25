import { useEffect, useEffectEvent, useLayoutEffect, useState } from "react";
import { type Backdrop, call, DRAW_FULL, type ProjectChange, type ProjectView, projectDrawing } from "../commands";
import { encoded, type Size } from "../editor/board";
import { MINE } from "../editor/ColorPicker";
import { DEFAULT_ID, DEFAULT_STYLE, type Format, type Style, paintUnder, pictureOf, sanitizeStyle } from "../editor/style";
import { StylePanel } from "../editor/StylePanel";
import { t, type Key } from "../i18n";
import { loadPrefs, PREFS } from "./Editor";
import { button } from "./ProjectFields";
import { hex, rgb } from "./PointerLook";
import { keptSize } from "./ProjectFraming";
import type { Look } from "./profiles";

type Edit = ProjectView["edit"];

/** A band has a colour of its own: a film has no edges to find one on. */
const FIRST: Look = { style: { ...DEFAULT_STYLE, insetColor: "#ffffff" }, cover: false, blurred: false };
/** The longest side of a painted background, as for a picture the user adds. */
const LONGEST = 2560;
/** The picture of the background is not on this computer: it cannot be painted another way. */
export const LOST = "lost picture";
/** How long the settings stay still before the film gets them, in ms. */
const QUIET = 350;

export const lookOf = ({ paint, format, align, padding, inset, insetColor, radius, shadow, opacity, picture, blur, cover }: Backdrop): Look => ({
  style: sanitizeStyle({ ...paint, ...(picture ? {} : { strength: blur }), format, align, padding, inset, insetColor: hex(insetColor), radius, shadow, opacity }),
  cover, blurred: !picture,
});

/** The shape a background is painted in. The core makes it cover the film whatever becomes of its shape. */
function sheet(edit: Edit, size: Size, format: Format): Size {
  const [w, h] = keptSize(size, edit.reframe);
  const [a, b] = format === "auto" ? (edit.reframe.turns % 2 ? [h, w] : [w, h]) : format.split(":").map(Number);
  const short = Math.min(w, h, (LONGEST * Math.min(a, b)) / Math.max(a, b));
  return [a, b].map((side) => Math.round((side * short) / Math.min(a, b))) as Size;
}

/** The background as the image editor paints it, alone and opaque. */
async function painted(style: Style, [w, h]: Size, picture: ImageBitmap | null) {
  const ctx = new OffscreenCanvas(w, h).getContext("2d")!;
  const all = { x: 0, y: 0, w, h };
  paintUnder(ctx, { w, h, frame: all, content: all, trim: all, radius: 0, device: null }, { ...style, shadow: "none", tilt: "none" }, Math.min(w, h) / 1080, "", picture);
  // A colour can let what is behind through.
  ctx.globalCompositeOperation = "destination-over";
  ctx.fillStyle = "#ffffff";
  ctx.fillRect(0, 0, w, h);
  return projectDrawing(await encoded(ctx.getImageData(0, 0, w, h)));
}

/** Which wallpaper this PC has now. The project gets no path: only a print of it. */
async function wallpaperPrint() {
  const stamp = new TextEncoder().encode(await call("wallpaper_stamp"));
  return Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", stamp)), (n) => n.toString(16).padStart(2, "0")).join("");
}

/** What the project keeps of a look. The background is painted again only when it changes; with `today`, a wallpaper is the one this PC has now. */
export async function backdropOf({ style, cover, blurred }: Look, edit: Edit, size: Size, today = false): Promise<Backdrop> {
  const { fill, effect, strength, format, align, padding, inset, insetColor, radius, shadow, opacity } = style;
  const saved = edit.backdrop;
  const base = {
    format: format as Backdrop["format"], cover: cover && format !== "auto", align, padding, inset, insetColor: rgb(insetColor ?? "#ffffff"),
    radius, shadow, opacity, blur: strength,
  };
  if (blurred) return base;
  const paint = { fill, effect, strength, size: sheet(edit, size, format), wallpaper: fill.kind === "wallpaper" ? await wallpaperPrint() : undefined };
  if (saved?.picture) {
    const before = lookOf(saved).style;
    const source = JSON.stringify(fill) === JSON.stringify(before.fill);
    const alike = source && effect === before.effect && strength === before.strength;
    const lost = source && fill.kind === "picture" && !(await pictureOf(fill));
    const another = paint.wallpaper !== saved.paint?.wallpaper;
    // A picture that is not on this computer, or a wallpaper that is another one now: a new format does not change the background.
    if (alike && (lost || (another ? !today : String(paint.size) === String(saved.paint?.size)))) return { ...base, picture: saved.picture, paint: saved.paint };
  }
  const picture = await pictureOf(fill, true);
  // Never another background in its place.
  if (!picture && (fill.kind === "picture" || fill.kind === "wallpaper")) throw LOST;
  return { ...base, picture: await painted(style, paint.size, picture), paint };
}

/** The surroundings of the film. They show at once in the panel, and in the film once a gesture ends: one edit for each. */
export function ProjectBackdrop({ edit, size, busy, onChange, onDone, onSaving, onRefused }: {
  edit: Edit; size: Size; busy: boolean; onChange: (change: ProjectChange) => Promise<unknown>; onDone: () => void; onSaving: (on: boolean) => void; onRefused: () => void;
}) {
  const saved = edit.backdrop && lookOf(edit.backdrop);
  /** What the film does not have yet; null for no surroundings. */
  const [draft, setDraft] = useState<Look | null>();
  const [running, setRunning] = useState(false);
  /** The pointer still holds a setting. */
  const [held, setHeld] = useState(false);
  const [leaving, setLeaving] = useState(false);
  const [failed, setFailed] = useState<Key>();
  const [prefs, setPrefs] = useState(loadPrefs);
  const look = draft === undefined ? saved : draft;
  const pending = draft !== undefined;
  const change = (patch: Partial<Look>) => {
    setFailed(undefined);
    setDraft((now) => ({ ...((now === undefined ? saved : now) ?? FIRST), ...patch }));
  };
  /** The film is where it is now, not where it was when the setting changed. */
  const send = useEffectEvent(onChange);
  const save = async (draft: Look | null) => {
    setRunning(true);
    try {
      if (JSON.stringify(draft) !== JSON.stringify(saved)) await send({ backdrop: draft && (await backdropOf(draft, edit, size)) });
    } catch (error) {
      console.error(error);
      setLeaving(false);
      onRefused();
      setFailed(error === DRAW_FULL ? "project.backdropFull" : error === LOST ? "project.backdropLost" : "project.editFailed");
    }
    // Another change came meanwhile: it starts from this one.
    setDraft((now) => (now === draft ? undefined : now));
    setRunning(false);
  };
  useEffect(() => {
    if (draft === undefined || running || busy || held) return;
    const timer = setTimeout(() => void save(draft), leaving ? 0 : QUIET);
    return () => clearTimeout(timer);
  }, [draft, running, busy, held, leaving]);
  useLayoutEffect(() => {
    onSaving(pending);
    return () => onSaving(false);
  }, [pending]);
  useEffect(() => { if (leaving && !pending && !busy) onDone(); }, [leaving, pending, busy]);
  const onKey = useEffectEvent((e: KeyboardEvent) => {
    // The first Escape closes the colours or the gradient.
    if (e.key === "Escape" && !document.querySelector(":popover-open")) setLeaving(true);
  });
  useEffect(() => {
    const free = () => setHeld(false);
    const ends = ["pointerup", "pointercancel", "blur"];
    ends.forEach((name) => window.addEventListener(name, free));
    window.addEventListener("keydown", onKey);
    return () => {
      ends.forEach((name) => window.removeEventListener(name, free));
      window.removeEventListener("keydown", onKey);
    };
  }, []);
  const addMine = (color: string) => {
    const now = loadPrefs();
    const next = { ...now, mine: [...now.mine, color].slice(-MINE) };
    localStorage.setItem(PREFS, JSON.stringify(next));
    setPrefs(next);
  };
  return (
    // A list keeps the pointer to itself: its release may never come.
    <div className="flex w-[245px] flex-col gap-2 overflow-y-auto px-1" onPointerDownCapture={(e) => { if (!(e.target as Element).closest("select")) setHeld(true); }}>
      <strong>{t("project.backdrop")}</strong>
      <p>{t("project.backdropHint")}</p>
      <button className={button + " bg-gc-primary text-white hover:bg-(--gc-primary-h)"} onClick={() => setLeaving(true)}>{t("editor.done")}</button>
      {failed && <p role="alert" className="text-gc-record">{t(failed)}</p>}
      <StylePanel look={look?.style ?? null} presetId={DEFAULT_ID} mine={prefs.mine} recent={prefs.recent} onAddMine={addMine}
        onLook={(style) => { if (style) change({ style }); else setDraft(null); return true; }}
        onSaveError={(error) => { console.error(error); setFailed("project.failure"); }}
        film={{ blurred: !!look?.blurred, cover: !!look?.cover, onFilm: change }} />
    </div>
  );
}
