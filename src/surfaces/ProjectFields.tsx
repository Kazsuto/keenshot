import { useEffect, useRef, useState, type ReactNode } from "react";
import { t, type Key } from "../i18n";
import { parseTime, stamp } from "./projectTime";

/** The buttons of the project windows' sheets and of the shelf. */
export const action = "rounded-lg bg-gc-fill px-3 py-1.5 text-[13px] font-medium hover:bg-gc-fill-h disabled:opacity-50";
export const primary = "rounded-lg bg-gc-primary px-3 py-1.5 text-[13px] font-medium text-white hover:bg-(--gc-primary-h) disabled:opacity-50";
export const button = "rounded-md bg-gc-fill px-2 py-1 hover:bg-gc-fill-h aria-pressed:bg-gc-primary aria-pressed:text-white disabled:opacity-40";
export const field = "rounded-md border border-gc-line bg-gc-bg px-1.5 py-1 text-right font-mono tabular-nums";

/** The focus leaves a field after the press that takes it: what is typed there applies first. */
export const applyTyped = () => { if (document.activeElement?.matches("input, textarea")) (document.activeElement as HTMLElement).blur(); };

export function Time({ label, value, max, commit }: { label: string; value: number; max: number; commit: (time: number) => void }) {
  const [draft, setDraft] = useState<string>();
  const ticks = parseTime(draft, max);
  const valid = ticks !== undefined;
  return <label className="flex items-center justify-between gap-1">{label}
    <input className={field + " w-[18ch] aria-invalid:border-gc-record"} value={draft ?? stamp(value)}
      aria-invalid={draft !== undefined && !valid}
      onFocus={e => e.currentTarget.select()} onChange={e => setDraft(e.target.value)}
      onBlur={() => { if (valid) commit(ticks); setDraft(undefined); }}
      onKeyDown={e => {
        if (e.key === "Escape") setDraft(undefined);
        if (e.key === "Enter" && valid) { commit(ticks); setDraft(undefined); e.currentTarget.select(); }
      }} />
  </label>;
}

/** A number applied on Enter or when the field is left; an invalid one goes back to `value`. */
export function Numeric({ label, value, min, max, step = 1, disabled, commit }: {
  label: string; value: number; min: number; max: number; step?: number; disabled?: boolean; commit: (value: number) => void;
}) {
  return <label className="flex items-center justify-between gap-1">{label}
    <input key={value} type="number" disabled={disabled} className={field + " w-24"} min={min} max={max} step={step} defaultValue={value}
      onKeyDown={e => { if (e.key === "Enter") e.currentTarget.blur(); }}
      onBlur={e => {
        const n = e.currentTarget.valueAsNumber;
        const valid = e.currentTarget.validity.valid && Number.isFinite(n);
        e.currentTarget.value = String(value);
        if (valid && value !== n) commit(n);
      }} />
  </label>;
}

const SAYS = { running: "project.waitsRunning", none: "project.waitsNone", failed: "project.waitsFailed", unheard: "project.cleanUnheard" } as const;

/** How a search through the take goes. `running`: this one or another, and there is one at a time. */
export type Searching = { state?: keyof typeof SAYS; running: boolean; onFind: () => void; onStop: () => void };

/** A search through the take, with what it found. Without `find`, there is nothing more to look for. */
export function Search({ title, hint, find, says, state, running, onFind, onStop, children }: Searching & {
  title: string; hint: string; find?: string; says?: Partial<Record<keyof typeof SAYS, Key>>; children?: ReactNode;
}) {
  const said: Key | undefined = state && { ...SAYS, ...says }[state];
  // The panel scrolls: an answer or its settings would come under its edge, out of sight.
  const last = useRef<HTMLParagraphElement>(null);
  const shown = `${said} ${!find}`;
  const before = useRef(shown);
  useEffect(() => {
    if (before.current !== shown && (said || !find)) last.current?.scrollIntoView({ block: "nearest" });
    before.current = shown;
  }, [shown]);
  return <div className="flex flex-col gap-1 border-t border-gc-line pt-2">
    <strong>{title}</strong>
    <p className="text-gc-ink-2">{hint}</p>
    {children}
    {find && <div className="flex flex-wrap items-center gap-1">
      <button className={button} disabled={running} onClick={onFind}>{find}</button>
      {state === "running" && <button className={button} onClick={onStop}>{t("project.waitsStop")}</button>}
    </div>}
    <p ref={last} role="status" className={state === "failed" ? "text-gc-record" : "text-gc-ink-2"}>{said && t(said)}</p>
  </div>;
}
