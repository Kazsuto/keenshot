import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import type { Guide, GuideStep, ProjectChange, ProjectView } from "../commands";
import { t, type Key } from "../i18n";
import { button } from "./ProjectFields";
import { stamp } from "./projectTime";

type Edit = ProjectView["edit"];
type Click = Edit["clicks"][number];

/** As many as a project takes, and as long. */
const MOST = 200;
const LONGEST = 1000;
const TITLE = 200;

const WORDS: Record<Click["kind"], Key> = {
  mark: "project.guideMark", left: "project.guideLeft", double: "project.guideDouble", right: "project.guideRight", middle: "project.guideMiddle",
};
/** What a step says until the user writes it. Nobody knows what a mark is for. */
const first = ({ at, kind }: Click): GuideStep => ({ at, text: kind === "mark" ? "" : t(WORDS[kind]) });

/** The guide as the project keeps it, without what the core says of each step. */
export const keptGuide = ({ title, steps }: NonNullable<Edit["guide"]>): Guide => ({ title, steps: steps.map(({ at, text, frame }) => ({ at, text, frame })) });

/** The steps taken out, with their words and their frame, for when they come back. A window has one project for its whole life. */
const removed = new Map<number, GuideStep>();

/** What the panel of the film says of its guide. */
export function GuideEntry({ edit, onOpen }: { edit: Edit; onOpen: () => void }) {
  const found = edit.clicks.length > 0;
  return <div className="flex flex-col gap-1 border-t border-gc-line pt-2">
    <strong>{t("project.guide")}</strong>
    <p className="text-gc-ink-2">{t(found || edit.guide ? "project.guideHint" : "project.guideNone")}</p>
    <button className={button + " self-start"} aria-pressed={!!edit.guide} disabled={!found && !edit.guide} onClick={onOpen}>{t(edit.guide ? "project.guideOpen" : "project.guideMake")}</button>
  </div>;
}

/**
 * The clicks of the film, and the words and the picture of those that are steps. What changes goes to the project one edit
 * after the other, and nothing here waits for it: a click on a button also ends the text being typed.
 */
export function ProjectGuide({ edit, at, busy, exporting, onSee, onFrame, onChange, onExport, onDone, onSaving }: {
  edit: Edit; at: number; busy: boolean; exporting: boolean;
  onSee: (time: number) => void;
  /** Draws the frame of a step of the project. */
  onFrame: (index: number) => void;
  onChange: (change: ProjectChange) => Promise<unknown>; onExport: (pdf: boolean) => void; onDone: () => void; onSaving: (on: boolean) => void;
}) {
  const saved = edit.guide && keptGuide(edit.guide);
  /** What the project does not have yet; null for no guide. */
  const [draft, setDraft] = useState<Guide | null>();
  /** The one it refused stays here until another change. */
  const [refused, setRefused] = useState<Guide>();
  const [running, setRunning] = useState(false);
  /** What was asked for waits for the last change. */
  const [next, setNext] = useState<"done" | "pdf" | "markdown" | { frame: number }>();
  const guide = draft === undefined ? saved : draft;
  const pending = draft !== undefined && draft !== refused;
  const save = useEffectEvent(async (draft: Guide | null) => {
    setRunning(true);
    const kept = JSON.stringify(draft) === JSON.stringify(saved) || await onChange({ guide: draft });
    if (kept) setDraft(now => now === draft ? undefined : now);
    else {
      if (draft) setRefused(draft);
      // One that could not be deleted is still there.
      else setDraft(undefined);
      setNext(undefined);
    }
    setRunning(false);
  });
  useEffect(() => { if (pending && !running && !busy) void save(draft); }, [draft, pending, running, busy]);
  useLayoutEffect(() => {
    onSaving(pending);
    return () => onSaving(false);
  }, [pending]);
  const go = useEffectEvent((what: NonNullable<typeof next>) => {
    setNext(undefined);
    if (what === "done") return onDone();
    if (typeof what === "string") return onExport(what === "pdf");
    const index = saved?.steps.findIndex(step => step.at === what.frame) ?? -1;
    if (index >= 0) onFrame(index);
  });
  useEffect(() => { if (next && !pending && !busy) go(next); }, [next, pending, busy]);

  /** What the project refused goes to it once more first: only what is on screen leaves. */
  const ask = (what: NonNullable<typeof next>) => { setRefused(undefined); setNext(what); };

  const steps = guide?.steps ?? [];
  const change = (steps: GuideStep[], title = guide?.title ?? "") => setDraft({ title, steps });
  const rewrite = (at: number, patch: Partial<GuideStep>) => change(steps.map(step => step.at === at ? { ...step, ...patch } : step));
  const toggle = (click: Click, step?: GuideStep) => {
    if (step) removed.set(step.at, step);
    change(step ? steps.filter(one => one !== step) : [...steps, removed.get(click.at) ?? first(click)].sort((a, b) => a.at - b.at));
    onSee(click.shown);
  };
  // A step can outlive its mark.
  const orphans = (edit.guide?.steps ?? []).flatMap(({ at, shown }) =>
    shown === null || edit.clicks.some(click => click.at === at) ? [] : [{ at, shown, kind: "mark", hidden: false } as Click]);
  const rows = [...edit.clicks, ...orphans].sort((a, b) => a.at - b.at);
  const included = steps.filter(step => rows.some(row => row.at === step.at));
  const aside = steps.length - included.length;
  const chosen = edit.clicks.filter(({ kind, hidden }) => kind !== "mark" && !hidden).slice(0, MOST);
  const create = () => {
    setDraft({ title: t("project.guide"), steps: chosen.map(first) });
    if (chosen.length) onSee(chosen[0].shown);
  };
  const list = useRef<HTMLOListElement>(null);
  const seen = rows.find(row => row.shown === at)?.at;
  useEffect(() => { list.current?.querySelector("[aria-current]")?.scrollIntoView({ block: "nearest" }); }, [seen]);

  return <div className="flex w-[340px] flex-col gap-2 overflow-y-auto px-1">
    <div className="flex items-center gap-2">
      <strong className="mr-auto">{t("project.guide")}</strong>
      {guide && <button className={button} onClick={() => setDraft(null)}>{t("project.guideRemove")}</button>}
      <button className={button} onClick={() => setNext("done")}>{t("editor.done")}</button>
    </div>
    {!guide ? <>
      <p>{t("project.guideHint")}</p>
      <p className="text-gc-ink-2">{t("project.guideOut")}</p>
      <button className={button + " bg-gc-primary text-white hover:bg-(--gc-primary-h)"} onClick={create}>{chosen.length ? t("project.guideStart").replace("{n}", String(chosen.length)) : t("project.guideMake")}</button>
    </> : <>
      <Text label={t("project.guideTitle")} value={guide.title} most={TITLE} onChange={title => change(steps, title)} />
      <ol ref={list} aria-label={t("project.guideSteps")} className="flex min-h-32 flex-1 flex-col gap-1 overflow-y-auto">
        {rows.map(row => {
          const step = steps.find(one => one.at === row.at);
          const number = step && included.indexOf(step) + 1;
          const name = (number ? t("project.guideStep").replace("{n}", String(number)) + " · " : "") + stamp(row.shown);
          const current = row.at === seen;
          return <li key={row.at} aria-current={current ? "step" : undefined} className="rounded-lg bg-gc-bg aria-[current]:bg-gc-fill-h">
            <div className="flex items-center gap-2 px-2">
              <input type="checkbox" checked={!!step} disabled={!step && steps.length >= MOST} aria-label={t("project.guideKeep") + " " + stamp(row.shown)} onChange={() => toggle(row, step)} />
              <button className="flex min-w-0 flex-1 items-center gap-2 py-1.5 text-left" aria-label={name} onClick={() => onSee(row.shown)}>
                <span className="w-[3ch] text-right font-semibold tabular-nums">{number ?? "–"}</span>
                <span className={"min-w-0 flex-1 truncate" + (step?.text ? "" : " text-gc-muted")}>{current ? "" : step ? step.text || t("project.guideEmpty") : t(WORDS[row.kind])}</span>
                <span className="font-mono text-gc-muted tabular-nums">{stamp(row.shown)}</span>
              </button>
            </div>
            {current && step && <div className="flex flex-col gap-1.5 px-2 pb-2">
              <Text label={t("project.guideText")} value={step.text} most={LONGEST} lines onChange={text => rewrite(row.at, { text })} />
              {row.hidden ? <p className="text-gc-ink-2">{t("project.guideHidden")}</p> : edit.clicks.includes(row) && <div className="flex flex-wrap gap-1">
                <button className={button} onClick={() => ask({ frame: row.at })}>{t("project.guideFrame")}</button>
                {step.frame && <button className={button} onClick={() => rewrite(row.at, { frame: null })}>{t("project.guideAuto")}</button>}
              </div>}
            </div>}
          </li>;
        })}
      </ol>
      {aside > 0 && <p className="text-gc-ink-2">{t("project.guideAside").replace("{n}", String(aside))}</p>}
      {!included.length && <p className="text-gc-ink-2">{t("project.guideNothing")}</p>}
      <div className="flex flex-wrap gap-2">
        <button className={button + " bg-gc-primary text-white hover:bg-(--gc-primary-h)"} disabled={exporting || !included.length} onClick={() => ask("pdf")}>{t("project.guidePdf")}</button>
        <button className={button} disabled={exporting || !included.length} onClick={() => ask("markdown")}>{t("project.guideMarkdown")}</button>
      </div>
    </>}
  </div>;
}

/** Words that change once the field is left: one step for "undo". */
export function Text({ label, value, most, lines, onChange }: { label: string; value: string; most: number; lines?: boolean; onChange: (text: string) => void }) {
  const [typed, setTyped] = useState<string>();
  const props = {
    "aria-label": label, placeholder: label, value: typed ?? value, maxLength: most,
    className: "w-full rounded-md border border-gc-line bg-gc-bg px-2 py-1 select-text",
    onChange: (e: { target: { value: string } }) => setTyped(e.target.value),
    onBlur: () => { if (typed !== undefined && typed !== value) onChange(typed); setTyped(undefined); },
  };
  return lines ? <textarea {...props} rows={3} className={props.className + " resize-none"} /> : <input {...props} />;
}
