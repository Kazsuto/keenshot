import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { icons } from "../components/icon";
import type { ProjectChange, ProjectView, Rect, Reframe, Span, Speed, Zoom } from "../commands";
import { clamp } from "../editor/annotations";
import { locale, t, type Key } from "../i18n";
import { CROP, cropOf, drawn, FACTOR, flipped, gap, moved, recorded, retimed, room, sourceAt, SPEED, stacked, turnedLeft, zoomOf, zoomRect, type Size } from "./framing";
import { applyTyped, button, Numeric, Search, Time, type Searching } from "./ProjectFields";
import { Still } from "./ProjectPoster";
import { Seg } from "./Preferences";
import { keptGuide } from "./ProjectGuide";
import { DipFields, SoundFields } from "./ProjectSounds";
import { lasts, second, stamp } from "./projectTime";

export type Lane = "zoom" | "mask" | "silence" | "speed" | "drawing" | "sound" | "dip";
export type Pick = { lane: Lane; index: number };
/**
 * The zoom, the mask, the crop, the frame of a step or the area of a note being placed on the picture; without an index, a
 * new one over `span`. A zoom and a frame count from the corner of what the film keeps, an area from that of the film.
 */
export type Aiming = { lane: "zoom" | "mask" | "crop" | "step" | "note"; index: number | null; span: Span; rect: Rect };
type Edit = ProjectView["edit"];

const LANES: [Lane, Key][] = [["zoom", "project.zooms"], ["mask", "project.masks"], ["silence", "project.silences"], ["speed", "project.speeds"], ["drawing", "project.drawings"], ["sound", "project.sounds"], ["dip", "project.dips"]];
const NAMES: Record<Lane, Key> = { zoom: "project.zoom", mask: "project.mask", silence: "project.silence", speed: "project.speed", drawing: "project.drawn", sound: "project.sound", dip: "project.dipped" };

const spansOf = (edit: Edit, lane: Lane): (Span | null)[] =>
  lane === "silence" ? edit.silence : { zoom: edit.zooms, mask: edit.masks, speed: edit.speeds, drawing: edit.drawings, sound: edit.sounds, dip: edit.dips }[lane].map(([span]) => span);

const zoomChange = (index: number | null, zoom: Zoom, span: Span): ProjectChange =>
  ({ zoom: { ...zoom, index, span } });

const speedChange = (index: number | null, { percent, muted = false, enter = 0, exit = 0 }: Omit<Speed, "span">, span: Span): ProjectChange =>
  ({ speed: { index, span, percent, muted, enter, exit } });

/** Two of them never overlap: the other items can. */
const alone = (lane: Lane) => lane === "zoom" || lane === "speed";

/** The same item over another passage, whole or by one of its edges. */
function placed(edit: Edit, { lane, index }: Pick, span: Span, side: keyof Span | "all"): ProjectChange {
  if (lane === "zoom") return zoomChange(index, edit.zooms[index][1], span);
  if (lane === "mask") return { mask: { index, span, rect: edit.masks[index][1] } };
  if (lane === "drawing") return { drawing: { ...edit.drawings[index][1], index, span } };
  if (lane === "speed") return speedChange(index, edit.speeds[index][1], span);
  if (lane === "sound") {
    const [shown, clip] = edit.sounds[index];
    return { sound: { index, at: span.start, clip: retimed(clip, shown!, span, side) } };
  }
  if (lane === "dip") return { dip: { ...edit.dips[index][1], index, span } };
  return { silence: { index, span } };
}

function removed({ lane, index }: Pick): ProjectChange {
  if (lane === "zoom") return { removeZoom: index };
  if (lane === "mask") return { removeMask: index };
  if (lane === "drawing") return { removeDrawing: index };
  if (lane === "speed") return { removeSpeed: index };
  if (lane === "sound") return { removeSound: index };
  if (lane === "dip") return { removeDip: index };
  return { removeSilence: index };
}

export const AIMS: Record<Aiming["lane"], { title: Key; hint: Key }> = {
  zoom: { title: "project.aimZoom", hint: "project.zoomContent" },
  mask: { title: "project.aimMask", hint: "project.maskHint" },
  crop: { title: "editor.crop", hint: "project.cropHint" },
  step: { title: "project.guideFrame", hint: "project.guideFrameHint" },
  note: { title: "project.noteArea", hint: "project.noteAreaHint" },
};

/** What the crop keeps of the picture. */
const kept = ([w, h]: Size, { crop }: { crop?: Reframe["crop"] }): Rect => crop ?? [0, 0, w, h];

export function keptSize(size: Size, reframe: { crop?: Reframe["crop"] }): Size {
  const [left, top, right, bottom] = kept(size, reframe);
  return [right - left, bottom - top];
}

/** The size of the picture to aim on: a zoom or a step only shows what the film keeps. */
export const aimSize = (edit: Edit, size: Size, lane: Aiming["lane"]) => insideKept(lane) ? keptSize(size, { crop: edit.kept }) : lane === "note" ? edit.film : size;
export const insideKept = (lane: Aiming["lane"]) => lane === "zoom" || lane === "step";

/** The crop, over the whole film. */
export const cropAt = (edit: Edit, size: Size): Aiming => ({ lane: "crop", index: null, span: { start: 0, end: edit.duration }, rect: kept(size, edit.reframe) });

/** The frame of a step of the guide, where its picture is now. */
export function stepAt(edit: Edit, index: number): Aiming {
  const { shown, area: [l, t, r, b] } = edit.guide!.steps[index];
  const [left, top] = edit.kept;
  return { lane: "step", index, span: { start: shown!, end: shown! + 1 }, rect: [l - left, t - top, r - left, b - top] };
}

/** `suggested`: a new zoom starts from this one. */
export function aimAt(edit: Edit, size: Size, lane: "zoom" | "mask", index: number | null, span: Span, suggested?: Zoom): Aiming {
  const [w, h] = size;
  if (lane === "zoom") {
    const [left, top, right, bottom] = edit.kept;
    const { center: [x, y], factor } = suggested ?? (index === null ? { center: [(left + right) / 2, (top + bottom) / 2], factor: 2 } : edit.zooms[index][1]);
    return { lane, index, span, rect: zoomRect(aimSize(edit, size, lane), [x - left, y - top], factor) };
  }
  return { lane, index, span, rect: index === null ? [w * 0.4, h * 0.4, w * 0.6, h * 0.6] : edit.masks[index][1] };
}

export function aimed(edit: Edit, size: Size, { lane, index, span, rect }: Aiming): ProjectChange {
  if (lane === "mask") return { mask: { index, span, rect } };
  if (lane === "crop") return { reframe: { ...edit.reframe, crop: cropOf(size, rect) } };
  const [left, top] = edit.kept;
  if (lane === "step") {
    const inside = aimSize(edit, size, lane);
    const [l, t, r, b] = cropOf(inside, rect) ?? [0, 0, ...inside];
    const frame: Rect = [l + left, t + top, r + left, b + top];
    const guide = keptGuide(edit.guide!);
    return { guide: { ...guide, steps: guide.steps.map((step, i) => i === index ? { ...step, frame } : step) } };
  }
  const { center: [x, y], factor } = zoomOf(aimSize(edit, size, lane), rect);
  const zoom = index === null ? { enter: second / 2, exit: second / 2, smooth: true } : edit.zooms[index][1];
  return zoomChange(index, { ...zoom, span, center: [x + left, y + top], factor }, span);
}

/** The protected picture without its zoom, as recorded, and the rectangle to draw, move or stretch on it. */
export function Aim({ address, at, size, aiming, onChange }: { address: (at: number) => string; at: number; size: Size; aiming: Aiming; onChange: (rect: Rect) => void }) {
  const sheet = useRef<SVGSVGElement>(null);
  const gesture = useRef<{ from: [number, number]; rect?: Rect }>(null);
  const [w, h] = size;
  const { rect, lane } = aiming;
  const [left, top, right, bottom] = rect;
  const zoom = lane === "zoom";
  const crop = lane === "crop" || lane === "step" || lane === "note";
  const least = crop ? CROP : undefined;
  const third = (from: number, to: number) => [1, 2].map((n) => from + ((to - from) * n) / 3);
  const point = (e: PointerEvent): [number, number] => {
    const at = new DOMPoint(e.clientX, e.clientY).matrixTransform(sheet.current!.getScreenCTM()!.inverse());
    return [clamp(at.x, 0, w), clamp(at.y, 0, h)];
  };
  // Without `rect`, the pointer draws from `from`; with it, it moves that rectangle.
  const grab = (from?: [number, number], rect?: Rect) => (e: PointerEvent) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    sheet.current!.setPointerCapture(e.pointerId);
    gesture.current = { from: from ?? point(e), rect };
  };
  const corners: [number, number][] = [[left, top], [right, top], [right, bottom], [left, bottom]];
  const nudge = (e: KeyboardEvent) => {
    const [x, y] = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key] ?? [0, 0];
    if (!x && !y) return;
    e.preventDefault();
    const step = w / 100;
    onChange(e.shiftKey ? drawn(size, [left, top], [Math.max(left, right + (zoom ? x + y : x) * step), Math.max(top, bottom + (zoom ? (x + y) * h / w : y) * step)], zoom, least)
      : moved(size, rect, x * step, y * step));
  };
  return <>
    <Still address={address} at={at} label={t("project.aimPicture")} className="absolute inset-0 size-full object-contain" />
    <svg ref={sheet} viewBox={`0 0 ${w} ${h}`} className="absolute inset-0 size-full cursor-crosshair touch-none"
      onPointerDown={grab()}
      onPointerMove={e => {
        const now = gesture.current;
        if (!now || !sheet.current!.hasPointerCapture(e.pointerId)) return;
        const [x, y] = point(e);
        const { from: [ax, ay], rect } = now;
        onChange(rect ? moved(size, rect, x - ax, y - ay) : drawn(size, now.from, [x, y], zoom, least));
      }}
      onLostPointerCapture={() => { gesture.current = null; }}>
      <path fillRule="evenodd" className="pointer-events-none fill-black/50" d={`M0 0H${w}V${h}H0ZM${left} ${top}H${right}V${bottom}H${left}Z`} />
      {crop && <path data-thirds className="pointer-events-none stroke-white/60" vectorEffect="non-scaling-stroke"
        d={third(left, right).map((x) => `M${x} ${top}V${bottom}`).join("") + third(top, bottom).map((y) => `M${left} ${y}H${right}`).join("")} />}
      <rect x={left} y={top} width={right - left} height={bottom - top} tabIndex={0} role="application"
        aria-label={t(AIMS[lane].title)} aria-roledescription={t("project.aimKeys")}
        onKeyDown={nudge} onPointerDown={e => grab(point(e), rect)(e)}
        vectorEffect="non-scaling-stroke" strokeWidth={2}
        className={"cursor-move stroke-gc-primary focus-visible:stroke-white " + (lane === "mask" ? "fill-black/70" : "fill-transparent")} />
      {corners.map(([x, y], i) => <circle key={i} cx={x} cy={y} r={Math.max(w, h * 16 / 9) / 90} onPointerDown={grab(corners[(i + 2) % 4])}
        className={"fill-white stroke-gc-primary " + (i % 2 ? "cursor-nesw-resize" : "cursor-nwse-resize")} vectorEffect="non-scaling-stroke" strokeWidth={2} />)}
    </svg>
  </>;
}

/** The zooms, masks, silences, speeds, drawings and sounds under the ruler: dragged, stretched by their edges, or moved with the arrows. */
export function Lanes({ edit, drawing, pick, view: { left, size }, busy, snap, onPick, onChange, onSuggested, onHide }: {
  onSuggested: (lane: Lane, index: number) => void; onHide: (hidden: boolean) => void;
  /** They are being drawn: a row that comes would move the picture under the hand. */
  drawing: boolean;
  edit: Edit; pick?: Pick; view: { left: number; size: number }; busy: boolean;
  snap: (time: number, width: number) => number; onPick: (pick: Pick) => void; onChange: (change: ProjectChange, span: Span) => void;
}) {
  const [draft, setDraft] = useState<Pick & { span: Span; side: keyof Span | "all" }>();
  const grabbed = useRef<{ side: keyof Span | "all"; at: number; span: Span }>(null);
  // An edit can renumber the items: it ends the move under way, by the pointer or a held key.
  useLayoutEffect(() => { grabbed.current = null; setDraft(undefined); }, [edit, busy]);
  const reach = (item: Pick, side: keyof Span | "all", from: Span, by: number, width?: number) => {
    const all = spansOf(edit, item.lane);
    const saved = all[item.index]!;
    const spans = alone(item.lane) ? all : [saved];
    const shown = spans.filter(s => s !== null);
    const near = (time: number) => width ? snap(time, width) : time;
    const { start, end } = from;
    const clip = item.lane === "sound" ? edit.sounds[item.index][1] : undefined;
    if (clip && side === "all") {
      const to = clamp(near(start + by), 0, edit.duration - 1);
      return { start: to, end: Math.min(edit.duration, to + clip.length) };
    }
    // An edge cannot show more than the sound has.
    const free = clip ? { start: Math.max(0, saved.start - clip.start), end: Math.min(edit.duration, saved.start + clip.total - clip.start) }
      : room(shown, shown.indexOf(saved), edit.duration);
    if (side === "start") return { start: clamp(near(start + by), free.start, end - 1), end };
    if (side === "end") return { start, end: clamp(near(end + by), start + 1, free.end) };
    const to = clamp(near(start + by), free.start, free.end - (end - start));
    return { start: to, end: to + end - start };
  };
  const commit = () => {
    if (!draft) return;
    setDraft(undefined);
    const before = spansOf(edit, draft.lane)[draft.index];
    if (before && (before.start !== draft.span.start || before.end !== draft.span.end)) onChange(placed(edit, draft, draft.span, draft.side), draft.span);
  };
  // Drawings and sounds often last together: each one keeps a row where it can be seen and taken.
  // ponytail: every block in view is a node, up to 1,000 drawings. Draw only the rows on screen if that ever lags.
  const rows = useMemo(() => ({ drawing: stacked(spansOf(edit, "drawing")), sound: stacked(spansOf(edit, "sound")) }), [edit]);
  const place = (time: number) => clamp(100 * (time - left) / size, 0, 100);
  const block = (lane: Lane, index: number, saved: Span) => {
    const chosen = pick?.lane === lane && pick.index === index;
    const span = draft?.lane === lane && draft.index === index ? draft.span : saved;
    if (span.end <= left || span.start >= left + size) return null;
    // The film's own time changes with a speed: only its edges move.
    const still = lane === "speed";
    const handle = (side: keyof Span | "all") => ({
      onPointerDown: (e: PointerEvent) => {
        if (busy || e.button !== 0) return;
        e.stopPropagation();
        e.currentTarget.setPointerCapture(e.pointerId);
        grabbed.current = { side, at: e.clientX, span };
        // The choice removes the fields of the previous item: what is typed in one applies to it first.
        applyTyped();
        onPick({ lane, index });
      },
      onPointerMove: (e: PointerEvent) => {
        const from = grabbed.current;
        if (still && side === "all" || from?.side !== side || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
        const width = e.currentTarget.closest("[data-lane]")!.getBoundingClientRect().width;
        const by = Math.round((e.clientX - from.at) * size / width);
        if (by || draft) setDraft({ lane, index, side, span: reach({ lane, index }, side, from.span, by, width) });
      },
      // Taking an edge also takes the focus, whose loss elsewhere must not end the drag.
      onLostPointerCapture: () => { grabbed.current = null; commit(); },
      onKeyDown: (e: KeyboardEvent) => {
        const way = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
        if (!way || busy || still && side === "all") return;
        e.preventDefault();
        e.stopPropagation();
        if (e.repeat && !draft) return;
        setDraft({ lane, index, side, span: reach({ lane, index }, side, span, way * (e.shiftKey ? second : second / 10)) });
      },
      onKeyUp: commit,
      onBlur: commit,
    });
    return <div key={index} className={"absolute inset-y-0 flex min-w-2 overflow-hidden rounded " + (chosen ? "z-10 bg-gc-primary text-white" : "bg-gc-ink-2 text-gc-bg") + (lane === "drawing" && edit.drawingsHidden ? " opacity-40" : "")}
      style={{ left: place(span.start) + "%", width: place(span.end) - place(span.start) + "%" }}>
      <button aria-pressed={chosen} aria-label={`${t(NAMES[lane])} ${index + 1}, ${stamp(span.start)} – ${stamp(span.end)}`}
        className={"min-w-0 flex-1 touch-none truncate px-3 text-left" + (still ? "" : " cursor-grab")} onClick={() => onPick({ lane, index })} {...handle("all")}>
        {lane === "zoom" ? "×" + Number(edit.zooms[index][1].factor.toFixed(2)) : still ? "×" + edit.speeds[index][1].percent / 100
          : lane === "sound" ? t(edit.sounds[index][1].under == null ? "project.music" : "project.voice")
          : lane === "dip" ? edit.dips[index][1].percent + " %" : index + 1}
      </button>
      {(["start", "end"] as const).map(side => <span key={side} role="slider" tabIndex={0} aria-label={`${t(NAMES[lane])} ${index + 1}, ${t(side === "start" ? "retouch.start" : "retouch.end")}`}
        aria-valuemin={0} aria-valuemax={edit.duration} aria-valuenow={span[side]} aria-valuetext={stamp(span[side])}
        className={"absolute inset-y-0 w-2 cursor-ew-resize touch-none bg-black/25 " + (side === "start" ? "left-0" : "right-0")} {...handle(side)} />)}
    </div>;
  };
  return <div className="max-h-[84px] shrink-0 space-y-1 overflow-y-auto">
    {LANES.filter(([lane]) => lane !== "drawing" || !drawing).map(([lane, label]) => {
      const spans = spansOf(edit, lane);
      const suggested: Span[] = lane === "silence" ? edit.pauses : (lane === "zoom" ? edit.suggestions : lane === "speed" ? edit.waits : []).map(([span]) => span);
      const [suggestion, see]: [Key, Key] = lane === "zoom" ? ["project.suggestion", "project.suggestionSee"] : [lane === "speed" ? "project.wait" : "project.pause", "project.waitSee"];
      const drawings = lane === "drawing";
      const row = lane === "drawing" || lane === "sound" ? rows[lane] : undefined;
      const hide = t(edit.drawingsHidden ? "project.drawingsShow" : "project.drawingsHide");
      return spans.length + suggested.length > 0 && <div key={lane} className="flex items-start gap-3 pr-2">
        <span className="flex h-6 w-28 items-center gap-1"><span className="min-w-0 flex-1 truncate">{t(label)}</span>
          {drawings && <button className={button + " px-1 py-0.5"} aria-label={hide} title={hide} aria-pressed={edit.drawingsHidden} disabled={busy} onClick={() => onHide(!edit.drawingsHidden)}>{icons.hide}</button>}
        </span>
        <div className="min-w-0 flex-1 space-y-1">{Array.from({ length: row ? 1 + Math.max(...row) : 1 }, (_, n) =>
        <div key={n} data-lane className="relative h-6 rounded bg-gc-fill">{spans.map((span, i) => span && (!row || row[i] === n) && block(lane, i, span))}
          {suggested.map((span, i) => span.end > left && span.start < left + size && <button key={"s" + i} disabled={busy} onClick={() => onSuggested(lane, i)}
            className="absolute inset-y-0 min-w-2 truncate rounded border border-dashed border-gc-primary text-center hover:bg-gc-fill-h"
            style={{ left: place(span.start) + "%", width: place(span.end) - place(span.start) + "%" }}
            aria-label={`${t(suggestion)} ${i + 1}, ${stamp(span.start)} – ${stamp(span.end)}`} title={t(see)}>?</button>)}
        </div>)}</div>
      </div>;
    })}
  </div>;
}

type Proposal = { name: string; label: string; text: string; accept: string; change: ProjectChange; span: Span };

/** What KeenShot proposes: each one seen, accepted or refused, or all of them at once. */
function Proposals({ rows, see, refuse, all, onSee, onChange }: {
  rows: Proposal[]; see: string; refuse: (index: number) => ProjectChange; all: [text: string, change: ProjectChange][];
  onSee: (index: number) => void; onChange: (change: ProjectChange, span?: Span) => void;
}) {
  return <>
    <ul className="flex max-h-28 shrink-0 flex-col gap-1 overflow-y-auto">
      {rows.map(({ name, label, text, accept, change, span }, i) => <li key={span.start} className="flex gap-1">
        <button className={button + " min-w-0 flex-1 truncate text-left tabular-nums"} aria-label={`${name}, ${label}`} title={see} onClick={() => onSee(i)}>{text}</button>
        <button className={button} aria-label={`${t("project.accept")}, ${name}`} title={accept} onClick={() => onChange(change, span)}>✓</button>
        <button className={button} aria-label={`${t("project.refuse")}, ${name}`} title={t("project.refuse")} onClick={() => onChange(refuse(i))}>✕</button>
      </li>)}
    </ul>
    {rows.length > 1 && <div className="flex flex-wrap gap-1">
      {all.map(([text, change]) => <button key={text} className={button} onClick={() => onChange(change)}>{text}</button>)}
    </div>}
  </>;
}

/** The zooms KeenShot proposes: each one seen on the picture, accepted or refused. */
export function Suggestions({ edit, onSee, onChange }: {
  edit: Edit; onSee: (index: number) => void; onChange: (change: ProjectChange, span?: Span) => void;
}) {
  const { suggestions, settled } = edit;
  if (!suggestions.length && !settled) return null;
  return <div className="flex flex-col gap-1 border-t border-gc-line pt-2">
    <strong>{t("project.suggestions")}</strong>
    {suggestions.length > 0 && <>
      <p className="text-gc-ink-2">{t("project.suggestionsHint")}</p>
      <Proposals see={t("project.suggestionSee")} refuse={index => ({ refuseZoom: index })} onSee={onSee} onChange={onChange}
        all={[[t("project.acceptAll"), "acceptZooms"], [t("project.refuseAll"), { refuseZoom: null }]]}
        rows={suggestions.map(([span, zoom], i) => ({
          name: `${t("project.suggestion")} ${i + 1}`, label: `${stamp(span.start)} – ${stamp(span.end)}`, text: stamp(span.start),
          accept: t("project.accept"), change: zoomChange(null, zoom, span), span,
        }))} />
    </>}
    {settled && <button className={button + " self-start"} title={t("project.suggestAgainHint")} onClick={() => onChange("suggestAgain")}>{t("project.suggestAgain")}</button>}
  </div>;
}

type Proposed = Searching & { edit: Edit; onSee: (index: number) => void; onChange: (change: ProjectChange, span?: Span) => void };

/** The waits KeenShot finds in the take: each one played as it is, sped up or refused. */
export function Waits({ edit: { waits }, onSee, onChange, ...search }: Proposed) {
  // The film redraws the page at each picture while it plays, and there can be hundreds of waits.
  const rows = useMemo(() => waits.map(([span, speed, saved], i) => {
    const length = span.end - span.start;
    const lengths = `${lasts(length)} → ${lasts(length - saved)}`;
    return {
      name: `${t("project.wait")} ${i + 1}`, label: `${stamp(span.start)}, ${lengths}`, text: `${stamp(span.start).slice(0, 8)} · ${lengths}`,
      accept: `${t("project.accept")} (×${speed.percent / 100})`, change: speedChange(null, speed, span), span,
    };
  }), [waits, locale]);
  return <Search title={t("project.waits")} hint={t("project.waitsHint")} find={t("project.waitsFind")} {...search}>
    {waits.length > 0 && <Proposals see={t("project.waitSee")} refuse={index => ({ refuseWait: index })} onSee={onSee} onChange={onChange}
      all={[[t("project.waitsAccept"), "acceptWaits"], [t("project.waitsRefuse"), { refuseWait: null }]]}
      rows={rows} />}
  </Search>;
}

/** The silences KeenShot finds in the take: each one played as it is, cut out of the film or left. */
export function Pauses({ edit: { pauses }, onSee, onChange, ...search }: Proposed) {
  const rows = useMemo(() => pauses.map((span, i) => {
    const length = lasts(span.end - span.start);
    return {
      name: `${t("project.pause")} ${i + 1}`, label: `${stamp(span.start)}, ${length}`, text: `${stamp(span.start).slice(0, 8)} · ${length}`,
      accept: t("project.cut"), change: { acceptPauses: i }, span,
    };
  }), [pauses, locale]);
  return <Search title={t("project.pauses")} hint={t("project.pausesHint")} find={t("project.pausesFind")} says={{ none: "project.pausesNone" }} {...search}>
    {pauses.length > 0 && <Proposals see={t("project.waitSee")} refuse={index => ({ refusePause: index })} onSee={onSee} onChange={onChange}
      all={[[t("project.pausesAccept"), { acceptPauses: null }], [t("project.waitsRefuse"), { refusePause: null }]]}
      rows={rows} />}
  </Search>;
}

/** The crop, the turns, the flip and the surroundings of the whole film. */
export function Reframing({ edit, onCrop, onDress, onChange }: { edit: Edit; onCrop: () => void; onDress: () => void; onChange: (change: ProjectChange) => void }) {
  const { crop, mirror, turns } = edit.reframe;
  const tip = (key: Key) => ({ "aria-label": t(key), title: t(key) });
  return <div className="flex flex-col gap-1 border-t border-gc-line pt-2">
    <div className="flex justify-between"><strong>{t("project.reframe")}</strong><span className="tabular-nums text-gc-ink-2">{edit.film.join(" × ")}</span></div>
    <div className="flex flex-wrap gap-1">
      <button className={button} aria-pressed={!!crop} onClick={onCrop}>{t("editor.crop")}</button>
      <button className={button} {...tip("editor.turnLeft")} onClick={() => onChange({ reframe: turnedLeft(edit.reframe) })}>{icons.rotate}</button>
      <button className={button} {...tip("editor.flip")} onClick={() => onChange({ reframe: flipped(edit.reframe) })}>{icons.flip}</button>
      <button className={button} disabled={!crop && !mirror && !turns} title={t("project.reframeReset")} onClick={() => onChange({ reframe: { crop: null, mirror: false, turns: 0 } })}>{t("project.reset")}</button>
    </div>
    <p className="text-gc-ink-2">{t("project.reframeHint")}</p>
    <button className={button + " self-start"} aria-pressed={!!edit.backdrop} title={t("project.backdropHint")} onClick={onDress}>{t("project.backdrop")}</button>
  </div>;
}

/** Adds an item over the selection, and sets the chosen one. */
export function Items({ edit, range, pick, onPick, onAim, onDraw, onWatch, onChange }: {
  /** Plays the film from just before a passage. */
  onWatch: (span: Span) => void;
  /** Over one of them, or the selection. */
  onDraw: (span: Span) => void;
  edit: Edit; range: Span; pick?: Pick; onPick: (pick?: Pick) => void;
  onAim: (lane: "zoom" | "mask", index: number | null, span: Span) => void; onChange: (change: ProjectChange, span?: Span) => void;
}) {
  const chosen = useRef<HTMLSelectElement>(null);
  useEffect(() => { if (pick) chosen.current?.scrollIntoView({ block: "start" }); }, [pick?.lane, pick?.index]);
  const zooms = spansOf(edit, "zoom").filter(span => span !== null);
  // Those of a passage removed inside the selection count too: they come back with it.
  const [from, to] = [sourceAt(edit.parts, range.start), sourceAt(edit.parts, range.end - 1) + 1];
  const crowded = (items: Edit["zooms"] | Edit["speeds"]) => items.some(([, { span }]) => span.start < to && from < span.end);
  const span = pick && spansOf(edit, pick.lane)[pick.index];
  const zoom = pick?.lane === "zoom" ? edit.zooms[pick.index]?.[1] : undefined;
  const drawing = pick?.lane === "drawing" ? edit.drawings[pick.index]?.[1] : undefined;
  const speed = pick?.lane === "speed" ? edit.speeds[pick.index]?.[1] : undefined;
  const length = span ? span.end - span.start : 0;
  const start = zoom && span ? gap(zooms, span.end, length, edit.duration) : undefined;
  const all = LANES.flatMap(([lane]) => spansOf(edit, lane).map((span, index) => ({ lane, index, span })));
  const respan = (next: Span, side: keyof Span) => {
    // A sound that starts elsewhere plays the same.
    const whole = pick?.lane === "sound" && side === "start";
    if (pick && next.start < (whole ? edit.duration : next.end)) onChange(placed(edit, pick, next, whole ? "all" : side), next);
  };
  const rezoom = (change: Partial<Zoom>) => zoom && span && pick && onChange({ zoom: { ...zoom, ...change, index: pick.index, span } }, span);
  const respeed = (change: Partial<Speed>) => speed && span && pick && onChange(speedChange(pick.index, { ...speed, ...change }, span), span);
  // A ramp fits in the source passage, whose length a cut or a speed inside changes.
  const faded = zoom ?? drawing ?? speed;
  const inner = faded ? faded.span.end - faded.span.start : 0;
  const refade = (change: { enter?: number; exit?: number }) =>
    speed ? respeed(change) : drawing && span && pick ? onChange({ drawing: { ...drawing, ...change, index: pick.index, span } }, span) : rezoom(change);
  const ramps: [Key, Key] = zoom ? ["project.enter", "project.exit"] : speed ? ["project.speedEnter", "project.speedExit"] : ["project.fadeIn", "project.fadeOut"];
  const ramp = (side: "enter" | "exit", other = 0) => faded && <Time label={t(ramps[side === "enter" ? 0 : 1])}
    value={faded[side] ?? 0} max={inner - other} commit={ticks => ticks !== (faded[side] ?? 0) && refade({ [side]: ticks })} />;
  return <>
    <div className="flex flex-wrap gap-1 border-t border-gc-line pt-2">
      <button className={button} disabled={crowded(edit.zooms)} title={t(crowded(edit.zooms) ? "project.zoomCrowded" : "project.onSelection")} onClick={() => onAim("zoom", null, range)}>{t("project.zoom")}</button>
      <button className={button} title={t("project.onSelection")} onClick={() => onAim("mask", null, range)}>{t("project.addMask")}</button>
      <button className={button} title={t("project.silenceHint")} onClick={() => onChange({ silence: { index: null, span: range } }, range)}>{t("project.addSilence")}</button>
      <button className={button} disabled={crowded(edit.speeds)} title={t(crowded(edit.speeds) ? "project.speedCrowded" : "project.speedAdd")} onClick={() => onChange(speedChange(null, { percent: 200 }, range), range)}>{t("project.speed")}</button>
      <button className={button} title={t("project.drawHint")} onClick={() => onDraw(range)}>{t("project.drawMode")}</button>
    </div>
    {all.length > 0 && <select ref={chosen} className="rounded-md border border-gc-line bg-gc-bg px-1.5 py-1" aria-label={t("project.items")}
      value={pick ? pick.lane + pick.index : ""} onChange={e => onPick(all.find(({ lane, index }) => lane + index === e.target.value))}>
      <option value="">{t("project.items")}</option>
      {all.map(({ lane, index, span }) => <option key={lane + index} value={lane + index}>
        {t(NAMES[lane])} {index + 1} · {span ? stamp(span.start) : t("project.itemRemoved")}</option>)}
    </select>}
    {pick && span === null && <p>{t("project.itemRemovedHint")}</p>}
    {/* What is still being typed belongs to one item: it goes with it. */}
    {pick && span && <Fragment key={pick.lane + pick.index}>
      <Time label={t("retouch.start")} value={span.start} max={edit.duration} commit={start => start !== span.start && respan({ ...span, start }, "start")} />
      <Time label={t("retouch.end")} value={span.end} max={edit.duration} commit={end => end !== span.end && respan({ ...span, end }, "end")} />
      {zoom && <>
        <Numeric label={t("project.factor")} value={Number(zoom.factor.toFixed(2))} min={FACTOR.min} max={FACTOR.max} step={0.01} commit={factor => rezoom({ factor })} />
        {ramp("enter", zoom.exit)}
        {ramp("exit", zoom.enter)}
        <label className="flex items-center gap-2"><input type="checkbox" checked={zoom.smooth} onChange={e => rezoom({ smooth: e.target.checked })} />{t("project.smooth")}</label>
        {edit.follows && <label className="flex items-center gap-2"><input type="checkbox" checked={!!zoom.follow}
          onChange={e => rezoom({ follow: e.target.checked ? { sensitivity: 50, softness: 50 } : undefined })} />{t("project.follow")}</label>}
        {zoom.follow && <>
          <Numeric label={t("project.sensitivity")} value={zoom.follow.sensitivity} min={0} max={100} commit={sensitivity => rezoom({ follow: { ...zoom.follow!, sensitivity } })} />
          <Numeric label={t("project.softness")} value={zoom.follow.softness} min={0} max={100} commit={softness => rezoom({ follow: { ...zoom.follow!, softness } })} />
        </>}
        {edit.backdrop && <div className="flex items-center justify-between gap-1">{t("project.zoomWhat")}
          <Seg small label={t("project.zoomWhat")} options={[[0, t("project.zoomFilm")], [1, t("project.zoomWhole")]]} value={Number(!!zoom.whole)} onChange={whole => rezoom({ whole: whole === 1 })} />
        </div>}
        {(zoom.follow || !zoom.whole || !edit.backdrop) && <p className="text-gc-ink-2">{t(zoom.follow ? "project.followHint" : "project.zoomContent")}</p>}
      </>}
      {speed && <>
        <Numeric label={t("project.speedFactor")} value={speed.percent / 100} min={SPEED.min} max={SPEED.max} step={0.01} commit={factor => respeed({ percent: Math.round(factor * 100) })} />
        {ramp("enter", speed.exit)}
        {ramp("exit", speed.enter)}
        <div className="flex items-center justify-between gap-1"><span className="tabular-nums">{lasts(recorded(edit.parts, span))} → {lasts(length)}</span>
          <button className={button} title={t("project.speedWatchHint")} onClick={() => onWatch(span)}>{t("project.speedWatch")}</button></div>
        <label className="flex items-center gap-2"><input type="checkbox" checked={!!speed.muted} onChange={e => respeed({ muted: e.target.checked })} />{t("project.speedMuted")}</label>
        <p className="text-gc-ink-2">{t("project.speedHint")}</p>
      </>}
      {drawing && <>
        {ramp("enter", drawing.exit)}
        {ramp("exit", drawing.enter)}
        {edit.drawingsHidden && <p role="status">{t("project.drawingsOut")}</p>}
      </>}
      {pick.lane === "sound" && <SoundFields edit={edit} index={pick.index} onChange={onChange} />}
      {pick.lane === "dip" && <DipFields edit={edit} index={pick.index} onChange={onChange} />}
      <div className="flex flex-wrap gap-1">
        {drawing && <button className={button} onClick={() => onDraw(span)}>{t("project.redrawn")}</button>}
        {(pick.lane === "zoom" || pick.lane === "mask") && <button className={button} onClick={() => onAim(pick.lane as "zoom" | "mask", pick.index, span)}>{t("project.redraw")}</button>}
        {zoom && <>
          <button className={button} disabled={start === undefined} onClick={() => {
            const copy = { start: start!, end: start! + length };
            onChange(zoomChange(null, zoom, copy), copy);
          }}>{t("project.duplicate")}</button>
          <button className={button} disabled={edit.zooms.length < 2} onClick={() => onChange({ zoomFactor: zoom.factor }, span)}>{t("project.factorAll")}</button>
        </>}
      </div>
    </Fragment>}
    {pick && <button className={button + " self-start text-gc-record"} onClick={() => {
      onPick();
      onChange(removed(pick), span ?? undefined);
    }}>{t("project.delete")}</button>}
  </>;
}
