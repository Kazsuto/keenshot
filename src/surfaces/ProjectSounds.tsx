import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useEffectEvent, useRef, useState, type RefObject } from "react";
import { call, DRAW_FULL, type Clean, type Clip, type ProjectChange, type ProjectView, type Span } from "../commands";
import { locale, t, type Key } from "../i18n";
import { button, Numeric, Search, Time, type Searching } from "./ProjectFields";
import { InputLevel } from "./ProjectRecording";
import { lasts, second, stamp } from "./projectTime";

type Edit = ProjectView["edit"];

/** The longest voice or music, in ticks. */
const LONGEST = 1800 * second;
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
  "no voice": "project.voiceNone",
} as Record<string, Key>)[String(error)] ?? "project.soundFailed";

/** Adds music or a voice at the head of the ruler, and lowers the music over the selection. */
export function AddSounds({ edit, at, range, said, onSaid, onRecord, onSaving, onChange }: {
  edit: Edit; at: number; range: Span; onSaving: (on: boolean) => void; onChange: (change: ProjectChange, target: number) => Promise<unknown>;
  /** How the last one ended, when there is something to say. */
  said?: Key; onSaid: (said?: Key) => void; onRecord: () => void;
}) {
  const start = Math.min(at, edit.duration - 1);
  const add = async (voice: boolean) => {
    onSaid();
    onSaving(true);
    try {
      const next = await call("project_document", { action: "addSound" });
      if (next?.added) await onChange({ sound: { index: null, at: start, clip: { at: start, ...newClip(next.added, voice) } } }, start);
    } catch (error) {
      console.error(error);
      onSaid(refusal(error));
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
      <button className={button} title={t("project.voiceRecordHint")} disabled={at >= edit.duration} onClick={() => { onSaid(); onRecord(); }}>{t("project.voiceRecord")}</button>
      {edit.sounds.some(([, { under }]) => under == null) && <button className={button} title={t("project.dipHint")}
        onClick={() => void onChange({ dip: { index: null, span: range, percent: UNDER } }, range.start)}>{t("project.dip")}</button>}
    </div>
    {said && <p role="alert" className="text-gc-record">{t(said)}</p>}
  </div>;
}

/** Records a voice from `start` while the film plays without its sound. The end of either ends the other. */
export function Voice({ preview, start, at, film, since, onFilm, onSaving, onEnd }: {
  preview: string; start: number; at: number;
  /** "late" once the film had to wait or failed: what is said would not be over its picture any more. */
  film: "still" | "playing" | "late";
  /** When the film started, on the clock of the microphone. */
  since: RefObject<number | undefined>;
  onFilm: (running: boolean) => void; onSaving: (on: boolean) => void;
  onEnd: (added: [string, number] | null | undefined, said?: Key) => Promise<void>;
}) {
  const [state, setState] = useState<"opening" | "open" | "ending" | "held">("opening");
  const [level, setLevel] = useState<number>();
  const [heard, setHeard] = useState(false);
  const ended = useRef(false);
  const opening = useRef<Promise<void>>(undefined);
  const end = useEffectEvent(async (keep: boolean, said?: Key) => {
    if (ended.current) return;
    ended.current = true;
    setState("ending");
    onFilm(false);
    // A microphone that is still opening can't be closed yet.
    await opening.current;
    const from = since.current;
    const kept = keep && from !== undefined;
    try {
      const next = await call("project_document", { action: kept ? { keepVoice: { from } } : "dropVoice" });
      await onEnd(next?.added, keep && !kept ? "project.voiceUnstarted" : said);
    } catch (error) {
      console.error(error);
      if (!kept || error === "no voice") return onEnd(null, refusal(error));
      ended.current = false;
      setState("held");
    }
  });
  const open = useEffectEvent(async () => {
    try {
      await call("project_document", { action: { recordVoice: { preview, at: start } } });
      if (ended.current) return;
      setState("open");
      onFilm(true);
    } catch (error) {
      console.error(error);
      if (ended.current) return;
      ended.current = true;
      await onEnd(null, error === DRAW_FULL ? "project.soundFull" : error === "recording" ? "project.voiceBusy" : "project.voiceFailed");
    }
  });
  useEffect(() => {
    onSaving(true);
    const off = getCurrentWindow().listen<number>("project:voice", ({ payload }) => {
      if (payload < 0) return void end(true, "project.voiceLost");
      setLevel(payload);
      if (payload > 0) setHeard(true);
    });
    void off.then(() => { if (!ended.current) opening.current = open(); });
    return () => {
      const running = !ended.current;
      ended.current = true;
      void off.then(async stop => {
        stop();
        await opening.current;
        if (running) await call("project_document", { action: "dropVoice" });
      });
      onSaving(false);
    };
  }, []);
  const over = film !== "playing" || at - start >= LONGEST;
  useEffect(() => { if (state === "open" && over) void end(true, film === "late" ? "project.voiceLate" : undefined); }, [state, over]);
  const spoken = at - start;
  return <div className="flex w-[245px] flex-col gap-2 overflow-auto px-1">
    <strong>{t("project.voiceRecord")}</strong>
    {state === "held" ? <p role="alert" className="text-gc-record">{t("project.voiceHeld")}</p> :
    <p role="status">{t(state === "opening" ? "project.voiceOpening" : spoken > 0 ? "project.voiceOn" : "project.voiceSoon")}</p>}
    <p className="flex justify-between"><InputLevel name={t("record.mic")} value={level} missing={false} /><span className="tabular-nums">{lasts(spoken)}</span></p>
    {!heard && spoken > 2 * second && <p role="alert" className="text-gc-warn">{t("project.voiceQuiet")}</p>}
    <button autoFocus className={button + " bg-gc-primary text-white hover:bg-(--gc-primary-h)"} disabled={state === "ending"} onClick={() => void end(true)}>{t("project.voiceKeep")}</button>
    <button className={button} disabled={state === "ending"} onClick={() => void end(false)}>{t("project.cancel")}</button>
  </div>;
}

/** What a cut of `range` does to the sounds that start inside. */
export function SoundsMoved({ edit, range }: { edit: Edit; range: Span }) {
  // Nothing follows a removed end, for a sound that starts with it either.
  const end = range.end === edit.duration;
  const starts = edit.sounds.flatMap(([span]) => span && (range.start < span.start || end && range.start === span.start) && span.start < range.end ? [span.start - range.start] : []);
  if (!starts.length || range.end - range.start >= edit.duration) return null;
  if (end) return <p role="status">{t("project.soundsGone").replace("{n}", String(starts.length))}</p>;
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

/** Takes down the noise of a voice and brings it to the usual level, once KeenShot has listened to it. */
export function Cleaning({ clean, onChange, ...search }: Searching & { clean?: Clean; onChange: (clean: Clean | null) => void }) {
  const gain = clean && new Intl.NumberFormat(locale, { maximumFractionDigits: 0, signDisplay: "exceptZero" }).format(20 * Math.log10(clean.percent / 100));
  return <Search title={t("project.clean")} hint={t("project.cleanHint")} find={clean ? undefined : t("project.cleanFind")}
    says={{ running: "project.cleanRunning", none: "project.cleanNone" }} {...search}>
    {clean && <>
      {clean.noise.length > 0 && <label className="flex items-center gap-2"><input type="checkbox" checked={clean.reduce} onChange={e => onChange({ ...clean, reduce: e.target.checked })} />{t("project.cleanNoise")}</label>}
      {clean.percent !== 100 && <label className="flex items-center gap-2"><input type="checkbox" checked={clean.level} onChange={e => onChange({ ...clean, level: e.target.checked })} />{t("project.cleanLevel").replace("{n}", gain!)}</label>}
      <button className={button + " self-start"} onClick={() => onChange(null)}>{t("project.cleanRemove")}</button>
    </>}
  </Search>;
}

/** How low the music goes in a passage. */
export function DipFields({ edit, index, onChange }: { edit: Edit; index: number; onChange: (change: ProjectChange, span: Span) => void }) {
  const [span, { percent }] = edit.dips[index];
  return span && <Numeric label={t("project.under")} value={percent} min={0} max={100} commit={percent => onChange({ dip: { index, span, percent } }, span)} />;
}
