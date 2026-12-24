import { type RefObject, useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal, flushSync } from "react-dom";
import { type ProjectChange, type ProjectView, type Span, DRAW_FULL, projectDrawing, projectPaste } from "../commands";
import { icons } from "../components/icon";
import type { Kind } from "../editor/annotations";
import { type Drawing, type Pen, type Size, PROJECT_TOOLS, fresh, opened, pastedOn, recordOf, turns } from "../editor/board";
import { type Key, t } from "../i18n";
import { Board, type BoardHandle } from "./Board";
import { DrawTools } from "./DrawTools";
import { drawingChange } from "./framing";
import { applyTyped, button, Numeric, Time } from "./ProjectFields";
import { Still } from "./ProjectPoster";
import { stamp } from "./projectTime";

type Edit = ProjectView["edit"];
/** A drawing made or changed, with when a new one shows, the number of one taken away, or an edit undone or redone. */
type Step = { put: Drawing; span: Span } | { gone: number } | { order: "undo" | "redo" };
/** What each of these kinds sets, within the limits of the core. */
const VALUES: Partial<Record<Kind, { label: Key; min: number; max: number; step?: number }>> = {
  count: { label: "project.number", min: 0, max: 999 },
  zoom: { label: "project.factor", min: 1.1, max: 10, step: 0.1 },
  spot: { label: "project.darkness", min: 0, max: 100 },
  mask: { label: "project.strength", min: 1, max: 10 },
};
/** What one project holds. */
const MOST = 1000;

/**
 * The drawings of the film at `at`, over its picture without them: moved, changed, removed, or added over `range`.
 * `first`: the one to start with, by its place.
 */
export function Drawings({ edit, url, first, film, at, range, busy, still, stage, onChange, onDone, onSaving, onRefused }: {
  edit: Edit; url: string; first?: number; film: Size; at: number; range: Span; busy: boolean; still: (at: number) => string; stage: RefObject<HTMLDivElement | null>;
  onChange: (change: ProjectChange) => Promise<unknown>; onDone: () => void; onSaving: (on: boolean) => void; onRefused: () => void;
}) {
  const [pen, setPen] = useState<Pen>({ tool: "select", color: "#ff453a", size: 2 });
  const [picked, setPicked] = useState<number>();
  const [wanted, setWanted] = useState(first);
  const [failed, setFailed] = useState<Key>();
  /** The changes on their way, one after the other: they show at once, and what was there comes back if one is refused. */
  const [steps, setSteps] = useState<Step[]>([]);
  const running = useRef(false);
  const [pasting, setPasting] = useState(false);
  /** Escape was pressed: this view closes once nothing is on its way. */
  const [leaving, setLeaving] = useState(false);
  /** The shapes read so far, by name: a record never changes. A drawing keeps its number (`id`) from one to the next. */
  const [known, setKnown] = useState<ReadonlyMap<string, Drawing>>(new Map());
  const board = useRef<BoardHandle>(null);
  const visible = edit.drawings.flatMap(([span, { picture: name }], index) => (span && span.start <= at && at < span.end ? [{ index, name }] : []));
  const missing = visible.filter(({ name }) => !known.has(name)).map(({ name }) => name).join(" ");
  useEffect(() => {
    if (!missing || busy) return;
    const controller = new AbortController();
    const read = async (name: string) => {
      const response = await fetch(`${url}/drawing/${fresh()}/0/1/${name}`, { signal: controller.signal, cache: "no-store" });
      if (!response.ok) throw Error();
      return [name, await opened(fresh(), name, await response.arrayBuffer())] as const;
    };
    Promise.all(missing.split(" ").map(read)).then((read) => {
      if (!controller.signal.aborted) setKnown((known) => new Map([...known, ...read]));
    }).catch(() => { if (!controller.signal.aborted) setFailed("project.drawUnread"); });
    return () => controller.abort();
  }, [missing, url, busy]);

  const used = new Set<number>();
  /** The number of each drawing of the project, in order. The same one twice has two. */
  const ids = edit.drawings.map(([, { picture: name }], index) => {
    const id = known.get(name)?.id;
    const own = id === undefined || used.has(id) ? -1 - index : id;
    used.add(own);
    return own;
  });
  const items = visible.flatMap(({ index, name }) => {
    const one = known.get(name);
    return one ? [{ ...one, id: ids[index] }] : [];
  });
  const shown = steps.reduce((all, step) => {
    if ("order" in step) return all;
    if ("gone" in step) return all.filter(({ id }) => id !== step.gone);
    return all.some(({ id }) => id === step.put.id) ? all.map((one) => (one.id === step.put.id ? step.put : one)) : [...all, step.put];
  }, items);
  // Its number is the one it has once it is read.
  useEffect(() => {
    if (wanted === undefined || missing) return;
    setPicked(ids[wanted]);
    setWanted(undefined);
  }, [wanted, missing]);
  // The ruler left the passage of the picked one, or an undo took it away.
  const chosen = shown.find(({ id }) => id === picked)?.id;
  /** Its place in the project, once it is there. */
  const index = chosen === undefined ? -1 : ids.indexOf(chosen);
  const item = shown.find(({ id }) => id === chosen)?.item;
  /** The highest number of the whole project: it holds others than those shown here. */
  const [highest, setHighest] = useState<number>();
  const counting = pen.tool === "count";
  useEffect(() => {
    // Read at the start, so that it is there for the first one, then after each change while numbers are laid.
    if (busy || (!counting && highest !== undefined)) return;
    const controller = new AbortController();
    fetch(`${url}/number/${fresh()}/0/1/mix`, { signal: controller.signal, cache: "no-store" })
      .then(async (response) => {
        if (!response.ok) throw Error();
        setHighest(Number(await response.text()));
      })
      .catch(() => {
        if (controller.signal.aborted) return;
        setHighest((highest) => highest ?? 0);
        setFailed("project.drawUnread");
      });
    return () => controller.abort();
  }, [counting, url, busy]);
  const number = Math.min(999, 1 + Math.max(highest ?? 0, ...[...edit.drawings.map(([, { picture }]) => known.get(picture)), ...shown].map((one) => (one?.item.kind === "count" ? one.item.value : 0))));
  const masks = useMemo(() => edit.masks.flatMap(([span, rect]) => (span && span.start <= at && at < span.end ? [rect] : [])), [edit.masks, at]);
  const full = edit.drawings.length >= MOST;
  const pending = steps.length > 0 || pasting;
  const refused = (error: unknown) => {
    console.error(error);
    setLeaving(false);
    onRefused();
    // The core has said itself that there is no picture to paste.
    setFailed(error === DRAW_FULL ? "project.drawFull" : error === "no image" ? undefined : "project.editFailed");
  };
  // What was refused stays said until a gesture made once the others are through.
  const forgive = () => { if (!pending) setFailed(undefined); };
  const follow = (step: Step) => {
    applyTyped();
    forgive();
    setSteps((steps) => [...steps, step]);
  };
  /** What is typed for the one picked before applies to it first, and the number of the next one counts it. */
  const pick = (id?: number) => {
    flushSync(applyTyped);
    setPicked(id);
  };
  const put = (one: Drawing) => {
    follow({ put: one, span: at >= range.start && at < range.end ? range : { start: at, end: edit.duration } });
    setPicked(one.id);
  };
  const remove = (id: number) => {
    follow({ gone: id });
    setPicked(undefined);
  };
  const apply = async (step: Step) => {
    if ("order" in step) return edit[step.order] && onChange(step.order);
    const index = ids.indexOf("gone" in step ? step.gone : step.put.id);
    if ("gone" in step) return index >= 0 && onChange({ removeDrawing: index });
    const name = await projectDrawing(await recordOf(step.put));
    setKnown((known) => new Map(known).set(name, { ...step.put, name }));
    const [span, old] = edit.drawings[index] ?? [];
    return onChange({ drawing: { ...old, index: index < 0 ? null : index, span: span ?? step.span, picture: name } });
  };
  useLayoutEffect(() => {
    onSaving(pending);
    return () => onSaving(false);
  }, [pending]);
  // Each one starts from the project the one before has left.
  useEffect(() => {
    if (!steps.length || busy || running.current) return;
    running.current = true;
    void apply(steps[0]).catch(refused).finally(() => {
      running.current = false;
      setSteps(([, ...rest]) => rest);
    });
  }, [steps, busy]);
  useEffect(() => { if (leaving && !pending && !busy) onDone(); }, [leaving, pending, busy]);
  const onKey = useEffectEvent((e: KeyboardEvent) => {
    const from = e.target instanceof Element ? e.target : document.body;
    if (from.matches("input:not([type=checkbox])")) return;
    const key = e.key.toLowerCase();
    if (key === "escape") setLeaving(true);
    if (!e.ctrlKey || (key !== "z" && key !== "y")) return;
    e.preventDefault();
    // A held key does not pile up more than one it could not stop.
    if (!e.repeat || !pending) follow({ order: key === "z" ? "undo" : "redo" });
  });
  useEffect(() => {
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const paste = async () => {
    if (full) return;
    forgive();
    setPasting(true);
    try {
      const one = await pastedOn(film, await projectPaste());
      if (one) put(one);
      setPen((pen) => ({ ...pen, tool: "select" }));
    } finally {
      setPasting(false);
    }
  };
  const change = (next: Pen) => {
    setPen(next);
    if (next.tool === "select") board.current?.restyle({ color: next.color === pen.color ? undefined : next.color, size: next.size === pen.size ? undefined : next.size });
    if (next.tool !== "select") setPicked(undefined);
  };
  const tip = (text: string) => ({ "aria-label": text, title: text });
  const span = edit.drawings[index]?.[0];
  const respan = (next: Span) => {
    if (next.start < next.end) void onChange(drawingChange(index, edit.drawings[index][1], next));
  };
  const values = item && VALUES[item.kind];
  return <>
    {stage.current && createPortal(<div className="absolute inset-0 grid place-items-center [container-type:size]">
      {/* The largest box of the film's shape. */}
      <div className="relative" style={{ width: `min(100cqw, 100cqh * ${film[0] / film[1]})` }}>
        {!busy && <Still key={url} address={still} at={at} label={t("project.aimPicture")} className="absolute inset-0 size-full" />}
        <Board ref={board} keys film={film} scale={film[1] / 1080} pen={pen} active={!missing && (!busy || pending) && !(counting && highest === undefined)} items={shown} masks={masks} full={full} number={number} picked={chosen}
          onPick={pick} onPut={put} onRemove={remove} />
      </div>
    </div>, stage.current)}
    <fieldset disabled={busy || pending} className="flex w-[245px] flex-col gap-2 overflow-auto px-1">
      <strong>{t("project.drawMode")}</strong>
      <p>{t(pen.tool === "mask" || item?.kind === "mask" ? "project.mosaicHint" : "project.drawHint")}</p>
      {edit.drawingsHidden && <p role="status">{t("project.drawingsOut")}</p>}
      {(edit.reframe.crop || edit.reframe.mirror || edit.reframe.turns > 0) && <p>{t("project.asRecorded")}</p>}
      <DrawTools tools={PROJECT_TOOLS} pen={pen} on tip={tip} onPen={change} onPaste={() => void paste().catch(refused)} />
      {items.length > 0 && <select className="rounded-md border border-gc-line bg-gc-bg px-1.5 py-1" aria-label={t("project.drawings")} value={index < 0 ? "" : index}
        onChange={(e) => { setPen({ ...pen, tool: "select" }); setPicked(e.target.value ? ids[Number(e.target.value)] : undefined); }}>
        <option value="">{t("project.drawings")}</option>
        {visible.map(({ index }) => <option key={index} value={index}>{t("project.drawingN").replace("{n}", String(index + 1))} · {stamp(edit.drawings[index][0]?.start ?? 0)}</option>)}
      </select>}
      {chosen !== undefined && span && <>
        <Time key={"start" + chosen} label={t("retouch.start")} value={span.start} max={edit.duration} commit={(start) => start !== span.start && void respan({ ...span, start })} />
        <Time key={"end" + chosen} label={t("retouch.end")} value={span.end} max={edit.duration} commit={(end) => end !== span.end && void respan({ ...span, end })} />
        {item && values && <Numeric key={chosen} label={t(values.label)} value={item.value} min={values.min} max={values.max} step={values.step} commit={(value) => board.current?.restyle({ value })} />}
        <div className="flex gap-1">
          <button className={button + " flex-1"} disabled={!item || !turns(item)} {...tip(t("project.drawLeft"))} onClick={() => board.current?.restyle({ turn: -Math.PI / 12 })}>↺ 15°</button>
          <button className={button + " flex-1"} disabled={!item || !turns(item)} {...tip(t("project.drawRight"))} onClick={() => board.current?.restyle({ turn: Math.PI / 12 })}>↻ 15°</button>
          <button className={button + " text-gc-record"} {...tip(t("editor.delete"))} onClick={() => remove(chosen)}>{icons.trash}</button>
        </div>
      </>}
      {(failed || full) && <p role="alert" className="text-gc-record">{t(failed ?? "project.drawFull")}</p>}
      <button className={button + " bg-gc-primary text-white hover:bg-(--gc-primary-h)"} onClick={onDone}>{t("editor.done")}</button>
    </fieldset>
  </>;
}
