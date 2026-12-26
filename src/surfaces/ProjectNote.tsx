import { useEffect, useRef, useState } from "react";
import { call, type Note, type ProjectView, type Rect, type Span } from "../commands";
import { weight } from "../files";
import { t } from "../i18n";
import { button } from "./ProjectFields";
import { Poster } from "./ProjectPoster";
import { lasts, second, stamp } from "./projectTime";

type Edit = ProjectView["edit"];
/** The files as they would leave, and the film they were made from. */
export type Packed = NonNullable<ProjectView["packed"]> & { preview: string };
/** A note being made. `land` is the film its moments and its areas were chosen in. */
type Noted = Note & { land?: string };

const MOST = 6;
const WORDS = 2000;
const LONGEST = 30 * second;

export const blank: Noted = { words: "", pictures: [], clip: null };

/**
 * What tells which picture shows at a moment, and where: once it changes, what was chosen can show something else. A zoom
 * doesn't follow the pointer where a mask hides it.
 */
export const lands = ({ parts, film, kept, reframe, backdrop, zooms, masks }: Edit) =>
  JSON.stringify([parts, film, kept, reframe, backdrop, zooms, zooms.some(([, zoom]) => zoom.follow) && masks]);

export function NoteEntry({ disabled, onOpen }: { disabled: boolean; onOpen: () => void }) {
  return <div className="flex flex-col gap-1 border-t border-gc-line pt-2">
    <strong>{t("project.note")}</strong>
    <p className="text-gc-ink-2">{t("project.noteHint")}</p>
    <button className={button + " self-start"} disabled={disabled} onClick={onOpen}>{t("project.noteOpen")}</button>
  </div>;
}

const primary = button + " bg-gc-primary text-white hover:bg-(--gc-primary-h)!";

/** The words, the pictures and the passage of a note, then all that would leave, which the user sees before the export. */
export function ProjectNote({ preview, land, note, at, range, busy, exporting, packed, onNote, onPacked, onSee, onArea, onExport, onDone }: {
  preview: string; land: string; note: Noted; at: number; range: Span; busy: boolean; exporting: boolean;
  /** Its files, once they are made and as long as the film is the same. */
  packed?: Packed;
  onNote: (note: Noted) => void; onPacked: (packed?: Packed) => void; onSee: (time: number) => void;
  /** Draws the part of a picture to keep. */
  onArea: (index: number) => void;
  onExport: (token: string) => void; onDone: () => void;
}) {
  const [state, setState] = useState<"running" | "failed">();
  const open = useRef(false);
  const running = useRef(false);
  const stop = () => { if (running.current) void call("project_document", { action: "cancelSearch" }); };
  useEffect(() => {
    open.current = true;
    return () => { open.current = false; stop(); };
  }, []);
  const moved = note.land !== land && (note.pictures.length > 0 || !!note.clip);
  const { pictures, clip } = moved ? blank : note;
  const change = (next: Partial<Note>) => { setState(undefined); onNote({ words: note.words, pictures, clip, land, ...next }); };
  const take = (index: number, area: Rect | null) => change({ pictures: pictures.map((one, i) => i === index ? { ...one, area } : one) });
  const length = range.end - range.start;
  const check = async () => {
    setState("running");
    running.current = true;
    try {
      const next = await call("project_document", { action: { packNote: { preview, note: { words: note.words, pictures, clip } } } });
      if (!open.current) return;
      if (next?.packed) onPacked({ ...next.packed, preview });
      setState(undefined);
    } catch (error) {
      const ended = error === "cancelled" || error === "expired project";
      if (!ended) console.error(error);
      if (open.current) setState(ended ? undefined : "failed");
    } finally {
      running.current = false;
    }
  };
  const top = useRef<HTMLElement>(null);
  const shown = useRef(packed);
  // The button that had the focus goes with the step it belonged to.
  useEffect(() => { if (!shown.current !== !packed) top.current?.focus(); shown.current = packed; }, [packed]);

  if (packed) return <section ref={top} tabIndex={-1} aria-label={t("project.noteReady")} className="flex w-[340px] flex-col gap-2 overflow-y-auto px-1 outline-none">
    <strong>{t("project.noteReady")}</strong>
    <ul className="flex flex-col gap-1">
      {packed.files.map(([name, bytes], i) => <li key={name} className="flex justify-between gap-2 rounded-lg bg-gc-bg px-2 py-1.5">
        {i ? <a className="underline underline-offset-2" href={"#paper-" + i} onClick={e => { e.preventDefault(); document.getElementById("paper-" + i)?.scrollIntoView({ block: "nearest" }); }}>{name}</a> : <span>{name}</span>}
        <span className="text-gc-muted tabular-nums">{weight(bytes)}</span>
      </li>)}
    </ul>
    <pre tabIndex={0} aria-label={packed.files[0][0]} className="min-h-24 shrink-0 grow basis-24 overflow-y-auto rounded-lg bg-gc-bg p-2 font-sans whitespace-pre-wrap wrap-anywhere select-text">{packed.words}</pre>
    <p>{t("project.noteWarn")}</p>
    <div className="flex flex-wrap gap-2">
      <button className={primary} disabled={exporting || busy} onClick={() => onExport(packed.token)}>{t("project.noteExport")}</button>
      <button className={button} onClick={() => onPacked()}>{t("project.noteChange")}</button>
    </div>
  </section>;

  return <section ref={top} tabIndex={-1} aria-label={t("project.note")} className="flex w-[340px] flex-col gap-2 overflow-y-auto px-1 outline-none">
    <div className="flex items-center gap-2">
      <strong className="mr-auto">{t("project.note")}</strong>
      <button className={button} onClick={onDone}>{t("editor.done")}</button>
    </div>
    <fieldset disabled={state === "running"} className="flex shrink-0 grow flex-col gap-2">
      <textarea rows={3} aria-label={t("project.noteWords")} placeholder={t("project.noteWords")} maxLength={WORDS} value={note.words}
        className="w-full resize-none rounded-md border border-gc-line bg-gc-bg px-2 py-1 select-text" onChange={e => { setState(undefined); onNote({ ...note, words: e.target.value }); }} />
      <div className="flex flex-wrap gap-1">
        <button className={button} disabled={pictures.length >= MOST || pictures.some(one => one.at === at && !one.area)}
          onClick={() => { onSee(at); change({ pictures: [...pictures, { at, area: null }] }); }}>{t("project.noteAdd")}</button>
        <button className={button} disabled={length > LONGEST || !!clip} onClick={() => change({ clip: { span: range, sound: false } })}>{t("project.noteClip").replace("{n}", lasts(length))}</button>
      </div>
      {pictures.length >= MOST && <p className="text-gc-ink-2">{t("project.noteMost")}</p>}
      {length > LONGEST && !clip && <p className="text-gc-ink-2">{t("project.noteClipLong")}</p>}
      <ul aria-label={t("project.noteAttached")} className="flex flex-col gap-1">
        {pictures.map((one, i) => {
          const name = `${t("project.notePicture")} ${i + 1}, ${stamp(one.at)}`;
          return <li key={i} className="flex flex-wrap items-center gap-1 rounded-lg bg-gc-bg p-1">
            <button className="flex grow gap-2 px-1 py-1 text-left whitespace-nowrap" aria-label={name} onClick={() => onSee(one.at)}>
              <span>{t("project.notePicture")} {i + 1}</span><span className="font-mono text-gc-muted tabular-nums">{stamp(one.at)}</span>
            </button>
            <span className="ml-auto flex gap-1">
              <button className={button} aria-pressed={!!one.area} aria-label={`${t("project.noteArea")}, ${name}`} onClick={() => onArea(i)}>{one.area ? `${one.area[2] - one.area[0]} × ${one.area[3] - one.area[1]}` : t("project.noteArea")}</button>
              {one.area && <button className={button} aria-label={`${t("project.noteAreaWhole")}, ${name}`} onClick={() => take(i, null)}>{t("project.noteAreaWhole")}</button>}
              <button className={button} aria-label={`${t("project.noteTakeOut")}, ${name}`} title={t("project.noteTakeOut")} onClick={() => change({ pictures: pictures.filter((_, other) => other !== i) })}>✕</button>
            </span>
          </li>;
        })}
        {clip && <li className="flex flex-wrap items-center gap-1 rounded-lg bg-gc-bg p-1">
          <button className="flex grow gap-2 px-1 py-1 text-left whitespace-nowrap" onClick={() => onSee(clip.span.start)}>
            <span>{t("project.notePassage")}</span><span className="font-mono text-gc-muted tabular-nums">{stamp(clip.span.start)} – {stamp(clip.span.end)}</span>
          </button>
          <label className="ml-auto flex items-center gap-1 px-1"><input type="checkbox" checked={clip.sound} onChange={e => change({ clip: { ...clip, sound: e.target.checked } })} />{t("project.noteSound")}</label>
          <button className={button} aria-label={`${t("project.noteTakeOut")}, ${t("project.notePassage")}`} title={t("project.noteTakeOut")} onClick={() => change({ clip: null })}>✕</button>
        </li>}
      </ul>
    </fieldset>
    {moved && <p role="status">{t("project.noteMoved")}</p>}
    <p role="status" className={state === "failed" ? "text-gc-record" : "text-gc-ink-2"}>{t(state === "running" ? "project.notePacking" : state === "failed" ? "project.noteFailed" : "project.noteKept")}</p>
    <div className="flex flex-wrap gap-2">
      <button className={primary} disabled={busy || state === "running" || !pictures.length && !clip} onClick={() => void check()}>{t("project.noteCheck")}</button>
      {state === "running" && <button className={button} onClick={stop}>{t("project.cancel")}</button>}
    </div>
  </section>;
}

/** The pictures and the passage of a note, from the very bytes that would leave. */
export function NoteFiles({ packed: { token, files }, url }: { packed: Packed; url: string }) {
  return <div className="absolute inset-0 flex flex-col gap-3 overflow-y-auto bg-gc-bg-2 p-3">
    {files.map(([name], i) => {
      const address = `${url}/note/1/${i}/${i + 1}/${token}`;
      return i > 0 && <figure key={name} id={"paper-" + i} className="flex shrink-0 flex-col gap-1">
        <figcaption className="font-mono text-gc-ink-2">{name}</figcaption>
        {name.endsWith(".mp4") ? <video controls src={address} aria-label={name} className="w-full rounded-lg bg-black" />
          : <Poster url={address} label={name} className="max-w-full self-start rounded-lg" />}
      </figure>;
    })}
  </div>;
}
