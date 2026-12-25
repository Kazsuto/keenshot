import { useRef, useState, type ReactNode, type RefObject } from "react";
import { call, type Gif, type Movie, type ProjectView, type VideoQuality } from "../commands";
import { weight } from "../files";
import { useOn } from "../hooks";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { Choice, GIF_FPS, Seg } from "./Preferences";
import { action as button, Numeric, primary } from "./ProjectFields";
import { stamp } from "./projectTime";

/** The care given to the colors of a GIF, for each quality of a video. */
const CARE: Record<VideoQuality, number> = { high: 90, medium: 60, low: 30 };

/** Those that change something for a film of `most`, and the one chosen, which can come from the profile of another film. */
const upTo = (all: number[], most: number, chosen: number | null) => all.filter(one => one <= most || one === chosen);

function Settings({ view, gif, movie, animation, onMovie, onGif }: {
  view: ProjectView; gif: boolean; movie: Movie; animation: Gif; onMovie: (movie: Movie) => void; onGif: (gif: Gif) => void;
}) {
  const [width, height] = view.edit.film;
  const row = "flex min-h-8 items-center justify-between gap-3";
  const qualities: [VideoQuality, string][] = [["high", t("retouch.high")], ["medium", t("retouch.medium")], ["low", t("retouch.low")]];
  if (gif) {
    const set = (change: Partial<Gif>) => onGif({ ...animation, ...change });
    const widths = [...new Set([0, animation.width, ...upTo([1200, 800, 640, 480], width - 1, animation.width)])].sort((a, b) => (b || Infinity) - (a || Infinity));
    const { quality } = animation;
    return <>
      <div className={row}>{t("prefs.gifWidth")}
        <Choice label={t("prefs.gifWidth")} options={widths.map(one => [one, one ? `${one} px` : t("project.asFilm")])} value={animation.width} onChange={width => set({ width })} />
      </div>
      <div className={row}>{t("retouch.quality")}
        <Seg label={t("retouch.quality")} options={qualities} value={quality >= 80 ? "high" : quality >= 50 ? "medium" : "low"} onChange={one => set({ quality: CARE[one] })} />
      </div>
      <div className={row}>{t("prefs.gifFps")}
        <Choice label={t("prefs.gifFps")} options={[...new Set([...GIF_FPS, animation.fps])].map(one => [one, String(one)])} value={animation.fps} onChange={fps => set({ fps })} />
      </div>
      <label className={row} title={t("prefs.gifOptimizeHint")}>{t("prefs.gifOptimize")}
        <input type="checkbox" checked={animation.optimize} onChange={event => set({ optimize: event.target.checked })} />
      </label>
    </>;
  }
  const set = (change: Partial<Movie>) => onMovie({ ...movie, ...change });
  const { size, rate } = movie;
  const lines = upTo([2160, 1080, 720], Math.min(width, height), typeof size === "object" && "lines" in size ? size.lines : null);
  const sizes: [Movie["size"], string][] = [
    ["source", t("project.asFilm")],
    ...lines.map((lines): [Movie["size"], string] => [{ lines }, lines === 2160 ? "4K" : `${lines}p`]),
    ...[75, 50, 25].map((percent): [Movie["size"], string] => [{ percent }, `${percent} %`]),
  ];
  return <>
    <div className={row}>{t("retouch.size")}
      <Choice label={t("retouch.size")} options={sizes.map(([one, text]) => [JSON.stringify(one), text])} value={JSON.stringify(size)} onChange={one => set({ size: JSON.parse(one) })} />
    </div>
    <div className={row}>{t("retouch.quality")}
      <Seg label={t("retouch.quality")} options={qualities} value={"quality" in rate ? rate.quality : null} onChange={quality => set({ rate: { quality } })} />
    </div>
    <div className={row}>{t("prefs.gifFps")}
      <Choice label={t("prefs.gifFps")} options={[[0, `${t("project.asFilm")} (${view.fps})`], ...upTo([60, 30, 24, 15], view.fps - 1, movie.fps).map((fps): [number, string] => [fps, String(fps)])]}
        value={movie.fps ?? 0} onChange={fps => set({ fps: fps || null })} />
    </div>
    <Numeric label={t("project.exportRate")} min={0.1} max={100} step={0.1} value={Math.round(view.kbps / 100) / 10} commit={rate => set({ rate: { kbps: Math.round(rate * 1000) } })} />
    {/* It keeps its room: what is typed applies as the user presses a button below, which must not move away. */}
    <p className={"text-gc-ink-2" + ("kbps" in rate ? "" : " invisible")}>{t("project.exportRateHint")}</p>
  </>;
}

/** Exports a new copy, with its progress. The project stays open unless the user chose otherwise. */
export function ProjectExport({ view, poster, running, onView, onSetting, onClose, onLeave }: {
  view: ProjectView; poster: ReactNode; running: RefObject<boolean>;
  /** A setting is on its way to the project. */
  onSetting: (on: boolean) => void;
  onView: (view: ProjectView) => void; onClose: () => void;
  /** The export succeeded and the user wants the window closed: its usual question about the draft follows. */
  onLeave: () => void;
}) {
  const [gif, setGif] = useState(appSettings().videoAction === "gif");
  const [close, setClose] = useState(appSettings().videoClose);
  const [percent, setPercent] = useState<number>();
  const [stage, setStage] = useState<"choose" | "running" | "done" | "cancelled" | "failed">("choose");
  const [unseen, setUnseen] = useState(false);
  useOn("project:export", setPercent);
  /** The settings chosen that the project does not have yet. They go one after the other, so that the last one stays. */
  const [chosen, setChosen] = useState<{ movie?: Movie; gif?: Gif }>({});
  const [refused, setRefused] = useState(false);
  const sent = useRef({ last: Promise.resolve(true), waiting: 0 });
  const choose = (change: { movie: Movie } | { gif: Gif }) => {
    setChosen(before => ({ ...before, ...change }));
    setRefused(false);
    setStage("choose");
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
  const cancel = () => void call("project_document", { action: "cancelExport" });
  const go = async () => {
    running.current = true;
    setPercent(undefined);
    setStage("running");
    setUnseen(false);
    // Never with other settings than those on screen.
    if (!(await sent.current.last)) {
      running.current = false;
      return setStage("choose");
    }
    try {
      const next = await call("project_document", { action: { export: { gif, close } } });
      running.current = false;
      if (next) onView(next);
      setStage("done");
      if (close) onLeave();
    } catch (error) {
      running.current = false;
      if (error !== "cancelled") console.error(error);
      setStage(error === "cancelled" ? "cancelled" : "failed");
    }
  };
  const { size, bytes } = gif ? view.gif : view.mp4;
  const busy = stage === "running";
  return <div className="grid gap-3">
    <h2 id="export-project" className="text-base font-semibold">{t("project.exportTitle")}</h2>
    {view.undrawn && <p role="status">{t("project.undrawn")}</p>}
    <div className="grid grid-cols-2 gap-5">
      <div className="grid content-start gap-2">
        <div className="flex h-44 items-center justify-center rounded-lg bg-black">{poster}</div>
        <p className="text-lg font-semibold tabular-nums"><span className="sr-only">{t("retouch.estimate")} </span>≈ {weight(bytes)}</p>
        <p className="tabular-nums text-gc-ink-2">{stamp(view.edit.duration)} · {size.join(" × ")}{gif && " · " + t("retouch.gifNoSound")}</p>
        <p className="text-gc-ink-2">{t("project.exportHint")}</p>
      </div>
      <fieldset disabled={busy} className="grid min-w-0 content-start gap-2 disabled:opacity-60">
        <div><Seg label={t("retouch.format")} options={[["mp4", "MP4"], ["gif", "GIF"]]} value={gif ? "gif" : "mp4"} disabled={busy}
          onChange={format => { setGif(format === "gif"); setStage("choose"); }} /></div>
        <Settings view={view} gif={gif} movie={chosen.movie ?? view.mp4.set} animation={chosen.gif ?? view.gif.set} onMovie={movie => choose({ movie })} onGif={gif => choose({ gif })} />
        {refused && <p role="alert" className="text-gc-record">{t("project.exportUnset")}</p>}
        <label className="flex items-center gap-2 border-t border-gc-line pt-3"><input type="checkbox" checked={close ?? false} onChange={e => setClose(e.target.checked)} />{t("editor.closeAfter")}</label>
      </fieldset>
    </div>
    {busy && <div className="flex items-center gap-3">
      <progress className="min-w-0 flex-1 accent-(--gc-primary)" max={100} value={percent} aria-label={t("project.exportRunning")} />
      <span className="w-[4ch] text-right tabular-nums">{percent === undefined ? "…" : percent + "%"}</span>
    </div>}
    <div aria-live="polite">
      {stage === "failed" && <p className="text-gc-record">{t("project.exportFailed")}</p>}
      {stage === "cancelled" && <p>{t("project.exportCancelled")}</p>}
      {stage === "done" && <p>{t("project.exported")} <code className="block select-text break-all text-gc-ink-2">{view.exported}</code></p>}
      {stage === "done" && unseen && <p className="text-gc-record">{t("project.revealFailed")}</p>}
    </div>
    <div className="flex justify-end gap-2">
      {stage === "done" && <button className={button} onClick={() => call("project_document", { action: "reveal" }).then(() => setUnseen(false), error => { console.error(error); setUnseen(true); })}>{t("menu.reveal")}</button>}
      <button className={button} onClick={busy ? cancel : onClose}>{t(busy ? "project.cancel" : "window.close")}</button>
      <button className={primary} disabled={busy} onClick={go}>{t("project.export")}</button>
    </div>
  </div>;
}
