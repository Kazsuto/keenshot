import { useEffect, useRef, useState } from "react";
import { call, type Mics, type ProjectInputs, type ProjectLevels } from "../commands";
import { t } from "../i18n";
import { appSettings } from "../settings";
import type { Area } from "./selection";

const button = "rounded-lg px-2.5 py-1.5 text-xs font-semibold hover:bg-gc-fill-h aria-pressed:bg-gc-fill-h disabled:opacity-50";
const silent: ProjectInputs = { mic: false, system: false, device: null };

export function InputLevel({ name, value, missing }: { name: string; value?: number | null; missing: boolean }) {
  return (
    <span className="inline-flex items-center gap-1">
      {name}
      {value == null ? (
        <span className={missing ? "text-gc-warn" : "text-gc-muted"}>{t(missing ? "project.missing" : "project.requested")}</span>
      ) : (
        <>
          <span className="text-gc-success">{t("project.open")}</span>
          <meter className="w-12" aria-label={name} min={0} max={1} value={value} />
        </>
      )}
    </span>
  );
}

// Source choices survive a mode switch. Permission to listen never does.
// Serialize calls so a late Test cannot leave a device open after Close.
let pending = Promise.resolve();
function probe(request: ProjectInputs | "inspect" | "levels" | "close") {
  const task = pending.then(() => call("project_probe", { probe: typeof request === "string" ? request : { test: request } }));
  pending = task.then(() => {}, () => {});
  return task;
}

export function useProject(video: boolean, selected: boolean, session: number, output?: Pick<Area, "width" | "height">) {
  const [folder, setFolder] = useState<string>();
  const [inputs, setInputs] = useState(silent);
  const [mics, setMics] = useState<Mics>();
  const [gestures, setGestures] = useState(true);
  const [cursor, setCursor] = useState(appSettings().recCursor);
  const [testing, setTesting] = useState(false);
  const [levels, setLevels] = useState<ProjectLevels>();
  const [failure, setFailure] = useState(false);
  const [unavailable, setUnavailable] = useState({ mic: false, system: false });
  const [starting, setStarting] = useState(false);
  const test = useRef<HTMLButtonElement>(null);
  const active = selected && video;
  const audio = inputs.mic || inputs.system;
  const missing = levels && ((inputs.mic && levels.mic == null) || (inputs.system && levels.system == null));
  const allowed = !!folder && !starting && (!audio || (testing && !!levels && !missing));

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
      setFailure(false);
      setUnavailable({ mic: false, system: false });
      setStarting(false);
    };
  }, [active, session]);

  useEffect(() => {
    if (!active || !testing) return;
    let current = true;
    let timer: number;
    const poll = async (initial: boolean) => {
      try {
        const value = await probe(initial ? inputs : "levels");
        if (!current) return;
        setLevels(value);
        if ((inputs.mic && value.mic == null) || (inputs.system && value.system == null)) {
          setTesting(false);
          setUnavailable({ mic: inputs.mic && value.mic == null, system: inputs.system && value.system == null });
          setLevels(undefined);
          setFailure(true);
        } else timer = window.setTimeout(() => poll(false), 150);
      } catch {
        if (current) { setTesting(false); setFailure(true); setLevels(undefined); }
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
    setFailure(false);
    setUnavailable({ mic: false, system: false });
    setLevels(undefined);
    setInputs({ ...inputs, ...change });
  }
  async function start(area: Area, delay: number) {
    if (!allowed) { test.current?.focus(); return; }
    setStarting(true);
    try {
      await pending;
      await call("project_start", { plan: { ...area, delay, gestures, cursor, inputs } });
    } catch {
      setTesting(false);
      setFailure(true);
      setLevels(undefined);
      setStarting(false);
      test.current?.focus();
    }
  }

  const { videoFps, audioMono } = appSettings();
  const streams = Number(inputs.mic) + Number(inputs.system);
  const bytes = output ? Math.max(2e6, output.width * output.height * videoFps * 0.12) / 8 + streams * (audioMono ? 16000 : 24000) : 0;
  const panel = (
    <div data-studio className="border-t border-gc-line px-3 py-2 text-xs">
      <div className="flex flex-wrap items-center justify-center gap-2">
        <button className={button} aria-pressed={inputs.mic} onClick={() => choose({ mic: !inputs.mic })}>{t("record.mic")}</button>
        <select className="max-w-48 rounded-md bg-gc-fill px-1 py-1.5" aria-label={t("project.device")}
          value={inputs.device ?? ""} onChange={(event) => choose({ device: event.target.value || null })}>
          <option value="">{t("record.micDefault")}</option>
          {mics?.list.map((mic) => <option key={mic.id} value={mic.id}>{mic.name}</option>)}
        </select>
        <button className={button} aria-pressed={inputs.system} onClick={() => choose({ system: !inputs.system })}>{t("record.system")}</button>
        <button ref={test} className={button} disabled={!audio} aria-pressed={testing} onClick={() => {
          setFailure(false); setUnavailable({ mic: false, system: false }); setLevels(undefined); setTesting(!testing);
        }}>{t(testing ? "project.close" : "project.test")}</button>
        <button className={button} aria-pressed={gestures} onClick={() => setGestures(!gestures)}>{t("project.gestures")}</button>
        <button className={button} aria-pressed={cursor} onClick={() => setCursor(!cursor)}>{t(cursor ? "project.cursor" : "project.hidden")}</button>
      </div>
      <div className="mt-1 flex flex-wrap items-center justify-center gap-3 font-medium" role="status">
        <span>{t("project.rate").replace("{n}", String(videoFps))}</span>
        {!audio && <span>{t("project.silent")}</span>}
        {inputs.mic && <InputLevel name={t("record.mic")} value={levels?.mic} missing={unavailable.mic} />}
        {inputs.system && <InputLevel name={t("record.system")} value={levels?.system} missing={unavailable.system} />}
        {streams === 2 && <span>{t("project.separate")}</span>}
        <span>{t(gestures ? "project.on" : "project.off")}</span>
        {output && <span>{t("project.space").replace("{n}", (bytes * 3600 / 1e9).toFixed(1))}</span>}
      </div>
      <p className="mt-1 text-center break-all text-gc-ink-2">{t("project.folder")} {folder}</p>
      <p className="mt-1 text-center text-gc-ink-2">{t("project.privacy")}</p>
      {failure && <div role="alert" className="mt-1 text-center text-gc-warn">
        {t(audio ? "project.refused" : "project.failed")}
        {audio && <button className={button} onClick={() => choose({ mic: false, system: false })}>{t("project.without")}</button>}
      </div>}
    </div>
  );
  return { allowed, available: selected || !!folder, panel, start, cursor, setCursor };
}
