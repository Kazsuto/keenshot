import { getCurrentWindow } from "@tauri-apps/api/window";
import { type ReactNode, useEffect, useRef, useState } from "react";
import {
  type Action,
  type AppInfo,
  type Corner,
  type Crosshair,
  type Folder,
  type Format,
  type Method,
  type Microphone,
  type Settings,
  type ShortcutsView,
  type TrayClick,
  call,
  on,
} from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { FIXED } from "../editor/ColorPicker";
import { DEFAULT_ID, loadSaved } from "../editor/style";
import { type Key, type Language, t } from "../i18n";
import { appSettings } from "../settings";
import { SHORTCUT_GROUPS, actionLabel, heldOf, keyNames, keysOf } from "../shortcuts";
import { FAMILIES, type Family, PINS, PREFS, type Prefs, TOOLS, type Tool, loadPrefs } from "./Editor";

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
  ["editor", "prefs.afterEditor"],
  ["pin", "prefs.afterPin"],
  ["retouch", "prefs.afterRetouch"],
] as const;
/** Rows of one column only: the retouch is for videos, the editor and the pin for images. */
const VIDEO_ONLY: string[] = ["retouch"];
const IMAGE_ONLY: string[] = ["editor", "pin"];
const CLICKS = [
  ["editor", "prefs.clickEditor"],
  ["area", "prefs.clickArea"],
  ["menu", "prefs.clickMenu"],
  ["nothing", "prefs.clickNothing"],
] as const satisfies [TrayClick, Key][];
/** The languages, each named in itself; the system one follows Windows. */
const LANGUAGES: [Language, string][] = [
  ["system", ""],
  ["fr", "Français"],
  ["en", "English"],
];
/** The corners in the order of the 2 × 2 picker: top left, top right, bottom left, bottom right. */
const CORNERS = [
  ["top_left", "prefs.cornerTopLeft"],
  ["top_right", "prefs.cornerTopRight"],
  ["bottom_left", "prefs.cornerBottomLeft"],
  ["bottom_right", "prefs.cornerBottomRight"],
] as const satisfies [Corner, Key][];
const SIZE_NAMES: Key[] = ["prefs.sizeXs", "prefs.sizeS", "prefs.sizeM", "prefs.sizeL", "prefs.sizeXl"];
const DELAYS = [3, 5, 10, 30];
const COUNTDOWNS = [3, 5, 10];
/** A 0 to 100 size, by name. */
const sizeName = (size: number) => t(SIZE_NAMES[Math.min(4, Math.floor(size / 20))]);
const VIDEO_MAX = [
  ["origin", "prefs.videoOrigin"],
  ["p1080", "prefs.video1080"],
  ["p720", "prefs.video720"],
] as const;
const GIF_FPS = [15, 12, 10];
const GIF_WIDTHS = [800, 1200, 0];

/** The nine pages, in the order of the side list. */
const PAGES = [
  ["general", "prefs.pageGeneral", "prefs.pageGeneralLead", icons.gear],
  ["shortcuts", "prefs.pageShortcuts", "prefs.pageShortcutsLead", icons.keys],
  ["after", "prefs.pageAfter", "prefs.pageAfterLead", icons.check],
  ["thumb", "prefs.pageThumb", "prefs.pageThumbLead", icons.image],
  ["captures", "prefs.pageCaptures", "prefs.pageCapturesLead", icons.area],
  ["recording", "prefs.pageRecording", "prefs.pageRecordingLead", icons.record],
  ["editor", "prefs.pageEditor", "prefs.pageEditorLead", icons.pencil],
  ["files", "prefs.pageFiles", "prefs.pageFilesLead", icons.folder],
  ["about", "prefs.pageAbout", "prefs.pageAboutLead", icons.info],
] as const satisfies [string, Key, Key, ReactNode][];
type Page = (typeof PAGES)[number][0];
const pageOf = (name: string | null) => PAGES.find(([page]) => page === name)?.[0] ?? "general";

/** Preferences window: nine pages in a side list. Every change applies at once and is kept; nothing waits for a button. */
export function Preferences() {
  // A link may open the preferences on a page, or turn the open ones to it.
  const [page, setPage] = useState<Page>(() => pageOf(new URLSearchParams(location.search).get("page")));
  useEffect(() => void on("preferences:page", (name) => setPage(pageOf(name))), []);
  const [settings, setSettings] = useState<Settings>(appSettings);
  useEffect(() => void on("settings:changed", setSettings), []);

  // Applied at once, without a button: the core writes the settings at each change and every surface follows.
  const change = (patch: Partial<Settings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    return call("settings_set", { settings: next }).catch(console.error);
  };
  const lead = PAGES.find(([name]) => name === page)!;

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="thick" className="h-full rounded-2xl">
        <div className="flex h-full flex-col">
          <header data-tauri-drag-region className="flex items-center gap-2 border-b border-gc-line px-[11px] py-[9px]">
            <h1 data-tauri-drag-region className="flex-1 pl-2 text-[15px] leading-5 font-semibold">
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
          <div className="grid min-h-0 flex-1 grid-cols-[200px_minmax(0,1fr)]">
            <nav aria-label={t("preferences.title")} className="grid content-start gap-0.5 border-r border-gc-line px-2 py-3">
              {PAGES.map(([name, label, , icon]) => (
                <button
                  key={name}
                  aria-current={page === name ? "page" : undefined}
                  onClick={() => setPage(name)}
                  className={`flex h-[30px] items-center gap-[9px] rounded-lg px-[9px] text-left text-[13.5px] whitespace-nowrap transition-colors ${page === name ? "bg-gc-fill-h font-[550] text-gc-ink" : "font-medium text-gc-ink-2 hover:bg-gc-fill"}`}
                >
                  {icon}
                  {t(label)}
                </button>
              ))}
            </nav>
            <main key={page} className="min-h-0 overflow-y-auto px-[26px] pt-[22px] pb-[30px]">
              <h2 className="text-[20px] leading-[26px] font-semibold tracking-[-0.01em]">{t(lead[1])}</h2>
              <p className="mt-0.5 text-[14px] text-gc-muted">{t(lead[2])}</p>
              {page === "general" && <General settings={settings} change={change} />}
              {page === "shortcuts" && <Shortcuts />}
              {page === "after" && <After settings={settings} change={change} />}
              {page === "thumb" && <Thumb settings={settings} change={change} />}
              {page === "captures" && <Captures settings={settings} change={change} />}
              {page === "recording" && <Recording settings={settings} change={change} />}
              {page === "editor" && <EditorPage settings={settings} change={change} />}
              {page === "files" && <Files settings={settings} change={change} />}
              {page === "about" && <About />}
            </main>
          </div>
        </div>
      </Glass>
    </div>
  );
}

type PageProps = { settings: Settings; change: (patch: Partial<Settings>) => unknown };

function General({ settings, change }: PageProps) {
  const [autostart, setAutostart] = useState<boolean>();
  useEffect(() => void call("autostart_get").then(setAutostart), []);
  return (
    <>
      <Group title={t("prefs.startup")}>
        <Row label={t("prefs.autostart")}>
          <Switch
            label={t("prefs.autostart")}
            checked={!!autostart}
            onChange={(on) => call("autostart_set", { on }).then(setAutostart).catch(console.error)}
          />
        </Row>
        <Row label={t("prefs.trayIcon")} hint={t("prefs.trayIconHint")}>
          <Switch label={t("prefs.trayIcon")} checked={settings.trayIcon} onChange={(trayIcon) => change({ trayIcon })} />
        </Row>
        <Row label={t("prefs.trayClick")}>
          <Choice label={t("prefs.trayClick")} options={CLICKS.map(([value, key]) => [value, t(key)])} value={settings.trayClick} onChange={(trayClick) => change({ trayClick })} />
        </Row>
      </Group>
      <Group title={t("prefs.appearance")}>
        <Row label={t("prefs.theme")}>
          <Seg
            label={t("prefs.theme")}
            options={[
              ["system", t("prefs.themeSystem")],
              ["light", t("prefs.themeLight")],
              ["dark", t("prefs.themeDark")],
            ]}
            value={settings.theme}
            onChange={(theme) => change({ theme })}
          />
        </Row>
        <Row label={t("prefs.language")}>
          <Choice
            label={t("prefs.language")}
            options={LANGUAGES.map(([value, name]) => [value, name || t("prefs.languageSystem")])}
            value={settings.language}
            onChange={(language) => change({ language })}
          />
        </Row>
        <Row label={t("prefs.solid")} hint={t("prefs.solidHint")}>
          <Switch label={t("prefs.solid")} checked={settings.solid} onChange={(solid) => change({ solid })} />
        </Row>
      </Group>
      <Group title={t("prefs.desktop")}>
        <Row label={t("prefs.hideIcons")}>
          <Switch label={t("prefs.hideIcons")} checked={settings.hideIcons} onChange={(hideIcons) => change({ hideIcons })} />
        </Row>
      </Group>
      <Group title={t("prefs.updates")}>
        <Row label={t("prefs.updatesAuto")} hint={t("prefs.updatesHint")}>
          <Switch label={t("prefs.updatesAuto")} checked={settings.updates} onChange={(updates) => change({ updates })} />
        </Row>
      </Group>
    </>
  );
}

/** Each action's shortcut: a field that listens for keys when clicked, and a switch that gives them back. */
function Shortcuts() {
  const [view, setView] = useState<ShortcutsView>();
  const [query, setQuery] = useState("");
  const [listening, setListening] = useState<Action>();
  const [held, setHeld] = useState("");
  /** The last refusal, under the row it concerns. */
  const [refusal, setRefusal] = useState<{ action: Action; text: string }>();

  useEffect(() => void call("shortcuts_get").then(setView), []);

  const save = async (action: Action, keys: string, on: boolean) => {
    try {
      setView(await call("shortcut_set", { action, keys, on }));
      setRefusal(undefined);
    } catch (error) {
      const other = String(error).match(/^conflict:(\w+)$/)?.[1] as Action | undefined;
      const text = other ? t("shortcuts.conflict").replace("{action}", actionLabel(other)) : t("shortcuts.invalid");
      setRefusal({ action, text });
    }
  };

  // While a field listens, KeenShot gives its shortcuts back, or the keys pressed would start them.
  useEffect(() => {
    if (!listening) return;
    call("shortcuts_suspend", { on: true });
    const plain = (event: KeyboardEvent) => !event.ctrlKey && !event.altKey && !event.shiftKey && !event.metaKey;
    const finish = (keys?: string) => {
      const row = view?.rows.find((one) => one.action === listening);
      setListening(undefined);
      if (keys !== undefined && row) save(listening, keys, keys ? true : row.on);
    };
    const down = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (plain(event) && event.key === "Escape") return finish();
      if (plain(event) && (event.key === "Backspace" || event.key === "Delete")) return finish("");
      const keys = keysOf(event);
      if (keys) finish(keys);
      else setHeld(heldOf(event));
    };
    // Windows sends Print Screen to a page as a key release only.
    const up = (event: KeyboardEvent) => (event.code === "PrintScreen" ? finish(keysOf(event)!) : setHeld(heldOf(event)));
    const leave = () => finish();
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    window.addEventListener("blur", leave);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
      window.removeEventListener("blur", leave);
      setHeld("");
      call("shortcuts_suspend", { on: false }).then(() => call("shortcuts_get")).then(setView);
    };
  }, [listening]);

  if (!view) return null;
  const fold = (text: string) => text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
  const needle = fold(query.trim());
  const groups = SHORTCUT_GROUPS.map(([title, rows]) => [title, rows.filter(([, label]) => fold(t(label)).includes(needle))] as const).filter(([, rows]) => rows.length);
  const printScreen = view.rows.find((row) => row.keys.split("+").includes("PrintScreen") && row.on);

  return (
    <>
      <input
        type="search"
        value={query}
        onChange={(event) => setQuery(event.target.value)}
        placeholder={t("shortcuts.search")}
        aria-label={t("shortcuts.search")}
        className="mt-5 h-8 w-full rounded-[9px] bg-transparent px-2.5 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line-2)] outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
      />
      {printScreen && (view.printScreenReserved || printScreen.refused) && <PrintScreenHelp windows={view.printScreenReserved} onRetry={() => call("shortcuts_suspend", { on: false }).then(() => call("shortcuts_get")).then(setView)} />}
      {groups.length === 0 && <p className="mt-5 text-[14px] text-gc-muted">{t("shortcuts.none")}</p>}
      {groups.map(([title, rows]) => (
        <Group key={title} title={t(title)}>
          {rows.map(([action, label]) => {
            const row = view.rows.find((one) => one.action === action)!;
            const problem = refusal?.action === action ? refusal.text : row.refused && row.on && row.keys ? t("shortcuts.taken") : undefined;
            return (
              <Row
                key={action}
                label={t(label)}
                hint={problem && <span role="alert" className="text-gc-record">{problem}</span>}
              >
                <div className="flex items-center gap-3">
                  <KeyField
                    label={t(label)}
                    keys={listening === action ? held : row.keys}
                    listening={listening === action}
                    off={!row.on}
                    clash={!!problem}
                    onClick={() => setListening(listening === action ? undefined : action)}
                  />
                  <Switch label={t(label)} checked={row.on && !!row.keys} disabled={!row.keys} onChange={(on) => save(action, row.keys, on)} />
                </div>
              </Row>
            );
          })}
        </Group>
      ))}
    </>
  );
}

/** Key caps of a shortcut; a click makes it listen for new keys. */
export function KeyField({ label, keys, listening, off, clash, onClick }: { label: string; keys: string; listening: boolean; off?: boolean; clash?: boolean; onClick: () => void }) {
  const names = keyNames(keys);
  const cap = `grid h-6 min-w-6 place-items-center rounded-md px-1.5 text-[12px] font-[550] ${listening ? "text-gc-primary-text shadow-[0_0_0_3px_var(--gc-glow),inset_0_0_0_1px_var(--gc-primary)]" : clash ? "shadow-[inset_0_0_0_1.5px_var(--gc-record)]" : "bg-gc-fill shadow-[inset_0_0_0_1px_var(--gc-line),0_1px_0_var(--gc-line)]"}`;
  return (
    <button
      aria-label={`${label} : ${listening ? t("shortcuts.listening") : names.join(" + ") || t("shortcuts.set")}`}
      onClick={onClick}
      className={`flex min-w-[150px] items-center justify-end gap-[3px] rounded-lg ${off ? "opacity-45" : ""}`}
    >
      {names.length ? names.map((name, index) => <b key={index} className={cap}>{name}</b>) : <b className={`${cap} bg-transparent! font-medium text-gc-muted`}>{t(listening ? "shortcuts.listening" : "shortcuts.set")}</b>}
      {off && !listening && <span className="ml-1 text-[12px] text-gc-muted">{t("shortcuts.off")}</span>}
    </button>
  );
}

/** Print Screen is kept by Windows for its own capture tool (`windows`), or by another application: how to free it. */
export function PrintScreenHelp({ windows, onRetry }: { windows: boolean; onRetry: () => void }) {
  return (
    <div role="note" className="mt-4 grid w-full gap-2 rounded-xl bg-[color-mix(in_srgb,var(--gc-warn)_14%,transparent)] px-3.5 py-3 text-left text-[13px] leading-[18px]">
      <b className="font-semibold">{t(windows ? "printScreen.title" : "printScreen.otherTitle")}</b>
      <span className="text-gc-ink-2">{t(windows ? "printScreen.how" : "printScreen.otherHow")}</span>
      <div className="flex gap-2">
        {windows && (
          <button onClick={() => call("keyboard_settings_open").catch(console.error)} className={SECONDARY}>
            {t("printScreen.open")}
          </button>
        )}
        <button onClick={onRetry} className={SECONDARY}>
          {t("printScreen.retry")}
        </button>
      </div>
    </div>
  );
}

function After({ settings, change }: PageProps) {
  return (
    <>
      <Group title={t("prefs.after")}>
        <table className="w-full text-[14px]">
          <thead>
            <tr>
              <th />
              <th className="w-[110px] pt-2.5 pb-1.5 text-[12.5px] font-semibold text-gc-muted">{t("prefs.image")}</th>
              <th className="w-[110px] pt-2.5 pb-1.5 text-[12.5px] font-semibold text-gc-muted">{t("prefs.recordingColumn")}</th>
            </tr>
          </thead>
          <tbody>
            {AFTER.map(([key, label]) => (
              <tr key={key} className="border-t border-gc-line">
                <td className="py-2.5 font-medium">{t(label)}</td>
                <td className="text-center">
                  {VIDEO_ONLY.includes(key) ? (
                    <span className="text-gc-muted">–</span>
                  ) : (
                    <input
                      type="checkbox"
                      aria-label={`${t(label)}, ${t("prefs.image")}`}
                      checked={settings.after[key]}
                      onChange={(event) => change({ after: { ...settings.after, [key]: event.target.checked } })}
                      className="size-[15px] accent-gc-primary"
                    />
                  )}
                </td>
                <td className="text-center">
                  {IMAGE_ONLY.includes(key) ? (
                    <span className="text-gc-muted">–</span>
                  ) : (
                    <input
                      type="checkbox"
                      aria-label={`${t(label)}, ${t("prefs.recordingColumn")}`}
                      checked={settings.afterRecording[key]}
                      onChange={(event) => change({ afterRecording: { ...settings.afterRecording, [key]: event.target.checked } })}
                      className="size-[15px] accent-gc-primary"
                    />
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </Group>
      <Group title={t("prefs.behaviour")}>
        <Row label={t("prefs.hideEditor")}>
          <Switch label={t("prefs.hideEditor")} checked={settings.editorHideAfterCopy} onChange={(editorHideAfterCopy) => change({ editorHideAfterCopy })} />
        </Row>
      </Group>
    </>
  );
}

function Recording({ settings, change }: PageProps) {
  const [mics, setMics] = useState<{ list: Microphone[]; default: string | null }>();
  useEffect(() => void call("record_microphones").then(setMics).catch(console.error), []);
  const quality = settings.gifQuality >= 80 ? "prefs.gifHigh" : settings.gifQuality >= 50 ? "prefs.gifMedium" : "prefs.gifLow";
  return (
    <>
      <Group title={t("prefs.during")}>
        <Row label={t("prefs.recBar")} hint={t("prefs.recBarHint")}>
          <Switch label={t("prefs.recBar")} checked={settings.recBar} onChange={(recBar) => change({ recBar })} />
        </Row>
        <Row label={t("prefs.recCountdown")}>
          <Switch label={t("prefs.recCountdown")} checked={settings.recCountdown} onChange={(recCountdown) => change({ recCountdown })} />
        </Row>
        <Row label={t("prefs.recCountdownSeconds")} sub dim={!settings.recCountdown}>
          <Choice label={t("prefs.recCountdownSeconds")} options={COUNTDOWNS.map((seconds) => [seconds, `${seconds} s`])} value={settings.recCountdownSeconds} onChange={(recCountdownSeconds) => change({ recCountdownSeconds })} />
        </Row>
        <Row label={t("prefs.recDim")} hint={t("prefs.recDimHint")}>
          <Switch label={t("prefs.recDim")} checked={settings.recDim} onChange={(recDim) => change({ recDim })} />
        </Row>
        <Row label={t("prefs.recDimOnly")} sub dim={!settings.recDim}>
          <Switch label={t("prefs.recDimOnly")} checked={settings.recDimOnly} disabled={!settings.recDim} onChange={(recDimOnly) => change({ recDimOnly })} />
        </Row>
        <Row label={t("prefs.recRemember")}>
          <Switch label={t("prefs.recRemember")} checked={settings.recRemember} onChange={(recRemember) => change({ recRemember })} />
        </Row>
        <Row label={t("prefs.recCursor")}>
          <Switch label={t("prefs.recCursor")} checked={settings.recCursor} onChange={(recCursor) => change({ recCursor })} />
        </Row>
      </Group>
      <Group title={t("prefs.clicks")}>
        <Row label={t("prefs.recClicks")}>
          <Switch label={t("prefs.recClicks")} checked={settings.recClicks} onChange={(recClicks) => change({ recClicks })} />
        </Row>
        <Row label={t("prefs.clickColor")} sub dim={!settings.recClicks}>
          <div role="radiogroup" aria-label={t("prefs.clickColor")} className="flex gap-1.5">
            {FIXED.map((color) => (
              <button
                key={color}
                role="radio"
                aria-checked={settings.clickColor === color}
                aria-label={color.slice(1).toUpperCase()}
                title={color.slice(1).toUpperCase()}
                onClick={() => change({ clickColor: color })}
                className={`size-[18px] rounded-full ${settings.clickColor === color ? "shadow-[0_0_0_2px_var(--gc-bg-2),0_0_0_4px_var(--gc-ink)]" : "shadow-[inset_0_0_0_1px_var(--gc-line-2)]"}`}
                style={{ background: color }}
              />
            ))}
          </div>
        </Row>
        <Row label={t("prefs.size")} sub dim={!settings.recClicks}>
          <Range label={t("prefs.size")} min={0} max={100} value={settings.clickSize} text={sizeName(settings.clickSize)} onChange={(clickSize) => change({ clickSize })} />
        </Row>
        <Row label={t("prefs.clickStyle")} sub dim={!settings.recClicks}>
          <Seg label={t("prefs.clickStyle")} options={[["outline", t("prefs.clickOutline")], ["fill", t("prefs.clickFill")]]} value={settings.clickFill ? "fill" : "outline"} onChange={(style) => change({ clickFill: style === "fill" })} />
        </Row>
        <Row label={t("prefs.clickAnimate")} hint={t("prefs.clickAnimateHint")} sub dim={!settings.recClicks}>
          <Switch label={t("prefs.clickAnimate")} checked={settings.clickAnimate} onChange={(clickAnimate) => change({ clickAnimate })} />
        </Row>
      </Group>
      <Group title={t("prefs.keys")}>
        <Row label={t("prefs.recKeys")} hint={t("prefs.recKeysHint")}>
          <Switch label={t("prefs.recKeys")} checked={settings.recKeys} onChange={(recKeys) => change({ recKeys })} />
        </Row>
        <Row label={t("prefs.keysContent")} sub dim={!settings.recKeys}>
          <Seg label={t("prefs.keysContent")} options={[["combos", t("prefs.keysCombos")], ["all", t("prefs.keysAll")]]} value={settings.keysAll ? "all" : "combos"} onChange={(content) => change({ keysAll: content === "all" })} />
        </Row>
        <Row label={t("prefs.keysPosition")} sub dim={!settings.recKeys}>
          <Choice label={t("prefs.keysPosition")} options={[["center", t("prefs.keysCenter")], ["left", t("prefs.keysLeft")], ["right", t("prefs.keysRight")]]} value={settings.keysPosition} onChange={(keysPosition) => change({ keysPosition })} />
        </Row>
        <Row label={t("prefs.size")} sub dim={!settings.recKeys}>
          <Range label={t("prefs.size")} min={0} max={100} value={settings.keysSize} text={sizeName(settings.keysSize)} onChange={(keysSize) => change({ keysSize })} />
        </Row>
        <Row label={t("prefs.keysStyle")} sub dim={!settings.recKeys}>
          <Seg label={t("prefs.keysStyle")} options={[["dark", t("prefs.keysDark")], ["light", t("prefs.keysLight")]]} value={settings.keysLight ? "light" : "dark"} onChange={(style) => change({ keysLight: style === "light" })} />
        </Row>
      </Group>
      <Group title={t("prefs.video")}>
        <Row label={t("prefs.videoFps")}>
          <Choice label={t("prefs.videoFps")} options={[[60, "60"], [30, "30"]]} value={settings.videoFps} onChange={(videoFps) => change({ videoFps })} />
        </Row>
        <Row label={t("prefs.videoMax")}>
          <Choice label={t("prefs.videoMax")} options={VIDEO_MAX.map(([value, key]) => [value, t(key)])} value={settings.videoMax} onChange={(videoMax) => change({ videoMax })} />
        </Row>
        <Row label={t("prefs.downscale")} hint={t("prefs.downscaleHint")}>
          <Switch label={t("prefs.downscale")} checked={settings.videoDownscale} onChange={(videoDownscale) => change({ videoDownscale })} />
        </Row>
      </Group>
      <Group title={t("prefs.sound")}>
        <Row label={t("prefs.mic")}>
          <Choice
            label={t("prefs.mic")}
            options={[["", t("record.micDefault")], ...(mics?.list ?? []).map((one): [string, string] => [one.id, one.name])]}
            value={settings.recMicDevice ?? ""}
            onChange={(id) => change({ recMicDevice: id || null })}
          />
        </Row>
        <Row label={t("prefs.audioMono")}>
          <Switch label={t("prefs.audioMono")} checked={settings.audioMono} onChange={(audioMono) => change({ audioMono })} />
        </Row>
        <Row label={t("prefs.audioTracks")} hint={t("prefs.audioTracksHint")}>
          <Seg label={t("prefs.audioTracks")} options={[["one", t("prefs.trackOne")], ["two", t("prefs.trackTwo")]]} value={settings.audioSeparate ? "two" : "one"} onChange={(tracks) => change({ audioSeparate: tracks === "two" })} />
        </Row>
      </Group>
      <Group title={t("prefs.gif")}>
        <Row label={t("prefs.gifFps")}>
          <Choice label={t("prefs.gifFps")} options={GIF_FPS.map((fps) => [fps, String(fps)])} value={settings.gifFps} onChange={(gifFps) => change({ gifFps })} />
        </Row>
        <Row label={t("prefs.gifWidth")} hint={t("prefs.gifWidthHint")}>
          <Choice label={t("prefs.gifWidth")} options={GIF_WIDTHS.map((width) => [width, width ? `${width} px` : t("prefs.videoOrigin")])} value={settings.gifWidth} onChange={(gifWidth) => change({ gifWidth })} />
        </Row>
        <Row label={t("prefs.gifOptimize")} hint={t("prefs.gifOptimizeHint")}>
          <Switch label={t("prefs.gifOptimize")} checked={settings.gifOptimize} onChange={(gifOptimize) => change({ gifOptimize })} />
        </Row>
        <Row label={t("prefs.gifQuality")}>
          <Range label={t("prefs.gifQuality")} min={1} max={100} value={settings.gifQuality} text={t(quality)} onChange={(gifQuality) => change({ gifQuality })} />
        </Row>
        <Row label={t("prefs.gifKeepMp4")} hint={t("prefs.gifKeepMp4Hint")}>
          <Switch label={t("prefs.gifKeepMp4")} checked={settings.gifKeepMp4} onChange={(gifKeepMp4) => change({ gifKeepMp4 })} />
        </Row>
      </Group>
    </>
  );
}

function Thumb({ settings, change }: PageProps) {
  return (
    <>
      <Group title={t("prefs.place")}>
        <Row label={t("prefs.corner")}>
          <div role="radiogroup" aria-label={t("prefs.corner")} className="grid grid-cols-[26px_26px] gap-[3px] rounded-lg bg-gc-fill p-[3px]">
            {CORNERS.map(([corner, label]) => (
              <button
                key={corner}
                role="radio"
                aria-checked={settings.thumbCorner === corner}
                aria-label={t(label)}
                title={t(label)}
                onClick={() => change({ thumbCorner: corner })}
                className={`h-[17px] rounded ${settings.thumbCorner === corner ? "bg-(--gc-primary-h)" : "bg-gc-fill-h hover:bg-gc-line"}`}
              />
            ))}
          </div>
        </Row>
        <Row label={t("prefs.size")}>
          <Range label={t("prefs.size")} min={1} max={5} value={settings.thumbSize} text={t(SIZE_NAMES[settings.thumbSize - 1])} onChange={(thumbSize) => change({ thumbSize })} />
        </Row>
      </Group>
      <Group title={t("prefs.closing")}>
        <Row label={t("prefs.autoClose")}>
          <Switch label={t("prefs.autoClose")} checked={settings.thumbAutoClose} onChange={(thumbAutoClose) => change({ thumbAutoClose })} />
        </Row>
        <Row label={t("prefs.delay")} sub dim={!settings.thumbAutoClose}>
          <Choice label={t("prefs.delay")} options={DELAYS.map((seconds) => [seconds, `${seconds} s`])} value={settings.thumbDelay} onChange={(thumbDelay) => change({ thumbDelay })} />
        </Row>
        <Row label={t("prefs.dropClose")} hint={t("prefs.dropCloseHint")}>
          <Switch label={t("prefs.dropClose")} checked={settings.thumbDropClose} onChange={(thumbDropClose) => change({ thumbDropClose })} />
        </Row>
      </Group>
    </>
  );
}

function Captures({ settings, change }: PageProps) {
  const lossless = settings.format === "png";
  return (
    <>
      <Group title={t("prefs.file")}>
        <Row label={t("prefs.format")}>
          <Seg label={t("prefs.format")} options={FORMATS} value={settings.format} onChange={(format) => change({ format })} />
        </Row>
        <Row label={t("prefs.quality")} hint={t("prefs.qualityHint")} sub dim={lossless}>
          <Range label={t("prefs.quality")} min={1} max={100} value={settings.quality} text={`${settings.quality} %`} disabled={lossless} onChange={(quality) => change({ quality })} />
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
          <Choice label={t("prefs.crosshair")} options={CROSSHAIRS.map(([value, key]) => [value, t(key)])} value={settings.crosshair} onChange={(crosshair) => change({ crosshair })} />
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
          <Choice label={t("prefs.timer")} options={TIMERS.map((seconds) => [seconds, `${seconds} s`])} value={settings.timer} onChange={(timer) => change({ timer })} />
        </Row>
        <Row label={t("prefs.barRemember")}>
          <Switch label={t("prefs.barRemember")} checked={settings.barRemember} onChange={(barRemember) => change({ barRemember })} />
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
          <Range
            label={t("prefs.windowMargin")}
            min={1}
            max={7}
            value={settings.windowMargin}
            text={t("prefs.windowMarginValue").replace("{n}", String(settings.windowMargin))}
            disabled={!settings.windowWallpaper}
            onChange={(windowMargin) => change({ windowMargin })}
          />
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
          <Choice label={t("prefs.method")} options={METHODS.map(([value, key]) => [value, t(key)])} value={settings.method} onChange={(method) => change({ method })} />
        </Row>
      </Group>
    </>
  );
}

/** The editor's own preferences live with its other choices in the web view's storage; an open editor follows them. */
function EditorPage({ settings, change }: PageProps) {
  const [prefs, setPrefs] = useState<Prefs>(loadPrefs);
  const update = (patch: Partial<Prefs>) => {
    const next = { ...loadPrefs(), ...patch };
    localStorage.setItem(PREFS, JSON.stringify(next));
    setPrefs(next);
  };
  const label = (tool: Tool) => t(TOOLS.find((entry) => entry.tool === tool)!.label);
  const family = (name: Family) => FAMILIES[name].map((tool): [Tool, string] => [tool, label(tool)]);
  const pinnable = [...FAMILIES.shapes, ...FAMILIES.lines] as Tool[];
  const pin = (tool: Tool) =>
    update({ pins: prefs.pins.includes(tool) ? prefs.pins.filter((other) => other !== tool) : prefs.pins.length < PINS ? [...prefs.pins, tool] : prefs.pins });

  return (
    <>
      <Group title={t("prefs.drawing")}>
        <Row label={t("prefs.smooth")}>
          <Switch label={t("prefs.smooth")} checked={prefs.smooth} onChange={(smooth) => update({ smooth })} />
        </Row>
      </Group>
      <Group title={t("prefs.editorWindow")}>
        <Row label={t("prefs.reopenPanel")} hint={t("prefs.reopenPanelHint")}>
          <Switch label={t("prefs.reopenPanel")} checked={prefs.reopenPanel} onChange={(reopenPanel) => update({ reopenPanel })} />
        </Row>
      </Group>
      <Group title={t("prefs.toolbar")}>
        <Row label={t("prefs.startShape")}>
          <Choice label={t("prefs.startShape")} options={family("shapes")} value={prefs.families.shapes} onChange={(shapes) => update({ families: { ...prefs.families, shapes } })} />
        </Row>
        <Row label={t("prefs.startLine")}>
          <Choice label={t("prefs.startLine")} options={family("lines")} value={prefs.families.lines} onChange={(lines) => update({ families: { ...prefs.families, lines } })} />
        </Row>
        <Row label={t("prefs.pinnedTools")} hint={t("prefs.pinnedToolsHint")}>
          <div className="flex gap-1">
            {pinnable.map((tool) => {
              const pinned = prefs.pins.includes(tool);
              return (
                <button
                  key={tool}
                  aria-pressed={pinned}
                  aria-label={label(tool)}
                  title={label(tool)}
                  disabled={!pinned && prefs.pins.length >= PINS}
                  onClick={() => pin(tool)}
                  className={`grid size-7 place-items-center rounded-full disabled:opacity-35 ${pinned ? "bg-gc-primary text-white" : "bg-gc-fill text-gc-ink-2 enabled:hover:bg-gc-fill-h"}`}
                >
                  {TOOLS.find((entry) => entry.tool === tool)!.icon}
                </button>
              );
            })}
          </div>
        </Row>
      </Group>
      <Group title={t("prefs.pins")}>
        <Row label={t("prefs.pinRound")}>
          <Switch label={t("prefs.pinRound")} checked={settings.pinRound} onChange={(pinRound) => change({ pinRound })} />
        </Row>
        <Row label={t("prefs.pinBorder")}>
          <Switch label={t("prefs.pinBorder")} checked={settings.pinBorder} onChange={(pinBorder) => change({ pinBorder })} />
        </Row>
      </Group>
    </>
  );
}

function Files({ settings, change }: PageProps) {
  const [folder, setFolder] = useState<Folder>();
  /** A folder just picked that KeenShot cannot write to. */
  const [refused, setRefused] = useState(false);
  const [template, setTemplate] = useState(settings.template);
  const [preview, setPreview] = useState("");
  const field = useRef<HTMLInputElement>(null);

  useEffect(() => void call("folder_info").then(setFolder).catch(console.error), []);
  useEffect(() => void call("name_preview", { template }).then(setPreview), [template, settings.format]);

  // An empty template comes back as the factory one.
  const commit = (value: string) => (change({ template: value }) as Promise<Settings | void>).then((saved) => saved && setTemplate(saved.template));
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

  return (
    <>
      <Group title={t("prefs.folder")}>
        <FolderRow folder={folder} refused={refused} onPick={pick} />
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
      <Group title={t("history.title")}>
        <Row label={t("prefs.keep")}>
          <Choice label={t("prefs.keep")} options={KEEP.map(([days, key]) => [days, t(key)])} value={settings.historyDays} onChange={(historyDays) => change({ historyDays })} />
        </Row>
        <Row label={t("prefs.clearHistory")} hint={t("prefs.clearHistoryHint")}>
          <button onClick={() => confirm(t("prefs.clearHistoryConfirm")) && call("history_clear").catch(console.error)} className={`${SECONDARY} text-gc-record`}>
            {t("prefs.clearHistoryButton")}
          </button>
        </Row>
      </Group>
      <Group title={t("prefs.automation")}>
        <Row label={t("prefs.links")} hint={t("prefs.linksHint")}>
          <Switch label={t("prefs.links")} checked={settings.links} onChange={(links) => change({ links })} />
        </Row>
      </Group>
    </>
  );
}

/** The captures folder, with a button to choose another; `refused` when the one just picked cannot be written to. */
export function FolderRow({ folder, refused, onPick }: { folder?: Folder; refused: boolean; onPick: () => void }) {
  return (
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
      <button onClick={onPick} className={SECONDARY}>
        {t("prefs.choose")}
      </button>
    </Row>
  );
}

function About() {
  const [info, setInfo] = useState<AppInfo>();
  useEffect(() => void call("app_info").then(setInfo), []);
  return (
    <>
      <Group title={t("prefs.application")}>
        <Row label={t("preferences.version")}>
          <span className="font-mono text-[12px] text-gc-muted tabular-nums">{info ? `${info.name} ${info.version}` : ""}</span>
        </Row>
        <Row label={t("prefs.updates")}>
          <button onClick={() => call("updates_check")} className={SECONDARY}>
            {t("prefs.checkNow")}
          </button>
        </Row>
      </Group>
      <button
        onClick={() => call("quit")}
        className="mt-4 h-9 rounded-xl bg-gc-fill px-3.5 text-[14px] shadow-[inset_0_0_0_1px_var(--gc-line)] transition-[background,scale] duration-150 ease-gc hover:bg-gc-fill-h active:scale-[.96]"
      >
        {t("preferences.quit")}
      </button>
    </>
  );
}

const SECONDARY = "h-7 shrink-0 rounded-lg bg-gc-fill px-3 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h";

function Group({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mt-5">
      <h3 className="mb-1.5 ml-0.5 font-semibold tracking-[0.01em] text-gc-muted">{title}</h3>
      <div className="rounded-xl bg-gc-fill px-3.5">{children}</div>
    </section>
  );
}

/** A setting: its label and hint on the left, its control on the right. `sub` hangs it under the one above. */
export function Row({ label, hint, sub, dim, children }: { label: string; hint?: ReactNode; sub?: boolean; dim?: boolean; children: ReactNode }) {
  return (
    <div className={`flex items-center gap-4 border-gc-line py-[9px] not-first:border-t ${sub ? "min-h-10 pl-5" : "min-h-[46px]"} ${dim ? "opacity-45" : ""}`}>
      <div className={`min-w-0 flex-1 text-left text-[14px] leading-5 ${sub ? "font-normal text-gc-ink-2" : "font-medium"}`}>
        {label}
        {hint && <small className="block text-[12.5px] leading-[17px] font-normal text-gc-muted">{hint}</small>}
      </div>
      {children}
    </div>
  );
}

/** A segmented control: one choice among a few, all in sight. */
export function Seg<T extends string>({ label, options, value, onChange }: { label: string; options: [T, string][]; value: T; onChange: (value: T) => void }) {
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
export function Choice<T extends string | number>({ label, options, value, onChange }: { label: string; options: [T, string][]; value: T; onChange: (value: T) => void }) {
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

export function Range({ label, min, max, value, text, disabled, onChange }: { label: string; min: number; max: number; value: number; text: string; disabled?: boolean; onChange: (value: number) => void }) {
  return (
    <div className="flex w-[220px] items-center gap-2.5">
      <input
        type="range"
        min={min}
        max={max}
        value={value}
        disabled={disabled}
        aria-label={label}
        aria-valuetext={text}
        onChange={(event) => onChange(Number(event.target.value))}
        className="min-w-0 flex-1 accent-gc-primary"
      />
      <output className="min-w-[78px] text-right text-[12px] text-gc-primary-text tabular-nums">{text}</output>
    </div>
  );
}

export function Switch({ label, checked, disabled, onChange }: { label: string; checked: boolean; disabled?: boolean; onChange: (checked: boolean) => void }) {
  return (
    <input
      type="checkbox"
      role="switch"
      aria-label={label}
      checked={checked}
      disabled={disabled}
      onChange={(event) => onChange(event.target.checked)}
      className="relative h-[21px] w-9 shrink-0 cursor-pointer appearance-none rounded-full bg-gc-fill-h transition-colors checked:bg-gc-primary disabled:cursor-default disabled:opacity-40 after:absolute after:top-0.5 after:left-0.5 after:size-[17px] after:rounded-full after:bg-white after:shadow-[0_1px_3px_rgba(0,0,0,.3)] after:transition-transform after:ease-gc checked:after:translate-x-[15px]"
    />
  );
}
