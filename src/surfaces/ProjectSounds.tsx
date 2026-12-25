import { useState } from "react";
import { call, DRAW_FULL, type Clip, type ProjectChange, type ProjectView, type Span } from "../commands";
import { t, type Key } from "../i18n";
import { button, Numeric, Time } from "./ProjectFields";
import { lasts, second, stamp } from "./projectTime";

type Edit = ProjectView["edit"];

/** What is left of the music under a voice or in a passage, until it is changed. */
const UNDER = 30;

/** Music comes in quietly and goes away by itself; a voice is there at once, and lowers the music. */
export const newClip = ([sound, total]: [string, number], voice: boolean): Omit<Clip, "at"> => ({
  sound, total, start: 0, length: total,
  ...(voice ? { percent: 100, enter: 0, exit: 0, under: UNDER } : { percent: 50, enter: second, exit: 2 * second }),
});

/** Why a sound did not come in. */
export const refusal = (error: unknown): Key => ({
  [DRAW_FULL]: "project.soundFull", "sound too long": "project.soundLong", "no sound": "project.soundEmpty",
} as Record<string, Key>)[String(error)] ?? "project.soundFailed";

/** Adds music or a voice at the head of the ruler, and lowers the music over the selection. */
export function AddSounds({ edit, at, range, onSaving, onChange }: {
  edit: Edit; at: number; range: Span; onSaving: (on: boolean) => void; onChange: (change: ProjectChange, target: number) => Promise<unknown>;
}) {
  const [failed, setFailed] = useState<Key>();
  const start = Math.min(at, edit.duration - 1);
  const add = async (voice: boolean) => {
    setFailed(undefined);
    onSaving(true);
    try {
      const next = await call("project_document", { action: "addSound" });
      if (next?.added) await onChange({ sound: { index: null, at: start, clip: { at: start, ...newClip(next.added, voice) } } }, start);
    } catch (error) {
      console.error(error);
      setFailed(refusal(error));
    } finally {
      onSaving(false);
    }
  };
  return <div className="flex flex-col gap-1 border-t border-gc-line pt-2">
    <strong>{t("project.sounds")}</strong>
    <p className="text-gc-ink-2">{t("project.soundsHint")}</p>
    <div className="flex flex-wrap gap-1">
      <button className={button} title={t("project.soundFiles")} onClick={() => void add(false)}>{t("project.music")}…</button>
      <button className={button} title={t("project.soundFiles")} onClick={() => void add(true)}>{t("project.voice")}…</button>
      {edit.sounds.some(([, { under }]) => under == null) && <button className={button} title={t("project.dipHint")}
        onClick={() => void onChange({ dip: { index: null, span: range, percent: UNDER } }, range.start)}>{t("project.dip")}</button>}
    </div>
    {failed && <p role="alert" className="text-gc-record">{t(failed)}</p>}
  </div>;
}

/** What a cut of `range` does to the sounds that start inside. */
export function SoundsMoved({ edit, range }: { edit: Edit; range: Span }) {
  const starts = edit.sounds.flatMap(([span]) => span && range.start < span.start && span.start < range.end ? [span.start - range.start] : []);
  if (!starts.length || range.end - range.start >= edit.duration) return null;
  return <p role="status">{t("project.soundsMoved").replace("{n}", String(starts.length)).replace("{time}", lasts(Math.max(...starts)))}</p>;
}

/** The settings of one added sound, whose place the fields of every item give. */
export function SoundFields({ edit, index, onChange }: { edit: Edit; index: number; onChange: (change: ProjectChange, span: Span) => void }) {
  const [span, clip, moved] = edit.sounds[index];
  if (!span) return null;
  const { total, start, length, percent, enter = 0, exit = 0, under } = clip;
  const set = (change: Partial<Clip>) => onChange({ sound: { index, at: span.start, clip: { ...clip, ...change } } }, span);
  const quiet = edit.silence.find(other => other && other.start < span.end && span.start < other.end);
  return <>
    <Numeric label={t("project.soundLevel")} value={percent} min={0} max={200} commit={percent => set({ percent })} />
    <Time label={t("project.soundFrom")} value={start} max={total - 1} commit={next => next !== start && set({ start: next, length: Math.min(length, total - next) })} />
    <Time label={t("project.soundIn")} value={enter} max={length - exit} commit={next => next !== enter && set({ enter: next })} />
    <Time label={t("project.soundOut")} value={exit} max={length - enter} commit={next => next !== exit && set({ exit: next })} />
    <label className="flex items-center gap-2"><input type="checkbox" checked={under != null} onChange={e => set({ under: e.target.checked ? UNDER : null })} />{t("project.soundVoice")}</label>
    {under != null && <Numeric label={t("project.under")} value={under} min={0} max={100} commit={under => set({ under })} />}
    {moved > 0 && <p role="status">{t("project.soundJoin").replace("{time}", lasts(moved))}</p>}
    {quiet && <p role="status">{t("project.soundQuiet").replace("{time}", stamp(Math.max(quiet.start, span.start)))}</p>}
  </>;
}

/** How low the music goes in a passage. */
export function DipFields({ edit, index, onChange }: { edit: Edit; index: number; onChange: (change: ProjectChange, span: Span) => void }) {
  const [span, { percent }] = edit.dips[index];
  return span && <Numeric label={t("project.under")} value={percent} min={0} max={100} commit={percent => onChange({ dip: { index, span, percent } }, span)} />;
}
