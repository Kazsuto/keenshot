import { getCurrentWindow } from "@tauri-apps/api/window";
import { type KeyboardEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type HistoryAction, type HistoryView, type Kind, call, fileUrl, on } from "../commands";
import { Glass } from "../components/Glass";
import { age, weight } from "../files";
import { type Key, t } from "../i18n";
import { clock } from "./RecordBar";

const FILTERS = [
  ["all", "history.all"],
  ["image", "history.images"],
  ["video", "history.videos"],
  ["gif", "history.gifs"],
] as const satisfies ["all" | Kind, Key][];

/** The history band, at the top of the screen: the captures it keeps, newest on the left. It stays open
 * while captures are restored, and closes on Escape or its close button. */
export function History() {
  const [view, setView] = useState<HistoryView>();
  const [filter, setFilter] = useState<"all" | Kind>("all");
  const [selected, setSelected] = useState<number>();
  const root = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const load = () => call("history_list").then(setView).catch(console.error);
    load();
    const off = on("history:changed", load);
    root.current!.focus();
    return () => void off.then((stop) => stop());
  }, []);

  const shown = view?.entries.filter((entry) => filter === "all" || entry.kind === filter) ?? [];
  const current = shown.find((entry) => entry.id === selected) ?? shown[0];
  useEffect(() => {
    strip.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [current?.id]);

  const act = (action: HistoryAction, id = current?.id) => id !== undefined && call("history_do", { action, id }).catch(console.error);
  const close = () => getCurrentWindow().close();

  const onKey = (event: KeyboardEvent) => {
    const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (step && current) {
      const next = shown[shown.indexOf(current) + step];
      if (next) setSelected(next.id);
    } else if (event.key === "Escape") close();
    else if (event.key === "Enter") act("restore");
    else if (event.key === " ") act("preview");
    else if (event.key === "Delete" || event.key === "Backspace") act("delete");
    else if (event.ctrlKey && event.key.toLowerCase() === "c") act("copy");
    else return;
    event.preventDefault();
  };

  const total = view?.entries.reduce((sum, entry) => sum + entry.bytes, 0) ?? 0;

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="h-full rounded-[18px]">
        <div ref={root} tabIndex={-1} onKeyDown={onKey} className="flex h-full flex-col gap-3 p-3.5 outline-none">
          <header className="relative flex items-center justify-center">
            <div role="radiogroup" aria-label={t("history.title")} className="inline-flex gap-0.5 rounded-[11px] bg-gc-fill p-[3px]">
              {FILTERS.map(([value, key]) => (
                <button
                  key={value}
                  role="radio"
                  aria-checked={filter === value}
                  onClick={() => setFilter(value)}
                  className={`h-[26px] rounded-lg px-[11px] text-[12.5px] font-semibold ${filter === value ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "text-gc-ink-2 hover:bg-gc-fill-h"}`}
                >
                  {t(key)}
                </button>
              ))}
            </div>
            <div className="absolute right-0 flex items-center gap-2">
              {view?.enabled && view.entries.length > 0 && (
                <span className="text-[12px] text-gc-muted tabular-nums">
                  {t("history.count").replace("{n}", String(view.entries.length))} · {weight(total)}
                </span>
              )}
              <button
                aria-label={t("window.close")}
                title={`${t("window.close")} · ${t("key.escape")}`}
                onClick={close}
                className="grid size-7 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"
              >
                <svg width="10" height="10" viewBox="0 0 10 10" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round">
                  <path d="M1 1l8 8M9 1l-8 8" />
                </svg>
              </button>
            </div>
          </header>

          {view && !view.enabled ? (
            <Empty text={t("history.off")}>
              <button onClick={() => call("preferences_open")} className="h-7 rounded-lg bg-gc-fill px-3 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h">
                {t("history.openPreferences")}
              </button>
            </Empty>
          ) : view && shown.length === 0 ? (
            <Empty text={t("history.empty")} />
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
                    {entry.kind === "video" ? (
                      <video
                        src={fileUrl(view!.folder, `${entry.id}.mp4`)}
                        preload="metadata"
                        muted
                        className={`aspect-[1.5] w-[118px] rounded-[9px] bg-[#1b1c24] object-cover ${chosen ? "shadow-[0_0_0_2px_var(--gc-primary-h),0_0_0_5px_var(--gc-glow)]" : "shadow-[0_0_0_1px_var(--gc-line)]"}`}
                      />
                    ) : (
                      <img
                        src={fileUrl(view!.folder, `${entry.id}.${entry.kind === "gif" ? "gif" : "png"}`)}
                        alt=""
                        loading="lazy"
                        decoding="async"
                        draggable={false}
                        className={`aspect-[1.5] w-[118px] rounded-[9px] bg-gc-fill object-cover ${chosen ? "shadow-[0_0_0_2px_var(--gc-primary-h),0_0_0_5px_var(--gc-glow)]" : "shadow-[0_0_0_1px_var(--gc-line)]"}`}
                      />
                    )}
                    {entry.kind !== "image" && (
                      <em className="pointer-events-none absolute inset-x-1.5 bottom-1 flex justify-between font-mono text-[10px] text-white not-italic [text-shadow:0_1px_2px_rgba(0,0,0,.6)]">
                        <span>{entry.kind === "gif" ? "GIF" : t("library.video")}</span>
                        {entry.durationMs != null && <span>{clock(entry.durationMs)}</span>}
                      </em>
                    )}
                    </span>
                    {chosen ? (
                      <button
                        onClick={() => act("restore", entry.id)}
                        className="h-[22px] rounded-md bg-gc-primary px-2 text-[11px] font-semibold text-white hover:bg-[var(--gc-primary-h)]"
                      >
                        {t("history.restore")} ↵
                      </button>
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

function Empty({ text, children }: { text: string; children?: ReactNode }) {
  return (
    <div className="grid flex-1 place-content-center justify-items-center gap-3 text-center text-[13.5px] text-gc-ink-2">
      <p>{text}</p>
      {children}
    </div>
  );
}
