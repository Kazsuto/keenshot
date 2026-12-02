import { getCurrentWindow } from "@tauri-apps/api/window";
import { type ReactNode, useEffect, useRef, useState } from "react";
import { type AppInfo, type Crosshair, type Folder, type Format, type Method, type Settings, call } from "../commands";
import { Glass } from "../components/Glass";
import { DEFAULT_ID, loadSaved } from "../editor/style";
import { type Key, t } from "../i18n";

const FORMATS: [Format, string][] = [
  ["png", "PNG"],
  ["jpeg", "JPEG"],
  ["webp", "WebP"],
  ["avif", "AVIF"],
];
/** The `{token}`s of a file name template; `output::name` in the core replaces them. */
const TOKENS = ["year", "month", "monthName", "day", "weekday", "hour", "minute", "second", "app", "title", "counter", "random"] as const;
const CROSSHAIRS = [
  ["off", "prefs.crosshairOff"],
  ["always", "prefs.crosshairAlways"],
  ["alt", "prefs.crosshairAlt"],
] as const satisfies [Crosshair, Key][];
const TIMERS = [3, 5, 10];
const METHODS = [
  ["auto", "prefs.methodAuto"],
  ["fast", "prefs.methodFast"],
  ["compatible", "prefs.methodCompatible"],
] as const satisfies [Method, Key][];
/** How long the history keeps a capture, in days; 0 keeps none. */
const KEEP = [
  [7, "prefs.keepWeek"],
  [0, "prefs.keepOff"],
  [1, "prefs.keepDay"],
  [3, "prefs.keepDays"],
  [30, "prefs.keepMonth"],
] as const satisfies [number, Key][];
const AFTER = [
  ["thumbnail", "prefs.afterThumbnail"],
  ["copy", "prefs.afterCopy"],
  ["save", "prefs.afterSave"],
] as const;

/** Preferences window: what follows a capture, the file it gives, where it goes and its name. */
// ponytail: one page of groups; the nine pages come with the rest of the settings.
export function Preferences() {
  const [info, setInfo] = useState<AppInfo>();
  const [settings, setSettings] = useState<Settings>();
  const [folder, setFolder] = useState<Folder>();
  /** A folder just picked that KeenShot cannot write to. */
  const [refused, setRefused] = useState(false);
  const [template, setTemplate] = useState("");
  const [preview, setPreview] = useState("");
  const field = useRef<HTMLInputElement>(null);

  useEffect(() => {
    call("app_info").then(setInfo);
    call("settings_get").then((current) => {
      setSettings(current);
      setTemplate(current.template);
    });
    call("folder_info").then(setFolder).catch(console.error);
  }, []);

  const format = settings?.format;
  useEffect(() => void call("name_preview", { template }).then(setPreview), [template, format]);

  // Applied at once, without a button: the core writes the settings at each change.
  const change = (patch: Partial<Settings>) => {
    if (!settings) return;
    const next = { ...settings, ...patch };
    setSettings(next);
    return call("settings_set", { settings: next }).catch(console.error);
  };
  // An empty template comes back as the factory one.
  const commit = (value: string) =>
    change({ template: value })?.then((saved) => saved && setTemplate(saved.template));

  const insert = (token: string) => {
    const input = field.current!;
    const [start, end] = [input.selectionStart ?? template.length, input.selectionEnd ?? template.length];
    const next = `${template.slice(0, start)}{${token}}${template.slice(end)}`;
    setTemplate(next);
    commit(next);
    const caret = start + token.length + 2;
    requestAnimationFrame(() => {
      input.focus();
      input.setSelectionRange(caret, caret);
    });
  };

  const pick = async () => {
    const picked = await call("folder_pick").catch(console.error);
    if (!picked) return;
    setRefused(!picked.usable);
    if (picked.usable) setFolder(picked);
  };

  const lossless = settings?.format === "png";

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="thick" className="h-full rounded-2xl">
        <div className="flex h-full flex-col">
          <header
            data-tauri-drag-region
            className="flex items-center gap-2 border-b border-gc-line px-[11px] py-[9px]"
          >
            <h1 data-tauri-drag-region className="flex-1 pl-2 text-[20px] leading-[26px] font-semibold tracking-[-0.01em]">
              {t("preferences.title")}
            </h1>
            <button
              aria-label={t("window.close")}
              onClick={() => getCurrentWindow().close()}
              className="grid size-7 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"
            >
              <svg width="10" height="10" viewBox="0 0 10 10" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round">
                <path d="M1 1l8 8M9 1l-8 8" />
              </svg>
            </button>
          </header>
          <main className="min-h-0 flex-1 overflow-y-auto px-[26px] py-[22px]">
            {settings && (
              <>
                <Group title={t("prefs.after")}>
                  <table className="w-full text-[14px]">
                    <thead>
                      <tr>
                        <th />
                        <th className="w-[110px] pt-2.5 pb-1.5 text-[12.5px] font-semibold text-gc-muted">{t("prefs.image")}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {AFTER.map(([key, label]) => (
                        <tr key={key} className="border-t border-gc-line">
                          <td className="py-2.5 font-medium">{t(label)}</td>
                          <td className="text-center">
                            <input
                              type="checkbox"
                              aria-label={`${t(label)}, ${t("prefs.image")}`}
                              checked={settings.after[key]}
                              onChange={(event) => change({ after: { ...settings.after, [key]: event.target.checked } })}
                              className="size-[15px] accent-gc-primary"
                            />
                          </td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </Group>

                <Group title={t("prefs.file")}>
                  <Row label={t("prefs.format")}>
                    <Seg label={t("prefs.format")} options={FORMATS} value={settings.format} onChange={(format) => change({ format })} />
                  </Row>
                  <Row label={t("prefs.quality")} hint={t("prefs.qualityHint")} sub dim={lossless}>
                    <div className="flex w-[190px] items-center gap-2.5">
                      <input
                        type="range"
                        min={1}
                        max={100}
                        value={settings.quality}
                        disabled={lossless}
                        aria-label={t("prefs.quality")}
                        onChange={(event) => change({ quality: Number(event.target.value) })}
                        className="min-w-0 flex-1 accent-gc-primary"
                      />
                      <output className="min-w-[42px] text-right font-mono text-[12px] text-gc-primary-text tabular-nums">
                        {settings.quality} %
                      </output>
                    </div>
                  </Row>
                  <Row label={t("prefs.downscale")} hint={t("prefs.downscaleHint")}>
                    <Switch label={t("prefs.downscale")} checked={settings.downscale} onChange={(downscale) => change({ downscale })} />
                  </Row>
                  <Row label={t("prefs.border")}>
                    <Switch label={t("prefs.border")} checked={settings.border} onChange={(border) => change({ border })} />
                  </Row>
                </Group>

                <Group title={t("prefs.selection")}>
                  <Row label={t("prefs.crosshair")}>
                    <Choice
                      label={t("prefs.crosshair")}
                      options={CROSSHAIRS.map(([value, key]) => [value, t(key)])}
                      value={settings.crosshair}
                      onChange={(crosshair) => change({ crosshair })}
                    />
                  </Row>
                  <Row label={t("prefs.loupe")} hint={t("prefs.loupeHint")} sub dim={settings.crosshair === "off"}>
                    <Switch label={t("prefs.loupe")} checked={settings.loupe} onChange={(loupe) => change({ loupe })} />
                  </Row>
                  <Row label={t("prefs.freeze")} hint={t("prefs.freezeHint")}>
                    <Switch label={t("prefs.freeze")} checked={settings.freeze} onChange={(freeze) => change({ freeze })} />
                  </Row>
                  <Row label={t("prefs.cursor")} hint={t("prefs.cursorHint")}>
                    <Switch label={t("prefs.cursor")} checked={settings.cursor} onChange={(cursor) => change({ cursor })} />
                  </Row>
                  <Row label={t("prefs.timer")}>
                    <Choice
                      label={t("prefs.timer")}
                      options={TIMERS.map((seconds) => [seconds, `${seconds} s`])}
                      value={settings.timer}
                      onChange={(timer) => change({ timer })}
                    />
                  </Row>
                </Group>

                <Group title={t("prefs.windows")}>
                  <Row label={t("prefs.windowBackground")}>
                    <Seg
                      label={t("prefs.windowBackground")}
                      options={[
                        ["wallpaper", t("windows.wallpaper")],
                        ["transparent", t("windows.transparent")],
                      ]}
                      value={settings.windowWallpaper ? "wallpaper" : "transparent"}
                      onChange={(background) => change({ windowWallpaper: background === "wallpaper" })}
                    />
                  </Row>
                  <Row label={t("prefs.windowMargin")} sub dim={!settings.windowWallpaper}>
                    <div className="flex w-[190px] items-center gap-2.5">
                      <input
                        type="range"
                        min={1}
                        max={7}
                        value={settings.windowMargin}
                        disabled={!settings.windowWallpaper}
                        aria-label={t("prefs.windowMargin")}
                        onChange={(event) => change({ windowMargin: Number(event.target.value) })}
                        className="min-w-0 flex-1 accent-gc-primary"
                      />
                      <output className="min-w-[78px] text-right text-[12px] text-gc-primary-text tabular-nums">
                        {t("prefs.windowMarginValue").replace("{n}", String(settings.windowMargin))}
                      </output>
                    </div>
                  </Row>
                  <Row label={t("prefs.windowShadow")}>
                    <Switch label={t("prefs.windowShadow")} checked={settings.windowShadow} onChange={(windowShadow) => change({ windowShadow })} />
                  </Row>
                </Group>

                <Group title={t("prefs.styling")}>
                  <Row label={t("prefs.stylePreset")} hint={t("prefs.stylePresetHint")}>
                    <Choice
                      label={t("prefs.stylePreset")}
                      options={[
                        ["", t("prefs.styleNone")],
                        [DEFAULT_ID, t("style.default")],
                        ...loadSaved().presets.map((preset): [string, string] => [preset.id, preset.name]),
                      ]}
                      value={settings.stylePreset ?? ""}
                      onChange={(id) => change({ stylePreset: id || null })}
                    />
                  </Row>
                  <Row label={t("prefs.styleShuffle")} sub dim={!settings.stylePreset}>
                    <Switch label={t("prefs.styleShuffle")} checked={settings.styleShuffle} onChange={(styleShuffle) => change({ styleShuffle })} />
                  </Row>
                </Group>

                <Group title={t("prefs.compatibility")}>
                  <Row label={t("prefs.method")} hint={t("prefs.methodHint")}>
                    <Choice
                      label={t("prefs.method")}
                      options={METHODS.map(([value, key]) => [value, t(key)])}
                      value={settings.method}
                      onChange={(method) => change({ method })}
                    />
                  </Row>
                </Group>

                <Group title={t("prefs.desktop")}>
                  <Row label={t("prefs.hideIcons")}>
                    <Switch label={t("prefs.hideIcons")} checked={settings.hideIcons} onChange={(hideIcons) => change({ hideIcons })} />
                  </Row>
                </Group>

                <Group title={t("prefs.folder")}>
                  <Row
                    label={t("prefs.folderLabel")}
                    hint={
                      <>
                        <span className="block truncate font-mono text-gc-ink-2" title={folder?.path}>
                          {folder?.path}
                        </span>
                        {(refused || folder?.usable === false) && (
                          <span role="alert" className="block text-gc-record">
                            {t(refused ? "prefs.folderRefused" : "prefs.folderUnusable")}
                          </span>
                        )}
                      </>
                    }
                  >
                    <button
                      onClick={pick}
                      className="h-7 shrink-0 rounded-lg bg-gc-fill px-3 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"
                    >
                      {t("prefs.choose")}
                    </button>
                  </Row>
                </Group>

                <Group title={t("history.title")}>
                  <Row label={t("prefs.keep")}>
                    <Choice
                      label={t("prefs.keep")}
                      options={KEEP.map(([days, key]) => [days, t(key)])}
                      value={settings.historyDays}
                      onChange={(historyDays) => change({ historyDays })}
                    />
                  </Row>
                  <Row label={t("prefs.clearHistory")} hint={t("prefs.clearHistoryHint")}>
                    <button
                      onClick={() => confirm(t("prefs.clearHistoryConfirm")) && call("history_clear").catch(console.error)}
                      className="h-7 shrink-0 rounded-lg bg-gc-fill px-3 text-[13px] text-gc-record shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"
                    >
                      {t("prefs.clearHistoryButton")}
                    </button>
                  </Row>
                </Group>

                <Group title={t("prefs.names")}>
                  <div className="grid gap-2.5 py-3">
                    <input
                      ref={field}
                      value={template}
                      spellCheck={false}
                      aria-label={t("prefs.template")}
                      onChange={(event) => setTemplate(event.target.value)}
                      onBlur={() => template !== settings.template && commit(template)}
                      onKeyDown={(event) => event.key === "Enter" && commit(template)}
                      className="h-10 rounded-[9px] bg-transparent px-2.5 font-mono text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line-2)] outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
                    />
                    <div className="flex flex-wrap gap-1.5">
                      {TOKENS.map((token) => (
                        <button
                          key={token}
                          onMouseDown={(event) => event.preventDefault()}
                          onClick={() => insert(token)}
                          className="h-[26px] rounded-lg bg-gc-fill px-2.5 text-[12px] font-medium text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"
                        >
                          {t(`token.${token}`)}
                        </button>
                      ))}
                    </div>
                    <p className="text-[13px] text-gc-muted">
                      {t("prefs.preview")} <b className="font-semibold break-all text-gc-ink">{preview}</b>
                    </p>
                  </div>
                </Group>
              </>
            )}

            <Group title={t("preferences.about")}>
              <Row label={t("preferences.version")}>
                <span className="font-mono text-[12px] text-gc-muted tabular-nums">{info ? `${info.name} ${info.version}` : ""}</span>
              </Row>
            </Group>
            <button
              onClick={() => call("quit")}
              className="mt-4 h-9 rounded-xl bg-gc-fill px-3.5 text-[14px] shadow-[inset_0_0_0_1px_var(--gc-line)] transition-[background,scale] duration-150 ease-gc hover:bg-gc-fill-h active:scale-[.96]"
            >
              {t("preferences.quit")}
            </button>
          </main>
        </div>
      </Glass>
    </div>
  );
}

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mt-5 first:mt-0">
      <h2 className="mb-1.5 ml-0.5 font-semibold tracking-[0.01em] text-gc-muted">{title}</h2>
      <div className="rounded-xl bg-gc-fill px-3.5">{children}</div>
    </section>
  );
}

/** A setting: its label and hint on the left, its control on the right. `sub` hangs it under the one above. */
function Row({ label, hint, sub, dim, children }: { label: string; hint?: ReactNode; sub?: boolean; dim?: boolean; children: ReactNode }) {
  return (
    <div className={`flex items-center gap-4 border-gc-line py-[9px] not-first:border-t ${sub ? "min-h-10 pl-5" : "min-h-[46px]"} ${dim ? "opacity-45" : ""}`}>
      <div className={`min-w-0 flex-1 text-[14px] leading-5 ${sub ? "font-normal text-gc-ink-2" : "font-medium"}`}>
        {label}
        {hint && <small className="block text-[12.5px] leading-[17px] font-normal text-gc-muted">{hint}</small>}
      </div>
      {children}
    </div>
  );
}

/** A segmented control: one choice among a few, all in sight. */
function Seg<T extends string>({ label, options, value, onChange }: { label: string; options: [T, string][]; value: T; onChange: (value: T) => void }) {
  return (
    <div role="radiogroup" aria-label={label} className="inline-flex gap-0.5 rounded-[11px] bg-gc-fill p-[3px]">
      {options.map(([option, text]) => (
        <button
          key={option}
          role="radio"
          aria-checked={value === option}
          onClick={() => onChange(option)}
          className={`h-[26px] rounded-lg px-[11px] text-[12.5px] font-semibold ${value === option ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "text-gc-ink-2 hover:bg-gc-fill-h"}`}
        >
          {text}
        </button>
      ))}
    </div>
  );
}

/** A drop-down choice. */
function Choice<T extends string | number>({ label, options, value, onChange }: { label: string; options: [T, string][]; value: T; onChange: (value: T) => void }) {
  return (
    <select
      aria-label={label}
      value={value}
      onChange={(event) => onChange(options.find(([option]) => String(option) === event.target.value)![0])}
      className="h-7 rounded-lg bg-gc-fill px-2.5 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] outline-none hover:bg-gc-fill-h focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
    >
      {options.map(([option, text]) => (
        <option key={option} value={option} className="bg-gc-bg-2 text-gc-ink">
          {text}
        </option>
      ))}
    </select>
  );
}

function Switch({ label, checked, onChange }: { label: string; checked: boolean; onChange: (checked: boolean) => void }) {
  return (
    <input
      type="checkbox"
      role="switch"
      aria-label={label}
      checked={checked}
      onChange={(event) => onChange(event.target.checked)}
      className="relative h-[21px] w-9 shrink-0 cursor-pointer appearance-none rounded-full bg-gc-fill-h transition-colors checked:bg-gc-primary after:absolute after:top-0.5 after:left-0.5 after:size-[17px] after:rounded-full after:bg-white after:shadow-[0_1px_3px_rgba(0,0,0,.3)] after:transition-transform after:ease-gc checked:after:translate-x-[15px]"
    />
  );
}
