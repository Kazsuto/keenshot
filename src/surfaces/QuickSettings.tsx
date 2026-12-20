import { useEffect, useRef, useState } from "react";
import { call, type Settings } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { t } from "../i18n";
import { appSettings } from "../settings";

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
const row = "flex min-h-8 items-center gap-2 rounded-lg px-2 py-1 has-enabled:hover:bg-gc-fill has-disabled:opacity-50";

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
      <p className="px-2 pt-1 text-xs text-gc-ink-2">{t("project.draftOnly")}</p>
    </>
  );
}

type Props = {
  video: boolean;
  project?: { cursor: boolean; setCursor: (enabled: boolean) => void };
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
  const seconds = video ? (settings.recCountdown ? settings.recCountdownSeconds : 0) : delay;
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
            <label className={row}>
              {t(video ? "prefs.recCountdown" : "bar.delay")}
              <select value={seconds} className="ml-auto rounded-md bg-gc-fill px-2 py-1" onChange={(event) => {
                const value = Number(event.target.value);
                if (!video) setDelay(value);
                else change({ recCountdown: !!value, recCountdownSeconds: value || settings.recCountdownSeconds });
              }}>
                {[...new Set([0, 3, 5, 10, seconds])].sort((a, b) => a - b).map((value) => (
                  <option value={value} key={value}>{value ? t("bar.seconds").replace("{n}", String(value)) : t("bar.delayNone")}</option>
                ))}
              </select>
            </label>
            {video && delay > 0 && <p className="px-2 text-xs text-gc-ink-2">{t("bar.delayFirst").replace("{n}", String(delay))}</p>}
            {check(t("prefs.hideIcons"), settings.hideIcons, (hideIcons) => change({ hideIcons }))}
            {check(t(video ? "prefs.recCursor" : "prefs.cursor"), project?.cursor ?? settings[cursor],
              (enabled) => project ? project.setCursor(enabled) : change({ [cursor]: enabled }))}
            {!video && <p className="px-2 text-xs text-gc-ink-2">{t("prefs.cursorHint")} {settings.freeze && t("bar.frozen")}</p>}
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
