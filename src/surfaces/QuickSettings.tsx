import { useEffect, useRef, useState } from "react";
import { call, type Demo, type ProjectCursor, type Settings } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { CursorChoice, cursorHint } from "./ProjectRecording";
import { RATIOS } from "./selection";

export const AFTER = [
  ["thumbnail", "prefs.afterThumbnail"],
  ["copy", "prefs.afterCopy"],
  ["save", "prefs.afterSave"],
  ["reveal", "prefs.afterReveal"],
  ["editor", "prefs.afterEditor"],
  ["pin", "prefs.afterPin"],
  ["retouch", "prefs.afterRetouch"],
] as const;
/** Each medium has its own actions. The middle column lists the inapplicable ones. */
export const COLUMNS = [
  ["after", ["retouch"] as string[], "prefs.image"],
  ["afterRecording", ["editor", "pin"] as string[], "prefs.recordingColumn"],
] as const;

type Change = (patch: Partial<Settings>) => void;
const row = "flex min-h-8 items-center gap-2 rounded-lg px-2 py-1 has-enabled:hover:bg-gc-fill has-[input:disabled]:opacity-50";

export function ProjectAction({ edit, change }: { edit: boolean; change: Change }) {
  return (
    <>
      {[true, false].map((value) => (
        <label key={String(value)} className={row}>
          <input type="radio" name="project-action" className="accent-gc-primary" checked={edit === value}
            onChange={() => change({ editProject: value })} />
          {t(value ? "project.edit" : "project.keep")}
        </label>
      ))}
    </>
  );
}

// One sending at a time: a late one would bring an older text back.
let sending: Promise<unknown> = Promise.resolve();
const prompter = (text: string | null) => {
  const sent = sending.then(() => call("project_prompter", { text }));
  sending = sent.catch(() => {});
  return sent;
};

/** The private text of the prompter. */
function PrompterText() {
  const [text, setText] = useState("");
  const [lost, setLost] = useState(false);
  useEffect(() => {
    let current = true;
    prompter(null).then((kept) => current && setText(kept)).catch(() => setLost(true));
    return () => { current = false; };
  }, []);
  return (
    <div className="px-2 pb-1">
      <textarea aria-label={t("project.prompterText")} placeholder={t("project.prompterText")} aria-describedby="prompter-private" rows={4} spellCheck={false}
        // Under what the core takes, whatever the letters weigh.
        maxLength={30000} value={text} className="w-full resize-y rounded-lg bg-gc-fill p-2 font-normal outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
        onChange={({ target: { value } }) => {
          setText(value);
          prompter(value).then(() => setLost(false), () => setLost(true));
        }} />
      <p id="prompter-private" className="text-xs text-gc-ink-2">{t("project.prompterPrivate")}</p>
      {!text.trim() && <p role="status" className="text-xs text-gc-warn">{t("project.prompterEmpty")}</p>}
      {lost && <p role="alert" className="text-xs text-gc-warn">{t("project.prompterLost")}</p>}
    </div>
  );
}

type Props = {
  video: boolean;
  project?: { cursor: ProjectCursor; setCursor: (value: ProjectCursor) => void; gestures: boolean };
  delay: number;
  setDelay: (value: number) => void;
  close: () => void;
};

export function QuickSettings({ video, project, delay, setDelay, close }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [failed, setFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  const settings = appSettings();
  const [when, skip, medium] = COLUMNS[video ? 1 : 0];
  const after = settings[when];
  const own = settings.demo;
  // In a project, the profile has its own countdown and its own icons.
  const demo = project && own.on ? own : undefined;
  const seconds = demo ? demo.seconds : video ? (settings.recCountdown ? settings.recCountdownSeconds : 0) : delay;
  const cursor = video ? "recCursor" : "cursor";
  useEffect(() => {
    dialog.current?.showModal();
  }, []);

  const change: Change = (patch) => {
    setSaving(true);
    setFailed(false);
    call("settings_set", { settings: { ...settings, ...patch } })
      .catch(() => setFailed(true))
      .finally(() => setSaving(false));
  };
  const check = (label: string, value: boolean, update: (next: boolean) => void, disabled = false) => (
    <label key={label} className={row}>
      <input type="checkbox" className="size-4 accent-gc-primary" disabled={disabled}
        checked={value} onChange={(event) => update(event.target.checked)} />
      {label}
    </label>
  );
  const profile = (patch: Partial<Demo>) => change({ demo: { ...own, ...patch } });
  const pick = (label: string, value: string, options: [string, string][], update: (value: string) => void) => (
    <label className={row}>
      {label}
      <select value={value} className="ml-auto rounded-md bg-gc-fill px-2 py-1" onChange={(event) => update(event.target.value)}>
        {options.map(([option, name]) => <option key={option} value={option}>{name}</option>)}
      </select>
    </label>
  );
  const dismiss = () => {
    dialog.current?.close();
    close();
  };
  return (
    <dialog ref={dialog} aria-label={t("bar.quick")} className="m-auto w-96 max-w-[95vw] rounded-2xl bg-transparent text-gc-ink shadow-xl backdrop:bg-black/15"
      onCancel={(event) => { event.preventDefault(); dismiss(); }}
      onClick={(event) => { if (event.target === dialog.current) dismiss(); }}>
      <Glass thickness="standard" className="rounded-2xl">
        <div className="max-h-[90vh] overflow-y-auto p-3 text-[13px] font-medium">
          <header className="mb-1 flex items-center justify-between pl-2">
            <h2 className="text-sm font-semibold">{t("bar.quick")}</h2>
            <button className="rounded-lg px-2 py-1 text-gc-ink-2 hover:bg-gc-fill-h" onClick={dismiss}>{t("window.close")}</button>
          </header>
          <fieldset disabled={saving}>
            {project && <>
              {check(t("project.demo"), own.on, (on) => profile({ on }))}
              <p className="px-2 pb-1 text-xs text-gc-ink-2">{t("project.demoHint")}</p>
            </>}
            <label className={row}>
              {t(video ? "prefs.recCountdown" : "bar.delay")}
              <select value={seconds} className="ml-auto rounded-md bg-gc-fill px-2 py-1" onChange={(event) => {
                const value = Number(event.target.value);
                if (demo) profile({ seconds: value });
                else if (!video) setDelay(value);
                else change({ recCountdown: !!value, recCountdownSeconds: value || settings.recCountdownSeconds });
              }}>
                {[...new Set([0, 3, 5, 10, seconds])].sort((a, b) => a - b).map((value) => (
                  <option value={value} key={value}>{value ? t("bar.seconds").replace("{n}", String(value)) : t("bar.delayNone")}</option>
                ))}
              </select>
            </label>
            {video && delay > 0 && <p className="px-2 text-xs text-gc-ink-2">{t("bar.delayFirst").replace("{n}", String(delay))}</p>}
            {check(t("prefs.hideIcons"), (demo ?? settings).hideIcons, (hideIcons) => demo ? profile({ hideIcons }) : change({ hideIcons }))}
            {project ? <>
              <label className={row}>
                {t("project.pointer")}
                <CursorChoice className="ml-auto rounded-md bg-gc-fill px-2 py-1" value={project.cursor} gestures={project.gestures} onChange={project.setCursor} />
              </label>
              {cursorHint(project.cursor, project.gestures) && <p className="px-2 pb-1 text-xs text-gc-ink-2">{cursorHint(project.cursor, project.gestures)}</p>}
            </> : check(t(video ? "prefs.recCursor" : "prefs.cursor"), settings[cursor], (enabled) => change({ [cursor]: enabled }))}
            {demo && <>
              {pick(t("bar.ratio"), demo.ratio, [["", t("bar.free")], ...RATIOS.map(([name]): [string, string] => [name, name])], (ratio) => profile({ ratio }))}
              {pick(t("project.bar"), demo.bar, [["full", t("project.barFull")], ["compact", t("project.barCompact")], ["vertical", t("project.barVertical")]],
                (bar) => profile({ bar: bar as Demo["bar"] }))}
              {check(t("project.aids"), demo.aids, (aids) => profile({ aids }))}
              <p className="px-2 text-xs text-gc-ink-2">{t("project.aidsHint")}</p>
              {check(t("project.prompterUse"), demo.prompter, (prompter) => profile({ prompter }))}
              {demo.prompter && pick(t("project.prompterOpacity"), String(demo.prompterOpacity),
                [...new Set([60, 70, 80, 90, 100, demo.prompterOpacity])].sort((a, b) => a - b).map((n): [string, string] => [String(n), `${n} %`]),
                (value) => profile({ prompterOpacity: Number(value) }))}
            </>}
            {!video && <p className="px-2 text-xs text-gc-ink-2">{t("prefs.cursorHint")} {settings.freeze && t("bar.frozen")}</p>}
          </fieldset>
          {demo?.prompter && <PrompterText />}
          <fieldset disabled={saving}>
            <div className="my-2 border-t border-gc-line" />
            <fieldset>
              <legend className="px-2 pb-1 font-semibold">{t("prefs.after")} · {t(project ? "project.title" : medium)}</legend>
              {project ? <ProjectAction edit={settings.editProject} change={change} /> :
                AFTER.filter(([key]) => !skip.includes(key)).map(([key, label]) =>
                  check(t(label), after[key], (value) => change({ [when]: { ...after, [key]: value } }), key === "reveal" && !after.save))}
            </fieldset>
          </fieldset>
          {failed && <p role="alert" className="px-2 text-gc-warn">{t("toast.settingsFailed")}</p>}
          <button className="mt-2 flex w-full items-center justify-center gap-2 rounded-lg bg-gc-fill py-2 hover:bg-gc-fill-h"
            onClick={() => call("preferences_open").then(dismiss).catch(console.error)}>
            {icons.gear} {t("preferences.title")}
          </button>
        </div>
      </Glass>
    </dialog>
  );
}
