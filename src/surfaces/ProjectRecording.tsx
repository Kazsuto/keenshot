import { createContext, useContext, useEffect, useRef, useState } from "react";
import { call, type Mics, type ProjectCursor, type ProjectFraming, type ProjectInputs, type ProjectLevels } from "../commands";
import { t } from "../i18n";
import { appSettings } from "../settings";
import type { Area } from "./selection";

const button = "rounded-lg px-2.5 py-1.5 text-xs font-semibold hover:bg-gc-fill-h aria-pressed:bg-gc-fill-h disabled:opacity-50";
const silent: ProjectInputs = { mic: false, system: false, device: null, apps: null };
/** As many as the core takes. */
const MAX_APPS = 3;
type Choice = NonNullable<ProjectLevels["choices"]>[number];

/** The sources asked for that gave nothing. */
const lost = (inputs: ProjectInputs, levels: ProjectLevels) => ({
  mic: inputs.mic && levels.mic == null,
  system: inputs.system && !inputs.apps && levels.system == null,
  apps: levels.apps.filter((app) => app.level == null),
});
/** What went wrong, for a message that says so. */
type Failure = "sound" | "closed" | "mute" | "start";
const CAUSES = { sound: "project.refused", closed: "project.appGone", mute: "project.appMute", start: "project.failed" } as const;
/** The core's word for a window it cannot film. */
const NO_WINDOW = "window unavailable";
const none: ReturnType<typeof lost> = { mic: false, system: false, apps: [] };

type Containing = { name: string; contains: string[]; stale: boolean };
const brings = (app: Containing) => app.contains.length > 0 || app.stale;
/** One line for each application that brings other programs with it, or may. */
const contained = (apps: Containing[]) => apps.filter(brings).map((app) => t("project.appContains").replace("{name}", app.name)
  .replace("{list}", [...app.contains, ...(app.stale ? [t("project.appMore")] : [])].join(", ")));

/** On the bar and the prompter of a take. The tip of a `title` is a window of its own, which the take would film: there,
 *  the page itself shows `data-hint`. */
export const Filmed = createContext(false);
const useTip = () => {
  const filmed = useContext(Filmed);
  return (text: string) => (filmed ? { "data-hint": text } : { title: text });
};

/** The same, on one line of the control bar: the last program opened is always in sight, and the rest is counted. */
export function Contained({ app, wrap }: { app: Containing; wrap?: boolean }) {
  const tip = useTip();
  const [, link] = t("project.appContains").split(/\{name\}|\{list\}/);
  const shown = app.contains.slice(0, 3);
  const more = [app.contains.length > shown.length && `+${app.contains.length - shown.length}`, app.stale && t("project.appMore")].filter(Boolean);
  if (!brings(app)) return null;
  if (wrap) return <span className="line-clamp-2 text-gc-warn" {...tip(contained([app])[0])}>{contained([app])[0]}</span>;
  return (
    <span className="flex max-w-full px-3 whitespace-pre text-gc-warn" {...tip(contained([app])[0])}>
      <Name name={app.name} compact />
      <span className="shrink-0">{link}</span>
      {shown.map((name, index) => (
        <span key={name} className={`inline-flex ${index ? "min-w-0" : "shrink-0"}`}>
          <span className="max-w-32 truncate">{name}</span>
          {(index < shown.length - 1 || more.length > 0) && ", "}
        </span>
      ))}
      {more.length > 0 && <span className="shrink-0">{more.join(", ")}</span>}
    </span>
  );
}

/** The number that tells two applications of the same name apart is never cut off. */
function Name({ name, compact }: { name: string; compact?: boolean }) {
  const tip = useTip();
  const [, label, number] = /^(.*?)( \(\d+\))?$/.exec(name) ?? ["", name];
  return (
    <span className="inline-flex min-w-0 whitespace-pre" {...tip(name)}>
      <span className={`${number && compact ? "max-w-12" : "max-w-24"} truncate`}>{label}</span>
      {number && <span className="shrink-0">{number}</span>}
    </span>
  );
}

export function InputLevel({ name, value, missing, compact }: { name: string; value?: number | null; missing: boolean; compact?: boolean }) {
  return (
    <span className="inline-flex min-w-0 items-center gap-1">
      <Name name={name} compact={compact} />
      {value == null ? (
        <span className={`shrink-0 ${missing ? "text-gc-warn" : "text-gc-muted"}`}>{t(missing ? "project.missing" : "project.requested")}</span>
      ) : (
        <>
          {!compact && <span className="text-gc-success">{t("project.open")}</span>}
          <meter className={`shrink-0 ${compact ? "w-8" : "w-12"}`} aria-label={name} min={0} max={1} value={value} />
        </>
      )}
    </span>
  );
}

const CURSORS = [["filmed", "project.cursor"], ["rebuilt", "project.rebuilt"], ["hidden", "project.hidden"]] as const;

/** The pointer of the film. Drawn again, it needs the gestures, which this never turns on. */
export function CursorChoice({ value, gestures, className, onChange }: { value: ProjectCursor; gestures: boolean; className: string; onChange: (value: ProjectCursor) => void }) {
  return (
    <select className={className} aria-label={t("project.pointer")} value={value} onChange={(event) => onChange(event.target.value as ProjectCursor)}>
      {CURSORS.map(([option, name]) => <option key={option} value={option} disabled={option === "rebuilt" && !gestures}>{t(name)}</option>)}
    </select>
  );
}

/** What the choice of the pointer costs, or why one is out of reach. */
export const cursorHint = (cursor: ProjectCursor, gestures: boolean) =>
  !gestures ? t("project.rebuiltNeeds") : cursor === "rebuilt" ? t("project.rebuiltHint") : undefined;

// Source choices survive a mode switch. Permission to listen never does.
// Serialize calls so a late Test cannot leave a device open after Close.
let pending = Promise.resolve();
function probe(request: ProjectInputs | { window: number } | { apps: string[] } | "inspect" | "levels" | "close") {
  const task = pending.then(() => call("project_probe", { probe: typeof request === "string" || !("mic" in request) ? request : { test: request } }));
  pending = task.then(() => {}, () => {});
  return task;
}

export function useProject(video: boolean, selected: boolean, session: number,
  output: Pick<Area, "width" | "height"> | undefined, target: number | null, another: () => void) {
  const [folder, setFolder] = useState<string>();
  const [inputs, setInputs] = useState(silent);
  const [mics, setMics] = useState<Mics>();
  const [gestures, setGestures] = useState(true);
  const [pointer, setCursor] = useState<ProjectCursor>(appSettings().recCursor ? "filmed" : "hidden");
  const cursor = pointer === "rebuilt" && !gestures ? "filmed" : pointer;
  const [testing, setTesting] = useState(false);
  const [levels, setLevels] = useState<ProjectLevels>();
  const [failure, setFailure] = useState<Failure>();
  // The window filmed alone, as the core sees it now: `null` when it cannot be filmed.
  const [framing, setFraming] = useState<ProjectFraming | null>();
  const [unavailable, setUnavailable] = useState(none);
  const [choices, setChoices] = useState<Choice[]>();
  const [ended, setEnded] = useState<string[]>([]);
  // The name of an application chosen, then closed.
  const names = useRef(new Map<string, string>());
  const [starting, setStarting] = useState(false);
  const [unsaved, setUnsaved] = useState(false);
  const test = useRef<HTMLButtonElement>(null);
  const active = selected && video;
  const audio = inputs.mic || inputs.system;
  const picked = inputs.system ? inputs.apps : null;
  const gaps = levels && lost(inputs, levels);
  const missing = !!gaps && (gaps.mic || gaps.system || gaps.apps.length > 0);
  const allowed = !!folder && !starting && (target === null || !!framing) && (!audio || (testing && !!levels && !missing));

  useEffect(() => {
    if (!video) return;
    let current = true;
    probe("inspect").then((value) => current && setFolder(value.folder)).catch(() => setFolder(undefined));
    return () => { current = false; setFolder(undefined); };
  }, [video, session]);

  useEffect(() => {
    if (!active) return;
    call("record_microphones").then(setMics).catch(() => setMics(undefined));
    return () => {
      setTesting(false);
      setLevels(undefined);
      setFailure(undefined);
      setUnavailable(none);
      setStarting(false);
      setUnsaved(false);
    };
  }, [active, session]);

  useEffect(() => {
    if (!active || target === null) return;
    let current = true;
    let timer: number;
    const poll = async () => {
      const seen = await probe({ window: target }).then((value) => value.window, (error) => (error === NO_WINDOW ? null : undefined));
      if (!current) return;
      setFraming(seen);
      timer = window.setTimeout(poll, 1000);
    };
    void poll();
    return () => { current = false; clearTimeout(timer); setFraming(undefined); };
  }, [active, target, session]);

  // The applications that have a sound open, and how loud they are, until a test listens to those chosen.
  const listing = active && !!picked && !testing;
  useEffect(() => {
    if (!listing || !picked) return;
    let current = true;
    let timer: number;
    const poll = async () => {
      const value = await probe({ apps: picked }).catch(() => undefined);
      const found = value?.choices;
      if (!current) return;
      found?.forEach((app) => names.current.set(app.id, app.name));
      setChoices(found);
      setEnded(value?.closed ?? []);
      timer = window.setTimeout(poll, 1000);
    };
    void poll();
    return () => { current = false; clearTimeout(timer); };
  }, [listing, picked, session]);

  useEffect(() => {
    if (!active || !testing) return;
    let current = true;
    let timer: number;
    const poll = async (initial: boolean) => {
      try {
        const value = await probe(initial ? inputs : "levels");
        if (!current) return;
        setLevels(value);
        const gone = lost(inputs, value);
        if (gone.mic || gone.system || gone.apps.length) {
          setTesting(false);
          setUnavailable(gone);
          setLevels(undefined);
          setFailure(gone.mic || gone.system ? "sound" : gone.apps.some((app) => app.closed) ? "closed" : "mute");
        } else timer = window.setTimeout(() => poll(false), 150);
      } catch (error) {
        if (current) { setTesting(false); setFailure(error === "application gone" ? "closed" : error === "application silent" ? "mute" : "sound"); setLevels(undefined); }
      }
    };
    void poll(true);
    return () => {
      current = false;
      clearTimeout(timer);
      void probe("close").catch(console.error);
    };
  }, [active, testing, inputs, session]);

  function choose(change: Partial<ProjectInputs>) {
    setTesting(false);
    setFailure(undefined);
    setUnavailable(none);
    setLevels(undefined);
    setInputs({ ...inputs, ...change });
  }
  async function start(area: Area, delay: number, window: number | null) {
    if (!allowed) { test.current?.focus(); return; }
    setStarting(true);
    try {
      await pending;
      await call("project_start", { plan: { ...area, delay, gestures, cursor, inputs, window } });
    } catch (error) {
      setStarting(false);
      // The sound is not to blame: its test goes on.
      if (error === NO_WINDOW) return setFraming(null);
      setTesting(false);
      setFailure(error === "test required" || error === "source unavailable" ? "sound" : "start");
      setLevels(undefined);
      test.current?.focus();
    }
  }

  const { videoFps, audioMono, demo } = appSettings();
  const streams = Number(inputs.mic) + Number(inputs.system);
  const film = target === null ? output : framing ? { width: framing.encoded[0], height: framing.encoded[1] } : undefined;
  const bytes = film ? Math.max(2e6, film.width * film.height * videoFps * 0.12) / 8 + streams * (audioMono ? 16000 : 24000) : 0;
  const sound = !inputs.system ? "none" : inputs.apps ? "apps" : "all";
  // One that left the list stays here. Closed, it is another application once opened again, and must be chosen again.
  const absent = picked?.filter((id) => choices && !choices.some((app) => app.id === id)) ?? [];
  const closed = absent.filter((id) => ended.includes(id));
  // Choosing one drops those that closed: they cannot be recorded, and would only take a place.
  const toggle = (id: string) => picked && choose({ apps: picked.includes(id) ? picked.filter((other) => other !== id) : [...picked.filter((other) => !closed.includes(other)), id] });
  const included = contained(levels?.apps ?? choices?.filter((app) => picked?.includes(app.id)) ?? []);
  const applications = picked && (
    <div role="group" aria-label={t("project.apps")} className="mt-1 flex max-h-24 flex-wrap items-center justify-center gap-1 overflow-y-auto">
      {choices?.map((app) => {
        const chosen = picked.includes(app.id);
        const within = !chosen && app.related.some((id) => picked.includes(id));
        return (
          <button key={app.id} className={`${button} inline-flex items-center gap-1.5`} aria-pressed={chosen}
            disabled={!chosen && (within || picked.length - closed.length >= MAX_APPS)}
            title={within ? t("project.appRelated") : contained([app])[0] ?? app.name} onClick={() => toggle(app.id)}>
            <span className="max-w-40 truncate">{app.name}</span>
            {!testing && <meter className="w-8" aria-hidden min={0} max={1} value={app.level} />}
          </button>
        );
      })}
      {absent.map((id) => (
        <button key={id} className={`${button} text-gc-warn`} aria-pressed onClick={() => toggle(id)}>
          {t(closed.includes(id) ? "project.appClosed" : "project.appSilent").replace("{name}", names.current.get(id) ?? "")}
        </button>
      ))}
      {choices?.length === 0 && !absent.length && <span className="text-gc-ink-2">{t("project.appNone")}</span>}
    </div>
  );
  const panel = (
    <div data-studio className="border-t border-gc-line px-3 py-2 text-xs">
      <div className="flex flex-wrap items-center justify-center gap-2">
        <button className={button} aria-pressed={inputs.mic} onClick={() => choose({ mic: !inputs.mic })}>{t("record.mic")}</button>
        <select className="max-w-48 rounded-md bg-gc-fill px-1 py-1.5" aria-label={t("project.device")}
          value={inputs.device ?? ""} onChange={(event) => choose({ device: event.target.value || null })}>
          <option value="">{t("record.micDefault")}</option>
          {mics?.list.map((mic) => <option key={mic.id} value={mic.id}>{mic.name}</option>)}
        </select>
        <select className="rounded-md bg-gc-fill px-1 py-1.5 font-semibold" aria-label={t("record.system")} value={sound}
          onChange={({ target: { value } }) => choose({ system: value !== "none", apps: value === "apps" ? [] : null })}>
          <option value="none">{t("project.soundNone")}</option>
          <option value="all">{t("project.soundAll")}</option>
          <option value="apps">{t("project.soundApp")}</option>
        </select>
        <button ref={test} className={button} disabled={!audio || picked?.length === 0} aria-pressed={testing} onClick={() => {
          setFailure(undefined); setUnavailable(none); setLevels(undefined); setTesting(!testing);
        }}>{t(testing ? "project.close" : "project.test")}</button>
        <button className={button} aria-pressed={gestures} onClick={() => setGestures(!gestures)}>{t("project.gestures")}</button>
        <CursorChoice className="rounded-md bg-gc-fill px-1 py-1.5 font-semibold" value={cursor} gestures={gestures} onChange={setCursor} />
        <button className={button} aria-pressed={demo.on} title={`${t("project.demoHint")} ${t("bar.quick")}.`} onClick={() => {
          setUnsaved(false);
          call("settings_set", { settings: { ...appSettings(), demo: { ...demo, on: !demo.on } } }).catch(() => setUnsaved(true));
        }}>{t("project.demo")}</button>
      </div>
      {applications}
      {picked && <p className="mt-1 text-center text-gc-ink-2">{t("project.appHint")}</p>}
      {picked && included.map((line) => <p key={line} role="status" className="mt-1 text-center font-medium text-gc-warn">{line}</p>)}
      <div className="mt-1 flex flex-wrap items-center justify-center gap-3 font-medium" role="status">
        <span>{t("project.rate").replace("{n}", String(videoFps))}</span>
        {!audio && <span>{t("project.silent")}</span>}
        {inputs.mic && <InputLevel name={t("record.mic")} value={levels?.mic} missing={unavailable.mic} />}
        {picked && (levels?.apps ?? unavailable.apps).map((app, index) => (
          <InputLevel key={index} name={app.name} value={app.level} missing={unavailable.apps.length > 0} />
        ))}
        {picked?.length === 0 && <span>{t("project.appPick")}</span>}
        {inputs.system && !picked && <InputLevel name={t("record.system")} value={levels?.system} missing={unavailable.system} />}
        {streams === 2 && <span>{t("project.separate")}</span>}
        <span>{t(gestures ? "project.on" : "project.off")}</span>
        {film && <span>{t("project.space").replace("{n}", (bytes * 3600 / 1e9).toFixed(1))}</span>}
      </div>
      {inputs.mic && inputs.system && <p className="mt-1 text-center text-gc-ink-2">{t("project.headphones")}</p>}
      <p className="mt-1 text-center break-all text-gc-ink-2">{t("project.folder")} {folder}</p>
      <p className="mt-1 text-center text-gc-ink-2">{t("project.privacy")}</p>
      {cursorHint(cursor, gestures) && <p role="status" className="mt-1 text-center text-gc-ink-2">{cursorHint(cursor, gestures)}</p>}
      {unsaved && <p role="alert" className="mt-1 text-center text-gc-warn">{t("toast.settingsFailed")}</p>}
      {failure && <div role="alert" className="mt-1 text-center text-gc-warn">
        {t(CAUSES[failure])}
        {failure !== "start" && <button className={button} onClick={() => choose({ mic: false, system: false, apps: null })}>{t("project.without")}</button>}
      </div>}
      {target !== null && framing === null && <div role="alert" className="mt-1 text-center text-gc-warn">
        {t("project.windowGone")}
        <button className={button} onClick={another}>{t("project.windowOther")}</button>
      </div>}
    </div>
  );
  return { framing, allowed, available: selected || !!folder, panel, start, cursor, setCursor, gestures };
}
