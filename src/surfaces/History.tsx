import { getCurrentWindow } from "@tauri-apps/api/window";
import { type KeyboardEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type HistoryAction, type HistoryHit, type HistoryView, type Kind, type ProjectOpen, call, studio, tileUrl } from "../commands";
import { Glass } from "../components/Glass";
import { CloseButton } from "../components/icon";
import { age, weight } from "../files";
import { useOn } from "../hooks";
import { t } from "../i18n";
import { FILTERS } from "./Library";
import { Choice, Seg } from "./Preferences";
import { clock } from "./RecordBar";
import { ProjectShelf } from "./VideoProjects";

function VideoActions({ video, linked }: { video?: number; linked?: string }) {
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [hover, setHover] = useState(false);
  const [resume, setResume] = useState(false);
  useOn("editor:hover", setHover);
  useOn("history:drop", (opened) => setFailed(!opened));
  useEffect(() => {
    let active = true;
    const refresh = () => {
      if (linked) void call("project_list").then((rows) => {
        if (active) setResume(rows.some((row) => row.id === linked));
      }).catch(() => setFailed(true));
    };
    setResume(false);
    refresh();
    const off = getCurrentWindow().onFocusChanged(({ payload }) => payload && refresh());
    return () => { active = false; void off.then((stop) => stop()); };
  }, [linked]);
  const open = async (request: ProjectOpen) => {
    setBusy(true);
    setFailed(false);
    try {
      await call("project_open", { request });
    } catch {
      setFailed(true);
    } finally {
      setBusy(false);
    }
  };
  const button = "rounded-lg bg-gc-fill px-3 py-1.5 font-medium hover:bg-gc-fill-h disabled:opacity-50";
  return (
    <div data-projects className="flex items-center gap-2 text-[13px]">
      <ProjectShelf />
      <button disabled={busy} className={button} onClick={() => open("pick")}>{t("project.openFile")}</button>
      {video !== undefined && <button disabled={busy} className={button} onClick={() => open({ history: video })}>
        {t(resume ? "project.resume" : "project.editVideo")}
      </button>}
      {failed && !hover ? <span role="alert" className="text-gc-record">{t("project.dropFailed")}</span> :
        <span role="status" className={hover ? "text-gc-primary" : "text-gc-muted"}>{t(busy ? "project.working" : "project.drop")}</span>}
    </div>
  );
}

/** Characters of a found line kept before its bold word, fewer for a long word: a tile's width shows about `FITS`. */
const LEAD = 3;
const FITS = 13;

/** The history band, at the top of the screen: the captures it keeps, newest on the left. It stays open
 * while captures are restored, and closes on Escape or its close button. A search keeps only the captures whose
 * text holds it, each with the line found under it. */
export function History() {
  const [view, setView] = useState<HistoryView>();
  const [filter, setFilter] = useState<"all" | Kind>("all");
  const [query, setQuery] = useState("");
  const [program, setProgram] = useState("");
  /** What the search found, by id; none while nothing is searched. */
  const [hits, setHits] = useState<Map<number, HistoryHit>>();
  const [ocr, setOcr] = useState(true);
  const [selected, setSelected] = useState<number>();
  const root = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const field = useRef<HTMLInputElement>(null);

  const [unavailable, setUnavailable] = useState(false);
  const load = () => call("history_list")
    .then((next) => {
      setView(next);
      setUnavailable(false);
    })
    .catch((error) => {
      console.error(error);
      setView(undefined);
      setUnavailable(true);
    });
  useOn("history:changed", load);
  useOn("settings:changed", ({ historyDays }) => {
    setView((current) => current && { ...current, enabled: historyDays > 0 });
  });
  useEffect(() => {
    load();
    root.current!.focus();
    call("ocr_languages")
      .then((tags) => setOcr(tags.length > 0))
      .catch(() => setOcr(false));
  }, []);

  const apps = [...new Set(view?.entries.map((entry) => entry.app ?? "").filter(Boolean))].sort((a, b) => a.localeCompare(b));
  /** The app chosen in the menu, none once its captures all left the history and the menu with them. */
  const app = apps.includes(program) ? program : "";

  // Searched again when the history changes, 150 ms after the last key.
  useEffect(() => {
    if (!query.trim() && !app) {
      setHits(undefined);
      return;
    }
    let live = true;
    const timer = setTimeout(
      () =>
        call("history_search", { query, program: app || null })
          .then((found) => live && setHits(new Map(found.map((hit) => [hit.id, hit]))))
          .catch(console.error),
      150,
    );
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [query, app, view]);

  const shown = view?.entries.filter((entry) => (filter === "all" || entry.kind === filter) && (!hits || hits.has(entry.id))) ?? [];
  const current = shown.find((entry) => entry.id === selected) ?? shown[0];
  useEffect(() => {
    strip.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [current?.id]);

  const act = (action: HistoryAction, id = current?.id) => id !== undefined && call("history_do", { action, id }).catch(console.error);
  const close = () => getCurrentWindow().close();
  /** Restores the first capture the search and the filters keep, searched now: the band's own search may still be
   * waiting for its delay. */
  const restoreFirst = () =>
    (query.trim() || app ? call("history_search", { query, program: app || null }).then((found) => new Set(found.map((hit) => hit.id))) : Promise.resolve(undefined))
      .then((ids) => {
        const first = view?.entries.find((entry) => (filter === "all" || entry.kind === filter) && (!ids || ids.has(entry.id)));
        if (first) act("restore", first.id);
      })
      .catch(console.error);

  const onKey = (event: KeyboardEvent) => {
    if ((event.target as Element).closest("dialog")) return;
    if (event.target instanceof HTMLButtonElement && (event.key === "Enter" || event.key === " ")) return;
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if ((event.ctrlKey && event.key.toLowerCase() === "f") || (event.key === "/" && event.target !== field.current)) field.current!.focus();
    else if (event.key === "Escape") {
      if (query) setQuery("");
      else close();
    } else if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement) {
      // The other keys edit the field's text or choose in the menu; from the field, Enter restores the first
      // capture found and Down goes back to the tiles.
      if (event.target === field.current && event.key === "Enter") restoreFirst();
      else if (event.target === field.current && event.key === "ArrowDown") root.current!.focus();
      else return;
    } else if (step && current) {
      const next = shown[shown.indexOf(current) + step];
      if (next) setSelected(next.id);
    } else if (event.key === "Enter") act("restore");
    else if (event.key === " ") act("preview");
    else if (event.key === "Delete") act("delete");
    else if (event.ctrlKey && event.key.toLowerCase() === "c") act("copy");
    else return;
    event.preventDefault();
  };

  const total = view?.entries.reduce((sum, entry) => sum + entry.bytes, 0) ?? 0;

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="h-full rounded-[18px]">
        <div ref={root} tabIndex={-1} onKeyDown={onKey} className="flex h-full flex-col gap-3 p-3.5 outline-none">
          <header className="flex items-center gap-2">
            <input
              ref={field}
              type="search"
              value={query}
              spellCheck={false}
              placeholder={t(ocr ? "history.search" : "history.searchNoOcr")}
              aria-label={t("history.search")}
              title={`${t(ocr ? "history.search" : "history.searchNoOcr")} · Ctrl F`}
              onChange={(event) => setQuery(event.target.value)}
              className="h-7 w-[260px] min-w-0 rounded-lg bg-transparent px-2.5 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line-2)] outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
            />
            {apps.length > 0 && (
              <Choice
                label={t("history.app")}
                options={[["", t("history.allApps")], ...apps.map((name): [string, string] => [name, name])]}
                value={app}
                onChange={setProgram}
              />
            )}
            <Seg label={t("history.title")} options={FILTERS.map(([value, key]) => [value, t(key)])} value={filter} onChange={setFilter} />
            <div className="ml-auto flex items-center gap-2">
              {view?.enabled && view.entries.length > 0 && (
                <span className="text-[12px] text-gc-muted tabular-nums">
                  {t("history.count").replace("{n}", String(view.entries.length))} · {weight(total)}
                </span>
              )}
              <CloseButton title={`${t("window.close")} · ${t("key.escape")}`} />
            </div>
          </header>
          {studio && <VideoActions video={current?.kind === "video" ? current.id : undefined} linked={current?.videoProject} />}

          {unavailable ? (
            <Empty text={t("history.unavailable")}>
              <button onClick={load} className="h-7 rounded-lg bg-gc-fill px-3 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h">
                {t("history.retry")}
              </button>
            </Empty>
          ) : view && !view.enabled ? (
            <Empty text={t("history.off")}>
              <button onClick={() => call("preferences_open")} className="h-7 rounded-lg bg-gc-fill px-3 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h">
                {t("history.openPreferences")}
              </button>
            </Empty>
          ) : view && shown.length === 0 ? (
            <Empty text={hits && query.trim() ? t("history.noMatch").replace("{q}", query.trim()) : t("history.empty")} />
          ) : (
            <div
              ref={strip}
              role="listbox"
              aria-label={t("history.title")}
              onWheel={(event) => (event.currentTarget.scrollLeft += event.deltaY)}
              className="flex min-h-0 flex-1 gap-3 overflow-x-auto p-1"
            >
              {shown.map((entry) => {
                const chosen = entry.id === current?.id;
                const hit = hits?.get(entry.id);
                const restore = (
                  <button
                    onClick={() => act("restore", entry.id)}
                    className="h-[22px] rounded-md bg-gc-primary px-2 text-[11px] font-semibold text-white hover:bg-[var(--gc-primary-h)]"
                  >
                    {t("history.restore")} ↵
                  </button>
                );
                return (
                  <figure
                    key={entry.id}
                    role="option"
                    aria-selected={chosen}
                    title={entry.name}
                    onClick={() => setSelected(entry.id)}
                    onDoubleClick={() => act(entry.kind === "image" ? "annotate" : "restore", entry.id)}
                    onContextMenu={() => {
                      setSelected(entry.id);
                      act("menu", entry.id);
                    }}
                    className="grid w-[118px] flex-none justify-items-center gap-1.5 text-[12px] text-gc-muted"
                  >
                    <span className="relative">
                    <img
                      src={tileUrl("history", entry.id)}
                      alt=""
                      loading="lazy"
                      decoding="async"
                      draggable={false}
                      className={`aspect-[1.5] w-[118px] rounded-[9px] object-cover ${entry.kind === "video" ? "bg-[#1b1c24]" : "bg-gc-fill"} ${chosen ? "shadow-[0_0_0_2px_var(--gc-primary-h),0_0_0_5px_var(--gc-glow)]" : "shadow-[0_0_0_1px_var(--gc-line)]"}`}
                    />
                    {entry.agent && (
                      <em title={t("history.agentTitle")} className="absolute top-1 left-1 rounded-[5px] bg-black/55 px-1.5 text-[10px] leading-4 font-semibold text-white not-italic">
                        {t("history.agent")}
                      </em>
                    )}
                    {entry.kind !== "image" && (
                      <em className="pointer-events-none absolute inset-x-1.5 bottom-1 flex justify-between font-mono text-[10px] text-white not-italic [text-shadow:0_1px_2px_rgba(0,0,0,.6)]">
                        <span>{entry.kind === "gif" ? "GIF" : t("library.video")}</span>
                        {entry.durationMs != null && <span>{clock(entry.durationMs)}</span>}
                      </em>
                    )}
                    {/* The found line keeps its place under the tile: the button goes on the picture. */}
                    {chosen && hit?.line && <span className="absolute inset-x-0 bottom-1.5 flex justify-center">{restore}</span>}
                    </span>
                    {hit?.line ? (
                      <Excerpt {...hit} />
                    ) : chosen ? (
                      restore
                    ) : (
                      <span className="h-[22px] leading-[22px]">{age(entry.id)}</span>
                    )}
                  </figure>
                );
              })}
            </div>
          )}
        </div>
      </Glass>
    </div>
  );
}

/** A found line, cut on the left so that its bold word shows; whole in its tooltip. */
function Excerpt({ line, bold }: HistoryHit) {
  const chars = Array.from(line);
  const [start, end] = bold ?? [0, 0];
  const before = chars.slice(0, start);
  const lead = Math.min(LEAD, Math.max(0, FITS - 1 - (end - start)));
  return (
    <span title={line} className="h-[22px] w-full truncate text-center leading-[22px]">
      {before.length > lead ? `…${lead ? before.slice(-lead).join("") : ""}` : before.join("")}
      <b className="font-semibold text-gc-ink">{chars.slice(start, end).join("")}</b>
      {chars.slice(end).join("")}
    </span>
  );
}

export function Empty({ text, children }: { text: string; children?: ReactNode }) {
  return (
    <div className="grid flex-1 place-content-center justify-items-center gap-3 text-center text-[13.5px] text-gc-ink-2">
      <p>{text}</p>
      {children}
    </div>
  );
}
