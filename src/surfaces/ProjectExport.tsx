import { useEffect, useRef, useState, type ReactNode, type Ref } from "react";
import { flushSync } from "react-dom";
import { call, type Gif, type Movie, type ProjectView, type VideoQuality } from "../commands";
import { icons } from "../components/icon";
import { weight } from "../files";
import { useOn } from "../hooks";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { Choice, GIF_FPS, gifCare, Seg } from "./Preferences";
import { action as button, Numeric, primary } from "./ProjectFields";
import { stamp } from "./projectTime";

/** The care given to the colors of a GIF, for each quality of a video. */
const CARE: Record<VideoQuality, number> = { high: 90, medium: 60, low: 30 };

/** Those that change something for a film of `most`, and the one chosen, which can come from the profile of another film. */
const upTo = (all: number[], most: number, chosen: number | null) => all.filter(one => one <= most || one === chosen);

const sizeName = (size: Movie["size"]) => size === "source" ? t("project.asFilm") : "percent" in size ? `${size.percent} %` : size.lines === 2160 ? "4K" : `${size.lines}p`;

function Settings({ view, known, gif, movie, animation, onMovie, onGif }: {
  view: ProjectView; known: boolean; gif: boolean; movie: Movie; animation: Gif; onMovie: (movie: Movie) => void; onGif: (gif: Gif) => void;
}) {
  const [width, height] = view.edit.film;
  const row = "flex min-h-8 items-center justify-between gap-3";
  const qualities: [VideoQuality, string][] = [["high", t("retouch.high")], ["medium", t("retouch.medium")], ["low", t("retouch.low")]];
  if (gif) {
    const set = (change: Partial<Gif>) => onGif({ ...animation, ...change });
    const widths = [...new Set([0, animation.width, ...upTo([1200, 800, 640, 480], width - 1, animation.width)])].sort((a, b) => (b || Infinity) - (a || Infinity));
    return <>
      <div className={row}>{t("prefs.gifWidth")}
        <Choice label={t("prefs.gifWidth")} options={widths.map(one => [one, one ? `${one} px` : t("project.asFilm")])} value={animation.width} onChange={width => set({ width })} />
      </div>
      <div className={row}>{t("retouch.quality")}
        <Seg label={t("retouch.quality")} options={qualities} value={gifCare(animation.quality)} onChange={one => set({ quality: CARE[one] })} />
      </div>
      <div className={row}>{t("prefs.gifFps")}
        <Choice label={t("prefs.gifFps")} options={[...new Set([...upTo(GIF_FPS, view.fps, animation.fps), animation.fps])].map(one => [one, String(one)])} value={animation.fps} onChange={fps => set({ fps })} />
      </div>
      <label className={row} title={t("prefs.gifOptimizeHint")}>{t("prefs.gifOptimize")}
        <input type="checkbox" checked={animation.optimize} onChange={event => set({ optimize: event.target.checked })} />
      </label>
    </>;
  }
  const set = (change: Partial<Movie>) => onMovie({ ...movie, ...change });
  const { size, rate } = movie;
  const lines = upTo([2160, 1080, 720], Math.min(width, height), typeof size === "object" && "lines" in size ? size.lines : null);
  const sizes: Movie["size"][] = ["source", ...lines.map(lines => ({ lines })), ...[75, 50, 25].map(percent => ({ percent }))];
  const typed = "kbps" in rate;
  return <>
    <div className={row}>{t("retouch.size")}
      <Choice label={t("retouch.size")} options={sizes.map(one => [JSON.stringify(one), sizeName(one)])} value={JSON.stringify(size)} onChange={one => set({ size: JSON.parse(one) })} />
    </div>
    <div className={row}>{t("retouch.quality")}
      <Seg label={t("retouch.quality")} options={qualities} value={"quality" in rate ? rate.quality : null} onChange={quality => set({ rate: { quality } })} />
    </div>
    <div className={row}>{t("prefs.gifFps")}
      <Choice label={t("prefs.gifFps")} options={[[0, `${t("project.asFilm")} (${view.fps})`], ...upTo([60, 30, 24, 15], view.fps - 1, movie.fps).map((fps): [number, string] => [fps, String(fps)])]}
        value={movie.fps ?? 0} onChange={fps => set({ fps: fps || null })} />
    </div>
    {/* What is typed would go when the advice comes. */}
    <Numeric label={t("project.exportRate")} min={0.1} max={100} step={0.1} disabled={!typed && !known} value={Math.max(1, Math.round(view.kbps / 100)) / 10} commit={rate => set({ rate: { kbps: Math.round(rate * 1000) } })} />
    {/* It keeps its room: what is typed applies as the user presses a button below, which must not move away. */}
    <p role="status" className={"text-gc-ink-2" + (view.instead && !typed ? " invisible" : "")}>{t(typed ? "project.exportRateHint" : !known ? "project.exportRateRunning" : view.advised ? "project.exportRateAuto" : "project.exportRateMost")}</p>
  </>;
}

/** What an export is asked for. `close`: the window closes once it succeeds, null as long as nobody chose. */
export type Wanted = { gif: boolean; close: boolean | null };

/** How the last export of a window goes. `outdated`: the project changed while it ran. `leave`: the window can close. */
export type Exported = { state: "running" | "cancelled" | "protected" | "changed" | "noted" | "refused" | "failed" } | { state: "done"; path: string; outdated: boolean; leave: boolean };

function Progress() {
  const [[percent, again], setDone] = useState<[number?, boolean?]>([]);
  useOn("project:export", setDone);
  return <>
    <span className="min-w-0 truncate">{t(again ? "project.exportAgain" : "project.exportRunning")}</span>
    <progress className="h-2 min-w-16 flex-1 overflow-hidden rounded-full [&::-webkit-progress-bar]:bg-gc-fill-h [&::-webkit-progress-value]:bg-gc-primary" max={100} value={percent} aria-label={t("project.exportRunning")} />
    <span className="w-[4ch] text-right tabular-nums">{percent === undefined ? "…" : percent + "%"}</span>
  </>;
}

const ENDED = { cancelled: "project.exportCancelled", protected: "project.exportProtected", changed: "project.guideChanged", noted: "project.noteChanged", refused: "project.exportUnwritten", failed: "project.exportFailed" } as const;

/** Follows an export beside the film, which can change meanwhile. */
export function ExportStatus({ ref, export: { state, ...made }, onChoose, onDismiss }: {
  ref: Ref<HTMLDivElement>; export: Exported & { path?: string; outdated?: boolean }; onChoose: () => void; onDismiss: () => void;
}) {
  const [unseen, setUnseen] = useState(false);
  const running = state === "running";
  const reveal = () => call("project_document", { action: "reveal" }).then(() => setUnseen(false), error => { console.error(error); setUnseen(true); });
  return <div ref={ref} tabIndex={-1} role="group" aria-label={t("project.exportTitle")} className="flex min-w-0 flex-1 items-center gap-3 outline-none">
    {running && <Progress />}
    <p role="status" className={"min-w-0 " + (running ? "sr-only" : "flex-1") + (state === "done" && !unseen || state === "cancelled" ? "" : " text-gc-record")}>
      {state === "done" ? unseen ? t("project.revealFailed") : <>
        {t("project.exported")} <code className="select-text break-all text-gc-ink-2" title={made.path}>{made.path?.split(/[\\/]/).pop()}</code>
        {made.outdated && <span className="block text-gc-ink-2">{t("project.exportOutdated")}</span>}
      </> : !running && t(ENDED[state])}
    </p>
    {state === "done" && <button className={button + " shrink-0"} onClick={reveal}>{t("menu.reveal")}</button>}
    {state === "refused" && <button className={button + " shrink-0"} onClick={onChoose}>{t("project.exportOther")}</button>}
    {/* Two buttons for React: a click on the first as the export ends must not dismiss what became of it. */}
    {running ? <button key="cancel" className={button + " shrink-0"} onClick={() => call("project_document", { action: "cancelExport" })}>{t("project.cancel")}</button>
      : <button key="dismiss" className={button + " shrink-0"} aria-label={t("project.exportDismiss")} title={t("project.exportDismiss")} onClick={onDismiss}>{icons.quit}</button>}
  </div>;
}

/** Chooses how the film is exported. The export itself goes on without this dialog. */
export function ProjectExport({ view, poster, wanted, onWanted, onView, onSetting, onClose, onExport }: {
  view: ProjectView; poster: ReactNode;
  /** What was asked for last in this window. */
  wanted?: Wanted; onWanted: (wanted: Wanted) => void;
  /** A setting is on its way to the project. */
  onSetting: (on: boolean) => void;
  onView: (view: ProjectView) => void; onClose: () => void; onExport: (wanted: Wanted) => void;
}) {
  const asked = wanted ?? { gif: appSettings().videoAction === "gif", close: appSettings().videoClose };
  const { gif, close } = asked;
  const setGif = (gif: boolean) => onWanted({ ...asked, gif });
  /** The settings chosen that the project does not have yet. They go one after the other, so that the last one stays. */
  const [chosen, setChosen] = useState<{ movie?: Movie; gif?: Gif }>({});
  const [refused, setRefused] = useState(false);
  const sent = useRef({ last: Promise.resolve(true), waiting: 0 });
  const choose = (change: { movie: Movie } | { gif: Gif }) => {
    setChosen(before => ({ ...before, ...change }));
    setRefused(false);
    onSetting(true);
    const queue = sent.current;
    queue.waiting++;
    queue.last = queue.last.then(() => call("project_document", { action: { edit: { preview: view.preview!, change } } })).then(next => {
      if (next) onView(next);
      return true;
    }, error => {
      console.error(error);
      setRefused(true);
      return false;
    }).finally(() => {
      if (--queue.waiting) return;
      queue.last = Promise.resolve(true);
      setChosen({});
      onSetting(false);
    });
  };
  const pending = !!(chosen.movie || chosen.gif);
  /** This PC could not be asked about the MP4: the most it can weigh is shown. */
  const [unasked, setUnasked] = useState(false);
  const asking = useRef(false);
  useEffect(() => {
    if (gif || pending || view.checked) return;
    let active = true;
    asking.current = true;
    setUnasked(false);
    call("project_document", { action: { checkExport: { preview: view.preview! } } }).then(next => { if (active && next) onView(next); }, error => {
      if (!active) return;
      console.error(error);
      setUnasked(true);
    }).finally(() => { if (active) asking.current = false; });
    return () => { active = false; };
  }, [gif, pending, view]);
  const open = useRef(false);
  useEffect(() => {
    open.current = true;
    return () => {
      open.current = false;
      // The film can play again at once.
      if (asking.current) void call("project_document", { action: "cancelSearch" });
    };
  }, []);
  const known = view.checked || unasked;
  const refusal = !gif && !pending && view.instead;
  const settings = useRef<HTMLFieldSetElement>(null);
  /** Never on the button that exports: a key held on the choice would press it. */
  const choice = (choose: () => void) => {
    flushSync(choose);
    settings.current?.querySelector<HTMLElement>("[aria-checked=true]")?.focus();
  };
  const [going, setGoing] = useState(false);
  const go = async () => {
    setGoing(true);
    // Never with other settings than those on screen.
    const kept = await sent.current.last;
    if (!open.current) return;
    setGoing(false);
    if (kept) onExport(asked);
  };
  const { size, bytes } = gif ? view.gif : view.mp4;
  return <div className="grid gap-3">
    <h2 id="export-project" className="text-base font-semibold">{t("project.exportTitle")}</h2>
    {view.undrawn && <p role="status">{t("project.undrawn")}</p>}
    <div className="grid grid-cols-2 gap-5">
      <div className="grid content-start gap-2">
        <div className="flex h-44 items-center justify-center rounded-lg bg-black">{poster}</div>
        {refusal ? <div role="alert" className="grid gap-2">
          <p>{t("project.exportRefused").replace("{size}", size.join(" × ")).replace("{fps}", String(Math.min(view.mp4.set.fps ?? view.fps, view.fps)))}</p>
          <div className="flex flex-wrap gap-2">
            {refusal.map(movie => <button key={JSON.stringify(movie)} className={button} onClick={() => choice(() => choose({ movie }))}>
              {[JSON.stringify(movie.size) !== JSON.stringify(view.mp4.set.size) && sizeName(movie.size), movie.fps !== view.mp4.set.fps && t("project.exportFps").replace("{n}", String(movie.fps))].filter(Boolean).join(" · ")}
            </button>)}
            <button className={button} onClick={() => choice(() => setGif(true))}>GIF</button>
          </div>
        </div> : <>
          <p className="text-lg font-semibold tabular-nums"><span className="sr-only">{t("retouch.estimate")} </span>{gif || known ? `≈ ${weight(bytes)}` : "…"}</p>
          <p className="tabular-nums text-gc-ink-2">{stamp(view.edit.duration)} · {size.join(" × ")}{gif && " · " + t("retouch.gifNoSound")}</p>
          <p className="text-gc-ink-2">{t("project.exportHint")}</p>
        </>}
      </div>
      <fieldset ref={settings} disabled={going} className="grid min-w-0 content-start gap-2 disabled:opacity-60">
        <div><Seg label={t("retouch.format")} options={[["mp4", "MP4"], ["gif", "GIF"]]} value={gif ? "gif" : "mp4"} disabled={going}
          onChange={format => setGif(format === "gif")} /></div>
        <Settings view={view} known={known && !pending} gif={gif} movie={chosen.movie ?? view.mp4.set} animation={chosen.gif ?? view.gif.set} onMovie={movie => choose({ movie })} onGif={gif => choose({ gif })} />
        {refused && <p role="alert" className="text-gc-record">{t("project.exportUnset")}</p>}
        <label className="flex items-center gap-2 border-t border-gc-line pt-3"><input type="checkbox" checked={close ?? false} onChange={e => onWanted({ ...asked, close: e.target.checked })} />{t("editor.closeAfter")}</label>
      </fieldset>
    </div>
    <div className="flex justify-end gap-2">
      <button className={button} onClick={onClose}>{t("window.close")}</button>
      <button className={primary} disabled={going || !!refusal} onClick={go}>{t("project.export")}</button>
    </div>
  </div>;
}
