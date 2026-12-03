import { getCurrentWindow } from "@tauri-apps/api/window";
import { type KeyboardEvent, type PointerEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type Format, type Kind, type LibraryAction, type LibraryFile, type Listing, call, fileUrl, libraryImage } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { age, decode, weight, when } from "../files";
import { type Key, locale, t } from "../i18n";

type Filter = "all" | Kind;
type Sort = "new" | "old" | "name" | "size";
type Layout = "grid" | "list";

const FILTERS = [
  ["all", "history.all", icons.folder],
  ["image", "history.images", icons.image],
  ["video", "history.videos", icons.record],
  ["gif", "history.gifs", icons.gif],
] as const satisfies [Filter, Key, ReactNode][];
const SORTS = [
  ["new", "library.newest"],
  ["old", "library.oldest"],
  ["name", "library.name"],
  ["size", "library.size"],
] as const satisfies [Sort, Key][];
const FORMATS: [Format, string, string][] = [
  ["png", "PNG", "png"],
  ["jpeg", "JPEG", "jpg"],
  ["webp", "WebP", "webp"],
  ["avif", "AVIF", "avif"],
];
/** How long a button says what it did. */
const DONE_MS = 1600;
/** A press becomes a drag once the pointer has moved this far, in CSS pixels. */
const DRAG_START = 5;
const STORE = "keenshot.library";

const byName = new Intl.Collator(locale, { numeric: true }).compare;
const order: Record<Sort, (a: LibraryFile, b: LibraryFile) => number> = {
  new: (a, b) => b.created - a.created,
  old: (a, b) => a.created - b.created,
  name: (a, b) => byName(a.name, b.name),
  size: (a, b) => b.bytes - a.bytes,
};

const button = "flex h-7 items-center gap-2 rounded-lg bg-gc-fill px-2.5 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h";

/** The library: every capture at the top of the captures folder, filtered, sorted, in a grid or a list, with
 * the detail and the actions of the one chosen. A file drags out as a thumbnail does; deleting sends it to the
 * recycle bin. */
export function Library() {
  const saved: { layout?: Layout; sort?: Sort } = JSON.parse(localStorage.getItem(STORE) ?? "{}");
  const [listing, setListing] = useState<Listing>();
  const [filter, setFilter] = useState<Filter>("all");
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<Sort>(saved.sort ?? "new");
  const [layout, setLayout] = useState<Layout>(saved.layout ?? "grid");
  const [selected, setSelected] = useState<string>();
  const [preview, setPreview] = useState(false);
  const [done, setDone] = useState<string>();
  const [error, setError] = useState(false);
  const files = useRef<HTMLDivElement>(null);
  const press = useRef<{ x: number; y: number; name: string }>(undefined);

  const load = () => call("library_list").then(setListing).catch(console.error);
  useEffect(() => {
    load();
    // The folder changes behind the library's back: read it again whenever the window comes forward.
    const off = getCurrentWindow().onFocusChanged(({ payload }) => payload && load());
    return () => void off.then((stop) => stop());
  }, []);
  useEffect(() => localStorage.setItem(STORE, JSON.stringify({ layout, sort })), [layout, sort]);
  useEffect(() => {
    if (!done) return;
    const timer = setTimeout(() => setDone(undefined), DONE_MS);
    return () => clearTimeout(timer);
  }, [done]);

  const all = listing?.files ?? [];
  const count = (kind: Filter) => all.filter((file) => kind === "all" || file.kind === kind).length;
  const needle = query.trim().toLocaleLowerCase(locale);
  const shown = all
    .filter((file) => (filter === "all" || file.kind === filter) && file.name.toLocaleLowerCase(locale).includes(needle))
    .sort(order[sort]);
  const current = shown.find((file) => file.name === selected) ?? shown[0];
  const url = (name: string) => fileUrl(listing!.folder, name);
  useEffect(() => {
    files.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest" });
    setError(false);
  }, [current?.name]);

  const act = (action: LibraryAction, name = current?.name) =>
    name !== undefined &&
    call("library_do", { action, name })
      .then(() => void (action === "trash" && load()))
      .catch((reason) => {
        console.error(reason);
        setError(true);
      });
  const copy = async () => {
    if (!current || current.kind === "video") return;
    await libraryImage("copy", current.name, await decode(url(current.name)));
    setDone(t("thumb.copied"));
  };
  const convert = async (format: Format) => {
    if (!current) return;
    const made = await libraryImage("convert", current.name, await decode(url(current.name)), format);
    setDone(t("library.converted").replace("{name}", made ?? ""));
    load();
  };
  const run = (work: () => Promise<unknown>) => () =>
    work().catch((reason) => {
      console.error(reason);
      setError(true);
    });

  const onKey = (event: KeyboardEvent) => {
    if ((event.target as Element).matches("input, select")) return;
    const columns = layout === "grid" && files.current ? getComputedStyle(files.current).gridTemplateColumns.split(" ").length : 1;
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -columns, ArrowDown: columns }[event.key];
    if (step && current) {
      const next = shown[Math.min(Math.max(shown.indexOf(current) + step, 0), shown.length - 1)];
      setSelected(next.name);
    } else if (event.key === " ") setPreview(!preview);
    else if (event.key === "Escape") setPreview(false);
    else if (event.key === "Enter") act("annotate");
    else if (event.key === "Delete" || event.key === "Backspace") act("trash");
    else if (event.ctrlKey && event.key.toLowerCase() === "c") run(copy)();
    else return;
    event.preventDefault();
  };

  // A press on a file that moves becomes a drag of that file out of KeenShot; it returns on release.
  const onDown = (event: PointerEvent, name: string) => {
    if (event.button === 0) press.current = { x: event.clientX, y: event.clientY, name };
  };
  const onMove = (event: PointerEvent) => {
    const from = press.current;
    if (!from || Math.hypot(event.clientX - from.x, event.clientY - from.y) < DRAG_START) return;
    press.current = undefined;
    act("drag", from.name);
  };

  const navButton = (selected: boolean) =>
    `flex h-[30px] items-center gap-[9px] rounded-lg px-[9px] text-left text-[13.5px] whitespace-nowrap ${selected ? "bg-gc-fill-h font-semibold text-gc-ink" : "font-medium text-gc-ink-2 hover:bg-gc-fill"}`;

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="thick" className="h-full rounded-2xl">
        <div className="flex h-full flex-col" onKeyDown={onKey} onPointerUp={() => (press.current = undefined)}>
          <header data-tauri-drag-region className="flex items-center gap-2 border-b border-gc-line px-[11px] py-[9px]">
            <h1 data-tauri-drag-region className="flex-1 pl-2 text-[20px] leading-[26px] font-semibold tracking-[-0.01em]">
              {t("library.title")}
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

          <div className="grid min-h-0 flex-1 grid-cols-[172px_minmax(0,1fr)_240px]">
            <nav className="grid content-start gap-0.5 border-r border-gc-line px-2 py-3">
              {FILTERS.map(([value, key, icon]) => (
                <button key={value} aria-pressed={filter === value} onClick={() => setFilter(value)} className={navButton(filter === value)}>
                  {icon}
                  {t(key)}
                  <span className="ml-auto text-[12px] text-gc-muted tabular-nums">{count(value)}</span>
                </button>
              ))}
              <hr className="mx-[9px] my-1.5 h-px border-0 bg-gc-line" />
              <button onClick={() => call("history_open")} className={navButton(false)}>
                {icons.clock}
                {t("history.title")}
              </button>
              <hr className="mx-[9px] my-1.5 h-px border-0 bg-gc-line" />
              <button onClick={() => call("preferences_open")} className={navButton(false)}>
                {icons.preferences}
                {t("preferences.title")}
              </button>
            </nav>

            <main className="relative flex min-w-0 flex-col gap-3 px-3.5 py-3">
              <div className="flex items-center gap-2">
                <input
                  type="search"
                  value={query}
                  spellCheck={false}
                  placeholder={t("library.search")}
                  aria-label={t("library.search")}
                  onChange={(event) => setQuery(event.target.value)}
                  className="h-[30px] min-w-0 flex-1 rounded-lg bg-transparent px-2.5 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line-2)] outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
                />
                <select
                  aria-label={t("library.sort")}
                  value={sort}
                  onChange={(event) => setSort(event.target.value as Sort)}
                  className="h-[30px] rounded-lg bg-gc-fill px-2.5 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] outline-none hover:bg-gc-fill-h"
                >
                  {SORTS.map(([value, key]) => (
                    <option key={value} value={value} className="bg-gc-bg-2 text-gc-ink">
                      {t(key)}
                    </option>
                  ))}
                </select>
                <div role="radiogroup" aria-label={t("library.layout")} className="inline-flex gap-0.5 rounded-[11px] bg-gc-fill p-[3px]">
                  {(["grid", "list"] as const).map((value) => (
                    <button
                      key={value}
                      role="radio"
                      aria-checked={layout === value}
                      aria-label={t(`library.${value}`)}
                      title={t(`library.${value}`)}
                      onClick={() => setLayout(value)}
                      className={`grid h-[26px] w-8 place-items-center rounded-lg ${layout === value ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "text-gc-ink-2 hover:bg-gc-fill-h"}`}
                    >
                      {icons[value]}
                    </button>
                  ))}
                </div>
              </div>

              {listing && all.length === 0 ? (
                <div className="grid flex-1 place-content-center justify-items-center gap-3 text-center text-[13.5px] text-gc-ink-2">
                  <p>{t("library.empty")}</p>
                  <button
                    className={button}
                    onClick={run(async () => {
                      if ((await call("folder_pick"))?.usable) load();
                    })}
                  >
                    {icons.folder}
                    {t("library.otherFolder")}
                  </button>
                </div>
              ) : listing && shown.length === 0 ? (
                <p className="grid flex-1 place-content-center text-[13.5px] text-gc-muted">{t("library.noMatch")}</p>
              ) : (
                <div
                  ref={files}
                  role="listbox"
                  tabIndex={0}
                  aria-label={t("library.title")}
                  onPointerMove={onMove}
                  className={`min-h-0 flex-1 overflow-y-auto p-1 outline-none ${layout === "grid" ? "grid auto-rows-max grid-cols-[repeat(auto-fill,minmax(116px,1fr))] gap-x-3 gap-y-3.5" : "grid auto-rows-max gap-0.5"}`}
                >
                  {listing &&
                    shown.map((file) => {
                      const chosen = file.name === current?.name;
                      const pick = {
                        role: "option",
                        "aria-selected": chosen,
                        title: file.name,
                        onPointerDown: (event: PointerEvent) => {
                          setSelected(file.name);
                          onDown(event, file.name);
                        },
                        onDoubleClick: () => setPreview(true),
                      };
                      return layout === "grid" ? (
                        <figure key={file.name} {...pick} className="grid min-w-0 gap-[5px] text-[12px] leading-4 text-gc-muted">
                          <Tile file={file} url={url(file.name)} chosen={chosen} />
                          <figcaption className="truncate text-gc-ink-2">{file.name}</figcaption>
                          {age(file.created)}
                        </figure>
                      ) : (
                        <div
                          key={file.name}
                          {...pick}
                          className={`grid grid-cols-[44px_minmax(0,1fr)_auto_64px] items-center gap-3 rounded-lg px-2 py-1 text-[13px] ${chosen ? "bg-gc-fill-h" : "hover:bg-gc-fill"}`}
                        >
                          <Tile file={file} url={url(file.name)} chosen={false} />
                          <span className="truncate">{file.name}</span>
                          <span className="text-[12px] text-gc-muted">{age(file.created)}</span>
                          <span className="text-right text-[12px] text-gc-muted tabular-nums">{weight(file.bytes)}</span>
                        </div>
                      );
                    })}
                </div>
              )}

              {preview && current && (
                <div
                  role="dialog"
                  aria-label={current.name}
                  onClick={() => setPreview(false)}
                  className="absolute inset-0 grid place-items-center bg-[var(--gc-veil)] p-4 backdrop-blur-[6px]"
                >
                  {current.kind === "video" ? (
                    <video src={url(current.name)} controls autoPlay className="max-h-full max-w-full rounded-lg" onClick={(event) => event.stopPropagation()} />
                  ) : (
                    <img src={url(current.name)} alt={current.name} className="max-h-full max-w-full rounded-lg object-contain shadow-[var(--gc-sh-panel)]" />
                  )}
                </div>
              )}
            </main>

            <aside className="grid min-w-0 content-start gap-3 border-l border-gc-line p-3.5 text-[13px]">
              {current && listing && <Detail key={current.name} file={current} url={url(current.name)} />}
              {current && (
                <div className="grid gap-1.5">
                  {current.kind === "video" && (
                    <button className={button} onClick={() => act("annotate")}>
                      {icons.video}
                      {t("menu.retouch")}
                    </button>
                  )}
                  {current.kind !== "video" && (
                    <>
                      <button className={button} onClick={run(copy)}>
                        {icons.copy}
                        {t("thumb.copy")}
                      </button>
                      <button className={button} onClick={() => act("annotate")}>
                        {icons.annotate}
                        {t("library.edit")}
                      </button>
                      <button className={button} onClick={() => act("pin")}>
                        {icons.pin}
                        {t("library.pin")}
                      </button>
                      <label className={`${button} relative cursor-pointer`}>
                        {icons.swap}
                        {t("library.convert")}
                        <select
                          aria-label={t("library.convert")}
                          value=""
                          onChange={(event) => run(() => convert(event.target.value as Format))()}
                          className="absolute inset-0 cursor-pointer opacity-0"
                        >
                          <option value="" disabled />
                          {FORMATS.filter(([, , extension]) => !current.name.toLowerCase().endsWith(`.${extension}`)).map(([format, label]) => (
                            <option key={format} value={format} className="bg-gc-bg-2 text-gc-ink">
                              {label}
                            </option>
                          ))}
                        </select>
                      </label>
                    </>
                  )}
                  <button className={button} onClick={() => act("reveal")}>
                    {icons.folder}
                    {t("menu.reveal")}
                  </button>
                  <button className={`${button} text-gc-record`} onClick={() => act("trash")}>
                    {icons.trash}
                    {t("menu.trash")}
                  </button>
                  {done && (
                    <p role="status" className="text-[12.5px] break-all text-gc-primary-text">
                      {done}
                    </p>
                  )}
                  {error && (
                    <p role="alert" className="text-[12.5px] text-gc-record">
                      {t("library.failed")}
                    </p>
                  )}
                </div>
              )}
            </aside>
          </div>
        </div>
      </Glass>
    </div>
  );
}

/** A file's picture; a video shows as a dark tile with its kind. */
function Tile({ file, url, chosen }: { file: LibraryFile; url: string; chosen: boolean }) {
  const frame = `aspect-[1.5] w-full rounded-[9px] ${chosen ? "shadow-[0_0_0_2px_var(--gc-primary-h),0_0_0_5px_var(--gc-glow)]" : "shadow-[0_0_0_1px_var(--gc-line)]"}`;
  if (file.kind === "video")
    return (
      <span className={`${frame} flex items-end bg-[#1b1c24] p-1.5 font-mono text-[10px] text-white`}>{t("library.video")}</span>
    );
  return <img src={url} alt="" loading="lazy" decoding="async" draggable={false} className={`${frame} bg-gc-fill object-cover`} />;
}

/** The chosen file: its picture, name, size in pixels (read from the picture), weight and date. */
function Detail({ file, url }: { file: LibraryFile; url: string }) {
  const [size, setSize] = useState<string>();
  return (
    <>
      {file.kind === "video" ? (
        <Tile file={file} url={url} chosen={false} />
      ) : (
        <img
          src={url}
          alt=""
          draggable={false}
          onLoad={(event) => setSize(`${event.currentTarget.naturalWidth} × ${event.currentTarget.naturalHeight}`)}
          className="aspect-[1.5] w-full rounded-[9px] bg-gc-fill object-contain"
        />
      )}
      <b className="text-[12.5px] font-medium break-all">{file.name}</b>
      <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-gc-muted">
        <dt>{t("library.dimensions")}</dt>
        <dd className="m-0 text-right text-gc-ink tabular-nums">{size ?? "–"}</dd>
        <dt>{t("library.weight")}</dt>
        <dd className="m-0 text-right text-gc-ink tabular-nums">{weight(file.bytes)}</dd>
        <dt>{t("library.created")}</dt>
        <dd className="m-0 text-right text-gc-ink">{when(file.created)}</dd>
      </dl>
    </>
  );
}
