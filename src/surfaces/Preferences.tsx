import { type ReactNode, useEffect, useRef, useState } from "react";
import {
  type Action,
  type AgentClient,
  type Corner,
  type Crosshair,
  type Folder,
  type Destination,
  type Method,
  type Mics,
  type ProjectLook,
  type Ran,
  type SensitiveKind,
  type Settings,
  type ShortcutsView,
  type TrayClick,
  type UpdateState,
  call,
  studio,
} from "../commands";
import { Glass } from "../components/Glass";
import { AFTER, COLUMNS, ProjectAction } from "./QuickSettings";
import { CloseButton, icons } from "../components/icon";
import { FIXED } from "../editor/ColorPicker";
import { DEFAULT_ID, loadSaved } from "../editor/style";
import { type Key, type Language, locale, t } from "../i18n";
import { FORMATS } from "../files";
import { useOn } from "../hooks";
import { appSettings } from "../settings";
import { SHORTCUT_GROUPS, actionLabel, heldOf, keyNames, keysOf, reloadShortcuts } from "../shortcuts";
import { frameOf } from "./selection";
import { FAMILIES, type Family, PINS, PREFS, type Prefs, TOOLS, type Tool, keyOf, loadPrefs } from "./Editor";

/** The `{token}`s of a file name template; `output::name` in the core replaces them. */
const TOKENS = ["year", "month", "monthName", "day", "weekday", "hour", "minute", "second", "app", "title", "counter", "random"] as const;
const CROSSHAIRS = [
  ["off", "prefs.crosshairOff"],
  ["always", "prefs.crosshairAlways"],
  ["alt", "prefs.crosshairAlt"],
] as const satisfies [Crosshair, Key][];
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
const heldBy = (action: Action) => t("shortcuts.conflict").replace("{action}", actionLabel(action));
/** What a shortcut or a letter refused for being taken names: the action or the tool that has it. */
const conflictOf = (error: unknown) => String(error).match(/^conflict:(\w+)$/)?.[1];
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
/** The seconds of the timer and of the recording's countdown. */
const COUNTDOWNS = [3, 5, 10];
const seconds = (list: number[]) => list.map((each): [number, string] => [each, `${each} s`]);
/** A 0 to 100 size, by name. */
const sizeName = (size: number) => t(SIZE_NAMES[Math.min(4, Math.floor(size / 20))]);
const VIDEO_MAX = [
  ["origin", "prefs.videoOrigin"],
  ["p1080", "prefs.video1080"],
  ["p720", "prefs.video720"],
] as const;
export const GIF_FPS = [15, 12, 10];
/** The name of a GIF quality from 1 to 100. */
export const gifCare = (quality: number) => quality >= 80 ? "high" : quality >= 50 ? "medium" : "low";
const GIF_WIDTHS = [800, 1200, 0];

/** The ten pages, in the order of the side list. */
const PAGES = [
  ["general", "prefs.pageGeneral", "prefs.pageGeneralLead", icons.gear],
  ["shortcuts", "prefs.pageShortcuts", "prefs.pageShortcutsLead", icons.keys],
  ["after", "prefs.pageAfter", "prefs.pageAfterLead", icons.check],
  ["thumb", "prefs.pageThumb", "prefs.pageThumbLead", icons.image],
  ["captures", "prefs.pageCaptures", "prefs.pageCapturesLead", icons.area],
  ["recording", "prefs.pageRecording", "prefs.pageRecordingLead", icons.record],
  ["editor", "prefs.pageEditor", "prefs.pageEditorLead", icons.pencil],
  ["files", "prefs.pageFiles", "prefs.pageFilesLead", icons.folder],
  ["agents", "prefs.pageAgents", "prefs.pageAgentsLead", icons.agent],
  ["about", "prefs.pageAbout", "prefs.pageAboutLead", icons.info],
] as const satisfies [string, Key, Key, ReactNode][];
type Page = (typeof PAGES)[number][0];
const pageOf = (name: string | null) => PAGES.find(([page]) => page === name)?.[0] ?? "general";

/** Preferences window: ten pages in a side list. Every change applies at once and is kept; nothing waits for a button. */
export function Preferences() {
  // A link may open the preferences on a page, or turn the open ones to it.
  const [page, setPage] = useState<Page>(() => pageOf(new URLSearchParams(location.search).get("page")));
  useOn("preferences:page", (name) => setPage(pageOf(name)));
  const [settings, setSettings] = useState<Settings>(appSettings);
  useOn("settings:changed", setSettings);
  // The version running, and the newer one the daily check or "Check now" found.
  const [update, setUpdate] = useState<UpdateState>();
  const loadUpdate = () => void call("updates_state").then(setUpdate);
  useEffect(loadUpdate, []);
  useOn("updates:changed", loadUpdate);

  // Applied at once, without a button: the core writes the settings at each change and every surface follows.
  // `save` false only shows it, for a slider being dragged: it is saved once let go. A change the core refuses shows
  // what is in force again, never what was asked: the core says it failed.
  const change = (patch: Partial<Settings>, save = true) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    if (!save) return undefined;
    return call("settings_set", { settings: next }).catch((error) => {
      console.error(error);
      return call("settings_get").then(setSettings, console.error);
    });
  };
  const lead = PAGES.find(([name]) => name === page)!;

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="thick" className="gc-enter h-full rounded-2xl">
        <div className="flex h-full flex-col">
          <header data-tauri-drag-region className="flex items-center gap-2 border-b border-gc-line px-[11px] py-[9px]">
            <h1 data-tauri-drag-region className="flex-1 pl-2 text-[15px] leading-5 font-semibold">
              {t("preferences.title")}
            </h1>
            <CloseButton />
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
                  {name === "about" && update?.available && (
                    <i aria-label={t("update.title").replace("{version}", update.available.version)} className="ml-auto size-[7px] rounded-full bg-gc-warn" />
                  )}
                </button>
              ))}
            </nav>
            <main key={page} className="min-h-0 overflow-y-auto bg-gc-pane px-[26px] pt-[22px] pb-[30px]">
              <h2 className="text-[20px] leading-[26px] font-semibold tracking-[-0.01em]">{t(lead[1])}</h2>
              {/* The About page waits for `update`, lead included: the Store's lead never replaces the `.exe`'s under the user's eyes. */}
              {(page !== "about" || update) && (
                <p className="mt-0.5 text-[14px] text-gc-muted">{t(page === "about" && update?.store ? "prefs.pageAboutStore" : lead[2])}</p>
              )}
              {page === "general" && <General settings={settings} change={change} exe={update?.store === false} />}
              {page === "shortcuts" && <Shortcuts />}
              {page === "after" && <After settings={settings} change={change} />}
              {page === "thumb" && <Thumb settings={settings} change={change} goTo={setPage} />}
              {page === "captures" && <Captures settings={settings} change={change} />}
              {page === "recording" && <Recording settings={settings} change={change} />}
              {page === "editor" && <EditorPage settings={settings} change={change} />}
              {page === "files" && <Files settings={settings} change={change} />}
              {page === "agents" && <Agents settings={settings} change={change} exe={update?.store === false} />}
              {page === "about" && update && <About update={update} setUpdate={setUpdate} />}
            </main>
          </div>
        </div>
      </Glass>
    </div>
  );
}

type PageProps = { settings: Settings; change: (patch: Partial<Settings>, save?: boolean) => unknown };

/** The props of a `Range` over a numeric setting: shown while dragged, saved once let go. */
const slide = <K extends keyof Settings>(settings: Settings, change: PageProps["change"], key: K) => ({
  value: settings[key] as number,
  onChange: (value: number) => change({ [key]: value } as Partial<Settings>, false),
  onCommit: (value: number) => change({ [key]: value } as Partial<Settings>),
});
type Flag = { [K in keyof Settings]: Settings[K] extends boolean ? K : never }[keyof Settings];
type Picked = { [K in keyof Settings]: Settings[K] extends string | number ? K : never }[keyof Settings];
type More = { sub?: boolean; dim?: boolean; disabled?: boolean };

/** The rows of a page: a switch on a setting that is on or off, a drop-down on one with a few values. */
const rows = (settings: Settings, change: PageProps["change"]) => ({
  toggle: (key: Flag, label: Key, hint?: Key, more: More = {}) => (
    <Row label={t(label)} hint={hint && t(hint)} sub={more.sub} dim={more.dim}>
      <Switch label={t(label)} checked={settings[key]} disabled={more.disabled} onChange={(on) => change({ [key]: on })} />
    </Row>
  ),
  choose: (key: Picked, label: Key, options: [string | number, string][], hint?: Key, more: More = {}) => (
    <Row label={t(label)} hint={hint && t(hint)} sub={more.sub} dim={more.dim}>
      <Choice label={t(label)} options={options} value={settings[key]} onChange={(value) => change({ [key]: value })} />
    </Row>
  ),
});

/** `exe`: KeenShot runs from its `.exe` installer, not from the Microsoft Store, which updates its copy itself and
 * puts `keenshot-cli` in the PATH. False until known, so that a Store user never sees these rows flash. */
type ExeProps = PageProps & { exe: boolean };

/** What `autostart_set` answers when Windows keeps the Store version's start at sign-in off (`shell.rs`). */
const AUTOSTART_REFUSED: Record<string, Key> = { "disabled by user": "prefs.autostartUser", "disabled by policy": "prefs.autostartPolicy" };

/** The start at sign-in as Windows has it, and a hint saying why Windows refused to turn it on, if it did. */
export function useAutostart() {
  const [on, setOn] = useState<boolean>();
  const [refused, setRefused] = useState<Key>();
  useEffect(() => void call("autostart_get").then(setOn), []);
  const set = (next: boolean) =>
    call("autostart_set", { on: next })
      .then((now) => {
        setOn(now);
        setRefused(undefined);
      })
      .catch((error) => {
        console.error(error);
        setRefused(AUTOSTART_REFUSED[error]);
        return call("autostart_get").then(setOn);
      });
  const hint = refused && (
    <span role="alert" className="block text-gc-record">
      {t(refused)}
    </span>
  );
  return { on: !!on, set, hint };
}

function General({ settings, change, exe }: ExeProps) {
  const { toggle, choose } = rows(settings, change);
  const autostart = useAutostart();
  return (
    <>
      <Group title={t("prefs.startup")}>
        <Row label={t("prefs.autostart")} hint={autostart.hint}>
          <Switch label={t("prefs.autostart")} checked={autostart.on} onChange={autostart.set} />
        </Row>
        {toggle("trayIcon", "prefs.trayIcon", "prefs.trayIconHint")}
        {choose("trayClick", "prefs.trayClick", CLICKS.map(([value, key]) => [value, t(key)]))}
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
        {choose("language", "prefs.language", LANGUAGES.map(([value, name]) => [value, name || t("prefs.languageSystem")]))}
        {toggle("solid", "prefs.solid", "prefs.solidHint")}
      </Group>
      <Group title={t("prefs.desktop")}>
        {toggle("hideIcons", "prefs.hideIcons")}
      </Group>
      {exe && (
        <Group title={t("prefs.updates")}>
          {toggle("updates", "prefs.updatesAuto", "prefs.updatesHint")}
        </Group>
      )}
    </>
  );
}

/** Each action's shortcut: a field that listens for keys when clicked; erasing them gives them back. */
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
      const other = conflictOf(error) as Action | undefined;
      const text = other ? heldBy(other) : t("shortcuts.invalid");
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
      reloadShortcuts().then(setView);
    };
  }, [listening]);

  if (!view) return null;
  const fold = (text: string) => text.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
  const needle = fold(query.trim());
  const groups = SHORTCUT_GROUPS.map(([title, rows]) => [title, rows.filter((action) => fold(actionLabel(action)).includes(needle))] as const).filter(([, rows]) => rows.length);
  const tools = TOOLS.filter((entry) => fold(t(entry.label)).includes(needle));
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
      {printScreen && (view.printScreenReserved || printScreen.refused) && <PrintScreenHelp windows={view.printScreenReserved} onRetry={() => reloadShortcuts().then(setView)} />}
      {groups.length === 0 && tools.length === 0 && <p className="mt-5 text-[14px] text-gc-muted">{t("shortcuts.none")}</p>}
      {groups.map(([title, rows]) => (
        <Group key={title} title={t(title)}>
          {rows.map((action) => {
            const label = actionLabel(action);
            const row = view.rows.find((one) => one.action === action)!;
            const problem = refusal?.action === action ? refusal.text : row.holder ? heldBy(row.holder) : row.refused && row.on && row.keys ? t("shortcuts.taken") : undefined;
            return (
              <Row
                key={action}
                label={label}
                hint={problem && <span role="alert" className="text-gc-record">{problem}</span>}
              >
                <KeyField
                  label={label}
                  keys={listening === action ? held : row.keys}
                  listening={listening === action}
                  off={!row.on}
                  clash={!!problem}
                  onClick={() => setListening(listening === action ? undefined : action)}
                />
              </Row>
            );
          })}
        </Group>
      ))}
      {tools.length > 0 && <EditorKeys tools={tools.map((entry) => entry.tool)} />}
    </>
  );
}

/** The letter of each editor tool: a field that listens for one letter when clicked; one another tool has is refused,
 * named. The editors follow at once. */
function EditorKeys({ tools }: { tools: Tool[] }) {
  const [listening, setListening] = useState<Tool>();
  const [refusal, setRefusal] = useState<{ tool: Tool; text: string }>();
  const label = (tool: Tool) => t(TOOLS.find((entry) => entry.tool === tool)!.label);

  useEffect(() => {
    if (!listening) return;
    const tool = listening;
    const down = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (["Control", "Alt", "Shift", "Meta", "AltGraph"].includes(event.key)) return;
      setListening(undefined);
      if (event.key === "Escape") return;
      if (!/^[a-z]$/i.test(event.key) || event.ctrlKey || event.altKey || event.metaKey) return setRefusal({ tool, text: t("prefs.editorKeyLetter") });
      call("editor_key_set", { tool, key: event.key }).then(
        () => setRefusal(undefined),
        (error) => {
          const other = conflictOf(error) as Tool | undefined;
          setRefusal({ tool, text: other ? t("prefs.editorKeyTaken").replace("{tool}", label(other)) : t("prefs.editorKeyLetter") });
        },
      );
    };
    const leave = () => setListening(undefined);
    window.addEventListener("keydown", down, true);
    window.addEventListener("blur", leave);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("blur", leave);
    };
  }, [listening]);

  return (
    <Group title={t("prefs.pageEditor")}>
      {tools.map((tool) => {
        const problem = refusal?.tool === tool ? refusal.text : undefined;
        return (
          <Row key={tool} label={label(tool)} hint={problem && <span role="alert" className="text-gc-record">{problem}</span>}>
            <KeyField
              label={label(tool)}
              keys={listening === tool ? "" : `Key${keyOf(tool)}`}
              listening={listening === tool}
              clash={!!problem}
              onClick={() => setListening(listening === tool ? undefined : tool)}
            />
          </Row>
        );
      })}
    </Group>
  );
}

/** Key caps of a shortcut; a click makes it listen for new keys. */
function KeyField({ label, keys, listening, off, clash, onClick }: { label: string; keys: string; listening: boolean; off?: boolean; clash?: boolean; onClick: () => void }) {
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
              {COLUMNS.map(([, , title]) => (
                <th key={title} className="w-[110px] pt-2.5 pb-1.5 text-[12.5px] font-semibold text-gc-muted">{t(title)}</th>
              ))}
            </tr>
          </thead>
          <tbody>
            {AFTER.map(([key, label]) => (
              <tr key={key} className="border-t border-gc-line">
                <td className="py-2.5 font-medium">{t(label)}</td>
                {COLUMNS.map(([when, never, title]) => (
                  <td key={when} className="text-center">
                    {never.includes(key) ? (
                      <span className="text-gc-muted">–</span>
                    ) : (
                      <input
                        type="checkbox"
                        aria-label={`${t(label)}, ${t(title)}`}
                        checked={settings[when][key]}
                        disabled={key === "reveal" && !settings[when].save}
                        onChange={(event) => change({ [when]: { ...settings[when], [key]: event.target.checked } })}
                        className="size-[15px] accent-gc-primary disabled:opacity-40"
                      />
                    )}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </Group>
      {studio && <Group title={t("project.title")}>
        <div className="py-2"><ProjectAction edit={settings.editProject} change={change} /></div>
      </Group>}
    </>
  );
}

/** As `settings.rs` has it. */
const LOOK: ProjectLook = { barPlace: "area", barOpacity: 100, frameColor: "#ffffff", frameWidth: 1, frameDim: 52 };
const PLACES = [
  ["area", "project.placeArea"],
  ["top", "project.placeTop"],
  ["bottom", "project.placeBottom"],
  ["left", "project.placeLeft"],
  ["right", "project.placeRight"],
] as const satisfies [ProjectLook["barPlace"], Key][];
const SPOTS = {
  area: "left-1/2 top-[calc(76%+6px)] -translate-x-1/2", top: "left-1/2 top-1 -translate-x-1/2", bottom: "left-1/2 bottom-1 -translate-x-1/2",
  left: "left-1 top-1/2 -translate-y-1/2", right: "right-1 top-1/2 -translate-y-1/2",
};

/** The colors a frame or a click can take. */
function Colors({ label, value, onChange }: { label: string; value: string; onChange: (color: string) => void }) {
  return (
    <div role="radiogroup" aria-label={label} className="flex gap-1.5">
      {FIXED.map((color) => (
        <button
          key={color}
          role="radio"
          aria-checked={value === color}
          aria-label={color.slice(1).toUpperCase()}
          title={color.slice(1).toUpperCase()}
          onClick={() => onChange(color)}
          className={`size-[18px] rounded-full ${value === color ? "shadow-[0_0_0_2px_var(--gc-bg-2),0_0_0_4px_var(--gc-ink)]" : "shadow-[inset_0_0_0_1px_var(--gc-line-2)]"}`}
          style={{ background: color }}
        />
      ))}
    </div>
  );
}

/** The bar and the frame of the video projects, on a drawing of the screen. */
function LookGroup({ settings, change }: PageProps) {
  const look = settings.projectLook;
  const set = (patch: Partial<ProjectLook>, save?: boolean) => change({ projectLook: { ...look, ...patch } }, save);
  const range = (key: "barOpacity" | "frameWidth" | "frameDim", label: Key, min: number, max: number, unit: string, hint?: Key) => (
    <Row label={t(label)} hint={hint && t(hint)}>
      <Range label={t(label)} min={min} max={max} value={look[key]} text={`${look[key]} ${unit}`}
        onChange={(value) => set({ [key]: value }, false)} onCommit={(value) => set({ [key]: value })} />
    </Row>
  );
  return (
    <Group title={t("project.look")}>
      <div role="img" aria-label={t("project.lookPreview")} data-look className="relative my-3 h-40 overflow-hidden rounded-lg bg-[linear-gradient(135deg,#8fb4e8,#e8d9b0)]">
        <div className="absolute inset-x-1/4 top-[22%] bottom-[24%]" style={{ boxShadow: frameOf(look, settings.recDim) }} />
        <div className={`absolute flex items-center gap-1 rounded-full p-1 ${SPOTS[look.barPlace]}`}>
          <span className="absolute inset-0 rounded-full bg-gc-bg-2" style={{ opacity: look.barOpacity / 100 }} />
          <span className="relative h-3 w-8 rounded-full bg-gc-record" />
          {[0, 1, 2].map((n) => <span key={n} className="relative size-2 rounded-full bg-gc-ink-2" style={{ opacity: look.barOpacity / 100 }} />)}
        </div>
      </div>
      <Row label={t("project.barPlace")}>
        <Choice label={t("project.barPlace")} options={PLACES.map(([place, key]) => [place, t(key)])} value={look.barPlace} onChange={(barPlace) => set({ barPlace })} />
      </Row>
      {range("barOpacity", "project.barOpacity", 40, 100, "%", "project.barOpacityHint")}
      <Row label={t("project.frameColor")}><Colors label={t("project.frameColor")} value={look.frameColor} onChange={(frameColor) => set({ frameColor })} /></Row>
      {range("frameWidth", "project.frameWidth", 1, 12, "px")}
      {range("frameDim", "project.frameDim", 0, 80, "%", "project.frameDimHint")}
      <div className="border-t border-gc-line py-2 text-right">
        <button className={`${SECONDARY} disabled:opacity-40`} disabled={Object.entries(LOOK).every(([key, value]) => look[key as keyof ProjectLook] === value)}
          onClick={() => set(LOOK)}>{t("project.lookReset")}</button>
      </div>
    </Group>
  );
}

function Recording({ settings, change }: PageProps) {
  const [mics, setMics] = useState<Mics>();
  useEffect(() => void call("record_microphones").then(setMics).catch(console.error), []);
  const quality = ({ high: "prefs.gifHigh", medium: "prefs.gifMedium", low: "prefs.gifLow" } as const)[gifCare(settings.gifQuality)];
  const { toggle, choose } = rows(settings, change);
  return (
    <>
      <Group title={t("prefs.during")}>
        {toggle("recBar", "prefs.recBar", studio ? "project.preferences" : "prefs.recBarHint")}
        {toggle("recCountdown", "prefs.recCountdown")}
        {choose("recCountdownSeconds", "prefs.recCountdownSeconds", seconds(COUNTDOWNS), undefined, { sub: true, dim: !settings.recCountdown })}
        {toggle("recDim", "prefs.recDim", "prefs.recDimHint")}
        {toggle("recDimOnly", "prefs.recDimOnly", undefined, { sub: true, dim: !settings.recDim, disabled: !settings.recDim })}
        {toggle("recCursor", "prefs.recCursor")}
      </Group>
      {studio && <LookGroup settings={settings} change={change} />}
      <Group title={t("prefs.clicks")}>
        {toggle("recClicks", "prefs.recClicks")}
        <Row label={t("prefs.clickColor")} sub dim={!settings.recClicks}>
          <Colors label={t("prefs.clickColor")} value={settings.clickColor} onChange={(clickColor) => change({ clickColor })} />
        </Row>
        <Row label={t("prefs.size")} sub dim={!settings.recClicks}>
          <Range label={t("prefs.size")} min={0} max={100} {...slide(settings, change, "clickSize")} text={sizeName(settings.clickSize)} />
        </Row>
        <Row label={t("prefs.clickStyle")} sub dim={!settings.recClicks}>
          <Seg label={t("prefs.clickStyle")} options={[["outline", t("prefs.clickOutline")], ["fill", t("prefs.clickFill")]]} value={settings.clickFill ? "fill" : "outline"} onChange={(style) => change({ clickFill: style === "fill" })} />
        </Row>
        {toggle("clickAnimate", "prefs.clickAnimate", "prefs.clickAnimateHint", { sub: true, dim: !settings.recClicks })}
      </Group>
      <Group title={t("prefs.keys")}>
        {toggle("recKeys", "prefs.recKeys", "prefs.recKeysHint")}
        <Row label={t("prefs.keysContent")} sub dim={!settings.recKeys}>
          <Seg label={t("prefs.keysContent")} options={[["combos", t("prefs.keysCombos")], ["all", t("prefs.keysAll")]]} value={settings.keysAll ? "all" : "combos"} onChange={(content) => change({ keysAll: content === "all" })} />
        </Row>
        {choose("keysPosition", "prefs.keysPosition", [["center", t("prefs.keysCenter")], ["left", t("prefs.keysLeft")], ["right", t("prefs.keysRight")]], undefined, { sub: true, dim: !settings.recKeys })}
        <Row label={t("prefs.size")} sub dim={!settings.recKeys}>
          <Range label={t("prefs.size")} min={0} max={100} {...slide(settings, change, "keysSize")} text={sizeName(settings.keysSize)} />
        </Row>
        <Row label={t("prefs.keysStyle")} sub dim={!settings.recKeys}>
          <Seg label={t("prefs.keysStyle")} options={[["dark", t("prefs.keysDark")], ["light", t("prefs.keysLight")]]} value={settings.keysLight ? "light" : "dark"} onChange={(style) => change({ keysLight: style === "light" })} />
        </Row>
      </Group>
      <Group title={t("prefs.video")}>
        {choose("videoFps", "prefs.videoFps", [[60, "60"], [30, "30"]])}
        {choose("videoMax", "prefs.videoMax", VIDEO_MAX.map(([value, key]) => [value, t(key)]))}
        {toggle("videoDownscale", "prefs.downscale", "prefs.downscaleHint")}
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
        {toggle("audioMono", "prefs.audioMono")}
        <Row label={t("prefs.audioTracks")} hint={t("prefs.audioTracksHint")}>
          <Seg label={t("prefs.audioTracks")} options={[["one", t("prefs.trackOne")], ["two", t("prefs.trackTwo")]]} value={settings.audioSeparate ? "two" : "one"} onChange={(tracks) => change({ audioSeparate: tracks === "two" })} />
        </Row>
      </Group>
      <Group title={t("prefs.gif")}>
        {choose("gifFps", "prefs.gifFps", GIF_FPS.map((fps) => [fps, String(fps)]))}
        {choose("gifWidth", "prefs.gifWidth", GIF_WIDTHS.map((width) => [width, width ? `${width} px` : t("prefs.videoOrigin")]), "prefs.gifWidthHint")}
        {toggle("gifOptimize", "prefs.gifOptimize", "prefs.gifOptimizeHint")}
        <Row label={t("prefs.gifQuality")}>
          <Range label={t("prefs.gifQuality")} min={1} max={100} {...slide(settings, change, "gifQuality")} text={t(quality)} />
        </Row>
        {toggle("gifKeepMp4", "prefs.gifKeepMp4", "prefs.gifKeepMp4Hint")}
      </Group>
    </>
  );
}

/** When a thumbnail shows, as the After capture page sets it for images and recordings. */
const SHOWN: Record<string, Key> = { "true,true": "prefs.thumbShowBoth", "true,false": "prefs.thumbShowImage", "false,true": "prefs.thumbShowRecording", "false,false": "prefs.thumbShowNever" };

/** The thumbnail, and the pins a thumbnail becomes. Whether it shows is set with the rest of After capture, linked from here. */
function Thumb({ settings, change, goTo }: PageProps & { goTo: (page: Page) => void }) {
  const { toggle, choose } = rows(settings, change);
  const never = !settings.after.thumbnail && !settings.afterRecording.thumbnail;
  return (
    <>
      <Group title={t("prefs.display")}>
        <Row label={t("prefs.thumbShow")} hint={t(SHOWN[`${settings.after.thumbnail},${settings.afterRecording.thumbnail}`])}>
          <button onClick={() => goTo("after")} className={SECONDARY}>
            {t("prefs.thumbShowChange")}
          </button>
        </Row>
      </Group>
      <Group title={t("prefs.place")}>
        <Row label={t("prefs.corner")} dim={never}>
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
        <Row label={t("prefs.size")} dim={never}>
          <Range label={t("prefs.size")} min={1} max={5} {...slide(settings, change, "thumbSize")} text={t(SIZE_NAMES[settings.thumbSize - 1])} />
        </Row>
      </Group>
      <Group title={t("prefs.closing")}>
        {toggle("thumbAutoClose", "prefs.autoClose", undefined, { dim: never })}
        {choose("thumbDelay", "prefs.delay", seconds(DELAYS), undefined, { sub: true, dim: never || !settings.thumbAutoClose })}
        {toggle("thumbDropClose", "prefs.dropClose", "prefs.dropCloseHint", { dim: never })}
      </Group>
      <Group title={t("prefs.pins")}>
        {toggle("pinRound", "prefs.pinRound")}
        {toggle("pinBorder", "prefs.pinBorder")}
      </Group>
    </>
  );
}

function Captures({ settings, change }: PageProps) {
  const lossless = settings.format === "png";
  const { toggle, choose } = rows(settings, change);
  const [languages, setLanguages] = useState<string[]>([]);
  useEffect(() => void call("ocr_languages").then(setLanguages).catch(console.error), []);
  const names = new Intl.DisplayNames([locale], { type: "language" });
  return (
    <>
      <Group title={t("prefs.file")}>
        <Row label={t("prefs.format")}>
          <Seg label={t("prefs.format")} options={FORMATS.map(([format, name]) => [format, name])} value={settings.format} onChange={(format) => change({ format })} />
        </Row>
        <Row label={t("prefs.quality")} hint={t("prefs.qualityHint")} sub dim={lossless}>
          <Range label={t("prefs.quality")} min={1} max={100} {...slide(settings, change, "quality")} text={`${settings.quality} %`} disabled={lossless} />
        </Row>
        {toggle("downscale", "prefs.downscale", "prefs.downscaleHint")}
        {toggle("border", "prefs.border")}
      </Group>

      <Group title={t("prefs.selection")}>
        {choose("crosshair", "prefs.crosshair", CROSSHAIRS.map(([value, key]) => [value, t(key)]))}
        {toggle("loupe", "prefs.loupe", "prefs.loupeHint", { sub: true, dim: settings.crosshair === "off" })}
        {toggle("freeze", "prefs.freeze", "prefs.freezeHint")}
        {toggle("cursor", "prefs.cursor", "prefs.cursorHint")}
        {choose("timer", "prefs.timer", seconds(COUNTDOWNS))}
      </Group>

      <Group title={t("prefs.text")}>
        <Row label={t("prefs.textLanguage")} hint={t("prefs.textLanguageHint")}>
          <Choice
            label={t("prefs.textLanguage")}
            options={[["", t("prefs.textLanguageAuto")], ...languages.map((tag): [string, string] => [tag, names.of(tag) ?? tag])]}
            value={settings.textLanguage ?? ""}
            onChange={(tag) => change({ textLanguage: tag || null })}
          />
        </Row>
        {toggle("textLines", "prefs.textLines", "prefs.textLinesHint")}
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
            {...slide(settings, change, "windowMargin")}
            text={t("prefs.windowMarginValue").replace("{n}", String(settings.windowMargin))}
            disabled={!settings.windowWallpaper}
          />
        </Row>
        {toggle("windowShadow", "prefs.windowShadow")}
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
        {toggle("styleShuffle", "prefs.styleShuffle", undefined, { sub: true, dim: !settings.stylePreset })}
      </Group>

      <Group title={t("prefs.compatibility")}>
        {choose("method", "prefs.method", METHODS.map(([value, key]) => [value, t(key)]), "prefs.methodHint")}
      </Group>
    </>
  );
}

/** The editor's own preferences live with its other choices in the web view's storage; an open editor follows them. */
function EditorPage({ settings, change }: PageProps) {
  const [prefs, setPrefs] = useState<Prefs>(loadPrefs);
  const { toggle } = rows(settings, change);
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
        {toggle("editorHideAfterCopy", "prefs.hideEditor")}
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
    </>
  );
}

function Files({ settings, change }: PageProps) {
  const [template, setTemplate] = useState(settings.template);
  const [preview, setPreview] = useState("");
  const [clearFailed, setClearFailed] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const { toggle, choose } = rows(settings, change);

  useEffect(() => void call("name_preview", { template }).then(setPreview), [template, settings.format]);

  // An empty template comes back as the factory one; one that could not be saved gives way to the one in force.
  const commit = (value: string) =>
    (change({ template: value }) as Promise<Settings | void>).then((saved) => setTemplate(saved ? saved.template : settings.template));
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

  return (
    <>
      <Group title={t("prefs.folder")}>
        <FolderRow />
        {studio && <>
          <FolderRow destination="projects" />
          <FolderRow destination="exports" />
        </>}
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
        {choose("historyDays", "prefs.keep", KEEP.map(([days, key]) => [days, t(key)]))}
        <Row
          label={t("prefs.clearHistory")}
          hint={
            <>
              {t("prefs.clearHistoryHint")}
              {clearFailed && (
                <span role="alert" className="block text-gc-record">
                  {t("prefs.clearHistoryFailed")}
                </span>
              )}
            </>
          }
        >
          <button
            onClick={() =>
              confirm(t("prefs.clearHistoryConfirm")) &&
              call("history_clear").then(
                () => setClearFailed(false),
                (error) => {
                  console.error(error);
                  setClearFailed(true);
                },
              )
            }
            className={`${SECONDARY} text-gc-record`}
          >
            {t("prefs.clearHistoryButton")}
          </button>
        </Row>
      </Group>
      <Group title={t("prefs.automation")}>
        {toggle("links", "prefs.links", "prefs.linksHint")}
      </Group>
    </>
  );
}

/** The kinds of sensitive value, in the order of their switches. */
const KINDS = [
  ["email", "prefs.sensitiveEmail"],
  ["card", "prefs.sensitiveCard"],
  ["key", "prefs.sensitiveKey"],
  ["iban", "prefs.sensitiveIban"],
  ["ip", "prefs.sensitiveIp"],
  ["phone", "prefs.sensitivePhone"],
] as const satisfies [SensitiveKind, Key][];

/** The longest side of a capture an agent's model sees, in px. */
const IMAGE_SIZES = [1024, 1568, 2048, 2576];
const CLIENT_NAMES = { claude: "prefs.clientClaude", codex: "prefs.clientCodex", opencode: "prefs.clientOpenCode" } as const satisfies Record<AgentClient["id"], Key>;
const CLIENT_IDS = Object.keys(CLIENT_NAMES) as AgentClient["id"][];

/** Consent for AI agents and `keenshot-cli`, the agents to connect, and the command line in the PATH. */
function Agents({ settings, change, exe }: ExeProps) {
  const { toggle, choose } = rows(settings, change);
  const [listed, setListed] = useState<boolean>();
  const [failed, setFailed] = useState(false);
  useEffect(() => void (exe && call("path_get").then(setListed).catch(console.error)), [exe]);
  const switchPath = () =>
    call("path_set", { on: !listed })
      .then((now) => {
        setListed(now);
        setFailed(false);
      })
      .catch((error) => {
        console.error(error);
        setFailed(true);
      });
  const sizes = IMAGE_SIZES.map((size) => [size, t(size === 1568 ? "prefs.agentImageDefault" : "prefs.agentImagePx").replace("{n}", String(size))] as [number, string]);
  return (
    <>
      <Group title={t("prefs.agentsAccess")}>
        {toggle("agents", "prefs.agents", "prefs.agentsHint")}
        {choose("agentImageMax", "prefs.agentImage", sizes, "prefs.agentImageHint")}
        {toggle("redactAgents", "prefs.redactAgents", "prefs.redactAgentsHint")}
      </Group>
      <Group title={t("prefs.sensitive")}>
        <p className="py-[9px] text-[12.5px] leading-[17px] font-normal text-gc-muted">{t("prefs.sensitiveHint")}</p>
        {KINDS.map(([kind, label]) => (
          <Row key={kind} label={t(label)}>
            <Switch
              label={t(label)}
              checked={settings.redactKinds.includes(kind)}
              onChange={(on) => change({ redactKinds: on ? [...settings.redactKinds, kind] : settings.redactKinds.filter((k) => k !== kind) })}
            />
          </Row>
        ))}
      </Group>
      <Clients />
      {/* Only for typing keenshot-cli in a terminal: folded away from the agents, which need none of it. */}
      {exe && (
        <details className="group mt-5">
          <summary className="mb-1.5 ml-0.5 flex w-fit cursor-default list-none items-center gap-1 font-semibold tracking-[0.01em] text-gc-muted select-none hover:text-gc-ink [&::-webkit-details-marker]:hidden">
            <span className="-rotate-90 transition-transform group-open:rotate-0">{icons.chevron}</span>
            {t("prefs.advanced")}
          </summary>
          <div className="rounded-xl bg-gc-fill px-3.5">
            <Row
              label={t("prefs.cliPath")}
              hint={
                <>
                  {t("prefs.cliPathHint")}
                  {failed && (
                    <span role="alert" className="block text-gc-record">
                      {t("prefs.pathFailed")}
                    </span>
                  )}
                </>
              }
            >
              <button onClick={switchPath} disabled={listed === undefined} className={`${SECONDARY} disabled:opacity-50`}>
                {t(listed ? "prefs.pathRemove" : "prefs.pathAdd")}
              </button>
            </Row>
          </div>
        </details>
      )}
    </>
  );
}

/** A button that copies `text`, and says so for a moment. */
function CopyButton({ text, label }: { text: string; label: Key }) {
  const [copied, setCopied] = useState(false);
  const copy = () =>
    navigator.clipboard.writeText(text).then(() => {
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    }, console.error);
  return (
    <button onClick={copy} className={SECONDARY}>
      {t(copied ? "prefs.copied" : label)}
    </button>
  );
}

/** What `agent_clients` and `agent_connect` answer when the Store version's alias is not there (`bridge.rs`). */
const ALIAS_OFF = "alias off";

/** Claude Code, Codex and OpenCode, each connected through its own command after a confirmation; any other MCP
 * client gets a configuration block to copy. */
function Clients() {
  const [known, setKnown] = useState<{ cli: string; clients: AgentClient[]; channel: string | null }>();
  /** Whether the agents were asked if they are connected: their programs run on a click only, never as the page opens. */
  const [checked, setChecked] = useState(false);
  /** The agent whose command runs. */
  const [running, setRunning] = useState<AgentClient["id"]>();
  /** What the last command printed when it failed, under its agent's row; a success shows in the agent's state. */
  const [ran, setRan] = useState<{ id: AgentClient["id"]; result: Ran }>();
  /** The Store version's `keenshot-cli` alias is turned off in Windows' settings: no command to give an agent. */
  const [aliasOff, setAliasOff] = useState(false);
  const load = (check: boolean) =>
    call("agent_clients", { check })
      .then((now) => {
        setKnown(now);
        setChecked(check);
        setAliasOff(false);
      })
      .catch((error) => {
        console.error(error);
        setAliasOff(error === ALIAS_OFF);
      });
  useEffect(() => void load(false), []);
  const check = (id: AgentClient["id"]) => {
    setRunning(id);
    load(true).finally(() => setRunning(undefined));
  };

  const connect = (client: AgentClient, on: boolean) => {
    const name = t(CLIENT_NAMES[client.id]);
    const command = on ? client.add : client.remove!;
    if (!confirm(t(on ? "prefs.connectConfirm" : "prefs.disconnectConfirm").replace("{agent}", name).replace("{command}", command))) return;
    setRunning(client.id);
    call("agent_connect", { id: client.id, on })
      .catch((error) => ({ ok: false, output: String(error) }))
      .then((result) => setRan({ id: client.id, result }))
      .then(() => load(true))
      .finally(() => setRunning(undefined));
  };

  const config = known && JSON.stringify({ mcpServers: { keenshot: { command: known.cli, args: ["mcp"] } } }, null, 2);
  if (aliasOff)
    return (
      <Group title={t("prefs.agentsConnect")}>
        <p role="alert" className="py-2.5 text-[13px] text-gc-record">
          {t("prefs.aliasOff")}
        </p>
      </Group>
    );
  return (
    <Group title={t("prefs.agentsConnect")}>
      {known?.channel && (
        <p role="alert" className="py-2.5 text-[13px] text-gc-record">
          {t("prefs.channelFailed")}
        </p>
      )}
      {CLIENT_IDS.map((id) => {
        const client = known?.clients.find((one) => one.id === id);
        const unchecked = client?.found && client.checkable && !checked;
        const state: Key = !client
          ? "prefs.clientChecking"
          : !client.found
            ? "prefs.clientMissing"
            : unchecked
              ? "prefs.clientUnchecked"
              : client.connected === null
              ? "prefs.clientNoState"
              : client.connected
                ? "prefs.clientConnected"
                : "prefs.clientNotConnected";
        const output = ran?.id === id ? ran.result : undefined;
        return (
          <Row
            key={id}
            label={t(CLIENT_NAMES[id])}
            hint={
              <>
                {t(state)}
                {output && !output.ok && (
                  <span role="alert" className="mt-1 block font-mono text-[12px] break-all whitespace-pre-wrap text-gc-record">
                    {`${t("prefs.connectFailed")} `}
                    {output.output}
                  </span>
                )}
              </>
            }
          >
            {client && !client.found && <CopyButton text={client.add} label="prefs.copyCommand" />}
            {unchecked && (
              <button onClick={() => check(id)} disabled={running !== undefined} className={`${SECONDARY} disabled:opacity-50`}>
                {t(running === id ? "prefs.clientRunning" : "prefs.clientCheck")}
              </button>
            )}
            {client?.found && !unchecked && (
              <button onClick={() => connect(client, !client.connected)} disabled={running !== undefined} className={`${SECONDARY} disabled:opacity-50`}>
                {t(running === id ? "prefs.clientRunning" : client.connected ? "prefs.disconnect" : "prefs.connect")}
              </button>
            )}
          </Row>
        );
      })}
      <Row label={t("prefs.otherClients")} hint={t("prefs.otherClientsHint")}>
        {config && <CopyButton text={config} label="prefs.copyConfig" />}
      </Row>
    </Group>
  );
}

export function FolderRow({ destination }: { destination?: Destination }) {
  const [folder, setFolder] = useState<Folder | null>();
  const label = t(destination === "projects" ? "project.projectsFolder" : destination === "exports" ? "project.exportsFolder" : "prefs.folderLabel");
  /** A folder just picked that KeenShot cannot write to. */
  const [refused, setRefused] = useState(false);
  useEffect(() => void call("folder_info", { destination }).then(setFolder).catch(() => setRefused(true)), [destination]);
  const pick = async () => {
    const picked = await call("folder_pick", { destination }).catch(() => setRefused(true));
    if (!picked) return;
    setRefused(!picked.usable);
    if (picked.usable) setFolder(picked);
  };
  return (
    <Row
      label={label}
      hint={
        <>
          <span className="block truncate font-mono text-gc-ink-2" title={folder?.path}>
            {folder === null ? t("project.askFolder") : folder?.path}
          </span>
          {(refused || folder?.usable === false) && (
            <span role="alert" className="block text-gc-record">
              {t(refused ? "prefs.folderRefused" : "prefs.folderUnusable")}
            </span>
          )}
        </>
      }
    >
      <button onClick={pick} aria-label={destination ? t("prefs.choose") + " " + label : undefined} className={SECONDARY}>
        {t("prefs.choose")}
      </button>
    </Row>
  );
}

/** What "Check now" says in its row: searching, the time it found nothing newer, or that GitHub did not answer. */
type Checked = { state: "busy" } | { state: "latest"; at: string } | { state: "failed" };

function About({ update, setUpdate }: { update: UpdateState; setUpdate: (update: UpdateState) => void }) {
  const [checked, setChecked] = useState<Checked>();
  const check = () => {
    setChecked({ state: "busy" });
    call("updates_check")
      .then((found) => {
        setUpdate(found);
        setChecked({ state: "latest", at: new Date().toLocaleTimeString(locale, { hour: "2-digit", minute: "2-digit" }) });
      })
      .catch((error) => {
        console.error(error);
        setChecked({ state: "failed" });
      });
  };
  const available = update.available;
  return (
    <>
      {available && (
        <div role="status" className="mt-4 flex items-center gap-3 rounded-xl bg-gc-primary/20 px-3.5 py-3 shadow-[inset_0_0_0_1px_color-mix(in_srgb,var(--gc-primary-text)_40%,transparent)]">
          <span className="grid size-[26px] flex-none place-items-center rounded-full bg-gc-primary text-white">{icons.save}</span>
          <div className="min-w-0 flex-1 text-[14px] leading-5 font-semibold">
            {t("update.title").replace("{version}", available.version)}
            <small className="block text-[12.5px] leading-[17px] font-normal text-gc-ink-2">
              {t("update.current").replace("{version}", update.current)}
            </small>
          </div>
          <button
            onClick={() => call("updates_get").catch(console.error)}
            className="h-7 shrink-0 rounded-lg bg-gc-primary px-3 text-[13px] font-semibold text-white hover:bg-(--gc-primary-h)"
          >
            {t("prefs.updateGet")}
          </button>
        </div>
      )}
      <Group title={t("prefs.application")}>
        <Row label={t("preferences.version")}>
          <span className="font-mono text-[12px] text-gc-muted tabular-nums">KeenShot {update.current}</span>
        </Row>
        {!update.store && (
          <Row label={t("prefs.updates")}>
            <span role="status" className="text-right text-[12.5px] leading-[17px]">
              {checked?.state === "busy" && <span className="text-gc-muted">{t("prefs.updatesChecking")}</span>}
              {checked?.state === "latest" && (
                <span className={available ? "text-gc-primary-text" : "text-gc-success"}>
                  {available
                    ? t("prefs.updateFound").replace("{version}", available.version).replace("{time}", checked.at)
                    : t("prefs.upToDate").replace("{time}", checked.at)}
                </span>
              )}
              {checked?.state === "failed" && <span className="text-gc-warn">{t("prefs.updatesFailed")}</span>}
            </span>
            <button onClick={check} disabled={checked?.state === "busy"} className={`${SECONDARY} disabled:opacity-50`}>
              {t("prefs.checkNow")}
            </button>
          </Row>
        )}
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
export function Seg<T extends string | number | boolean>({
  label,
  options,
  value,
  small,
  disabled,
  onChange,
}: {
  label: string;
  options: [T, string][];
  value: T | null;
  small?: boolean;
  disabled?: boolean;
  onChange: (value: T) => void;
}) {
  return (
    <div role="radiogroup" aria-label={label} className={`inline-flex gap-0.5 rounded-[11px] bg-gc-fill p-[3px] ${disabled ? "opacity-40" : ""}`}>
      {options.map(([option, text]) => (
        <button
          key={String(option)}
          role="radio"
          aria-checked={value === option}
          disabled={disabled}
          onClick={() => onChange(option)}
          className={`rounded-lg font-semibold whitespace-nowrap ${small ? "h-6 px-2 text-[12px]" : "h-[26px] px-[11px] text-[12.5px]"} ${value === option ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "text-gc-ink-2 enabled:hover:bg-gc-fill-h"}`}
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

/** A slider: `onChange` at each step of a drag, `onCommit` once the thumb is let go (or at each key press). */
export function Range({ label, min, max, value, text, disabled, onChange, onCommit }: { label: string; min: number; max: number; value: number; text: string; disabled?: boolean; onChange: (value: number) => void; onCommit?: (value: number) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const commit = useRef(onCommit);
  commit.current = onCommit;
  // The DOM's `change`, which React does not expose: it fires on release, not during the drag.
  useEffect(() => {
    const element = input.current!;
    const released = () => commit.current?.(Number(element.value));
    element.addEventListener("change", released);
    return () => element.removeEventListener("change", released);
  }, []);
  return (
    <div className="flex w-[220px] items-center gap-2.5">
      <input
        ref={input}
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
