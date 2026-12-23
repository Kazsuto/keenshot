import { convertFileSrc } from "@tauri-apps/api/core";
import { type KeyboardEvent, type PointerEvent, useEffect, useRef, useState } from "react";
import { type RetouchInfo, type RetouchRequest, type VideoQuality, type VideoSound, call } from "../commands";
import { Glass } from "../components/Glass";
import { WindowButtons, icons } from "../components/icon";
import { clamp } from "../editor/annotations";
import { weight } from "../files";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { Choice, Range, Seg } from "./Preferences";
import { clock } from "./RecordBar";
import { ProjectDocument } from "./VideoProjects";
import { studio } from "../commands";

/** The shortest part a retouch keeps, in milliseconds. */
const SHORTEST = 100;
const SCALES = [1, 0.75, 0.5, 0.25];

const stamp = (ms: number) => clock(ms, true);

/** Opened by a `keenshot://` link, which any web page can open: replacing the original asks first. */
const linked = new URLSearchParams(location.search).has("link");

const plain = "grid size-7 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink";
const label = "text-[12px] font-semibold text-gc-muted";

/**
 * The video retouch: two handles keep a part of the video, which comes out lighter (quality, size, sound) or as a
 * GIF, with its weight estimated before it is made. The result replaces the video or goes next to it.
 */
export function Retouch() {
  if (studio && new URLSearchParams(location.search).has("project")) return <ProjectDocument />;
  return <QuickRetouch />;
}

function QuickRetouch() {
  const [info, setInfo] = useState<RetouchInfo>();
  const [unreadable, setUnreadable] = useState(false);
  const [range, setRange] = useState<[number, number]>([0, 0]);
  const [at, setAt] = useState(0);
  const [playing, setPlaying] = useState(false);
  const [noPreview, setNoPreview] = useState(false);
  const [gif, setGif] = useState(appSettings().videoAction === "gif");
  const [close, setClose] = useState(appSettings().videoClose);
  const [exported, setExported] = useState(false);
  const [quality, setQuality] = useState<VideoQuality>("high");
  const [scale, setScale] = useState(1);
  const [sound, setSound] = useState<VideoSound>("keep");
  const [volume, setVolume] = useState(100);
  const [estimate, setEstimate] = useState<number>();
  const [working, setWorking] = useState(false);
  const [failure, setFailure] = useState<string>();
  const video = useRef<HTMLVideoElement>(null);
  const track = useRef<HTMLDivElement>(null);

  useEffect(() => {
    call("retouch_info")
      .then((info) => {
        setInfo(info);
        setRange([0, info.durationMs]);
      })
      .catch((reason) => {
        console.error(reason);
        setUnreadable(true);
      });
  }, []);

  const [start, end] = range;
  const silent = !info?.sound || gif;
  const request: RetouchRequest = { startMs: start, endMs: end, scale, quality, sound: silent ? "off" : sound, volume: volume / 100, gif };
  useEffect(() => {
    if (!info) return;
    let live = true;
    setExported(false);
    call("retouch_estimate", { request }).then((bytes) => live && setEstimate(bytes), console.error);
    return () => void (live = false);
  }, [info, start, end, scale, quality, sound, volume, gif]);

  // The preview sounds as the result will.
  useEffect(() => {
    if (!video.current) return;
    video.current.muted = request.sound === "off";
    video.current.volume = Math.min(1, volume / 100);
  }, [request.sound, volume]);

  // While it plays, the playhead follows, and the part kept loops.
  useEffect(() => {
    if (!playing) return;
    let frame = 0;
    const follow = () => {
      const player = video.current!;
      const now = player.currentTime * 1000;
      if (now >= end) {
        player.pause();
        player.currentTime = start / 1000;
        setAt(start);
        setPlaying(false);
        return;
      }
      setAt(now);
      frame = requestAnimationFrame(follow);
    };
    frame = requestAnimationFrame(follow);
    return () => cancelAnimationFrame(frame);
  }, [playing, start, end]);

  const seek = (ms: number) => {
    setAt(ms);
    if (video.current) video.current.currentTime = ms / 1000;
  };
  const toggle = () => {
    const player = video.current;
    if (!player || noPreview) return;
    if (playing) {
      player.pause();
      setPlaying(false);
      return;
    }
    if (at < start || at >= end - 50) seek(start);
    player.play().then(() => setPlaying(true), console.error);
  };

  const duration = info?.durationMs ?? 0;
  const share = (ms: number) => `${duration ? (ms / duration) * 100 : 0}%`;
  const msAt = (clientX: number) => {
    const box = track.current!.getBoundingClientRect();
    return Math.round(clamp((clientX - box.left) / box.width, 0, 1) * duration);
  };
  const move = (side: 0 | 1, ms: number) => {
    const kept: [number, number] = side === 0 ? [clamp(ms, 0, end - SHORTEST), end] : [start, Math.max(Math.min(ms, duration), start + SHORTEST)];
    setRange(kept);
    seek(kept[side]);
  };
  const grab = (event: PointerEvent) => {
    event.stopPropagation();
    video.current?.pause();
    setPlaying(false);
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const drag = (side: 0 | 1) => (event: PointerEvent) => {
    if (event.currentTarget.hasPointerCapture(event.pointerId)) move(side, msAt(event.clientX));
  };
  const nudge = (side: 0 | 1) => (event: KeyboardEvent) => {
    const step = { ArrowLeft: -1, ArrowRight: 1, ArrowDown: -1, ArrowUp: 1 }[event.key];
    if (!step) return;
    event.preventDefault();
    move(side, range[side] + step * (event.shiftKey ? 1000 : 100));
  };

  const out = (place: "replace" | "beside") => {
    if (place === "replace" && linked && !window.confirm(t("retouch.replaceConfirm"))) return;
    video.current?.pause();
    setPlaying(false);
    setWorking(true);
    setFailure(undefined);
    setExported(false);
    // The core closes the window once the result is in place, unless the user keeps it open after a copy.
    call("retouch_output", { request: { ...request, close }, place }).then(() => {
      setExported(true);
      setWorking(false);
    }, (reason) => {
      console.error(reason);
      setFailure(typeof reason === "string" && reason.startsWith("recovery:")
        ? t("retouch.recovery").replace("{path}", () => reason.slice("recovery:".length))
        : t("retouch.failed"));
      setWorking(false);
    });
  };

  // Space plays or pauses wherever the focus is, except on a control, which Space works.
  const latest = useRef(toggle);
  latest.current = toggle;
  useEffect(() => {
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== " " || (event.target as Element).matches("button, input, select, [role=slider]")) return;
      event.preventDefault();
      latest.current();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const size = (k: number) => {
    if (!info) return "";
    const even = (length: number) => Math.max(2, Math.round(length * k) & ~1);
    return `${Math.round(k * 100)} % · ${even(info.width)} × ${even(info.height)}`;
  };

  return (
    <Glass thickness="thick" className="h-full">
      <div className="flex h-full flex-col">
        <header data-tauri-drag-region className="flex items-center gap-2 border-b border-gc-line px-[11px] py-[9px]">
          <span data-tauri-drag-region className="flex min-w-0 flex-1 items-center gap-2 pl-1">
            <span className="text-gc-ink-2">{icons.video}</span>
            <h1 data-tauri-drag-region className="shrink-0 text-[13px] font-semibold">
              {t("retouch.title")}
            </h1>
            {info && (
              <span data-tauri-drag-region className="truncate text-[12.5px] text-gc-muted" title={info.path}>
                {info.name}
              </span>
            )}
          </span>
          <WindowButtons className={plain} />
        </header>

        <main className="relative grid min-h-0 flex-1 place-items-center bg-black/20">
          {unreadable && <p className="text-[14px] text-gc-muted">{t("retouch.unreadable")}</p>}
          {info && !noPreview && (
            <video
              ref={video}
              src={convertFileSrc(info.path)}
              preload="auto"
              onClick={toggle}
              onError={() => setNoPreview(true)}
              onLoadedMetadata={() => seek(0)}
              className="absolute inset-0 size-full object-contain p-4"
            />
          )}
          {noPreview && <p className="max-w-[360px] text-center text-[13px] text-gc-muted">{t("retouch.noPreview")}</p>}
        </main>

        <section className="flex items-center gap-3 border-t border-gc-line px-4 pt-3">
          <button
            aria-label={t(playing ? "retouch.pause" : "retouch.play")}
            title={`${t(playing ? "retouch.pause" : "retouch.play")} · ${t("key.space")}`}
            disabled={!info || noPreview}
            onClick={toggle}
            className="grid size-9 shrink-0 place-items-center rounded-full bg-gc-fill text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line)] enabled:hover:bg-gc-fill-h disabled:opacity-40"
          >
            {playing ? icons.pause : icons.play}
          </button>
          <div
            ref={track}
            onPointerDown={(event) => info && seek(clamp(msAt(event.clientX), start, end))}
            className="relative mx-3 h-11 flex-1 cursor-pointer rounded-lg bg-gc-fill shadow-[inset_0_0_0_1px_var(--gc-line)]"
          >
            <div className="absolute inset-y-0 left-0 rounded-l-lg bg-gc-veil" style={{ width: share(start) }} />
            <div className="absolute inset-y-0 right-0 rounded-r-lg bg-gc-veil" style={{ left: share(end) }} />
            <div className="pointer-events-none absolute inset-y-0 shadow-[inset_0_2px_0_var(--gc-primary-h),inset_0_-2px_0_var(--gc-primary-h)]" style={{ left: share(start), right: `calc(100% - ${share(end)})` }} />
            <span className="pointer-events-none absolute -inset-y-1 w-0.5 -translate-x-1/2 rounded-full bg-gc-ink shadow-[0_0_0_1px_var(--gc-bg)]" style={{ left: share(at) }} />
            {([0, 1] as const).map((side) => (
              <span
                key={side}
                role="slider"
                tabIndex={0}
                aria-label={t(side === 0 ? "retouch.start" : "retouch.end")}
                aria-valuemin={side === 0 ? 0 : start + SHORTEST}
                aria-valuemax={side === 0 ? end - SHORTEST : duration}
                aria-valuenow={range[side]}
                aria-valuetext={stamp(range[side])}
                onPointerDown={grab}
                onPointerMove={drag(side)}
                onKeyDown={nudge(side)}
                className={`absolute inset-y-0 grid w-3 cursor-ew-resize place-items-center bg-gc-primary text-white ${side === 0 ? "-translate-x-full rounded-l-lg" : "rounded-r-lg"}`}
                style={{ left: share(range[side]) }}
              >
                <span className="h-4 w-0.5 rounded-full bg-white/80" />
              </span>
            ))}
          </div>
        </section>
        <div className="flex justify-between px-4 pt-1.5 pb-3 font-mono text-[11.5px] text-gc-muted tabular-nums">
          <span>
            {t("retouch.start")} {stamp(start)}
          </span>
          <span className="text-gc-ink">
            {t("retouch.kept")} {stamp(end - start)} · {stamp(at)}
          </span>
          <span>
            {t("retouch.end")} {stamp(end)}
          </span>
        </div>

        <fieldset disabled={!info || working} className="flex flex-wrap items-end gap-x-5 gap-y-3 border-t border-gc-line px-4 py-3 disabled:opacity-60">
          <div className="grid gap-1.5">
            <span className={label}>{t("retouch.format")}</span>
            <Seg label={t("retouch.format")} options={[["mp4", "MP4"], ["gif", "GIF"]]} value={gif ? "gif" : "mp4"} onChange={(format) => setGif(format === "gif")} />
          </div>
          <div className="grid gap-1.5">
            <span className={label}>{t("retouch.quality")}</span>
            <Seg
              label={t("retouch.quality")}
              options={[["high", t("retouch.high")], ["medium", t("retouch.medium")], ["low", t("retouch.low")]]}
              value={quality}
              onChange={setQuality}
            />
          </div>
          <div className="grid gap-1.5">
            <span className={label}>{t("retouch.size")}</span>
            <Choice label={t("retouch.size")} options={SCALES.map((k) => [String(k), size(k)])} value={String(scale)} onChange={(k) => setScale(Number(k))} />
          </div>
          <fieldset disabled={silent} className="grid gap-1.5 disabled:opacity-45">
            <span className={label}>
              {t("retouch.sound")}
              {silent && info && <span className="font-normal"> · {t(gif ? "retouch.gifNoSound" : "retouch.noSound")}</span>}
            </span>
            <div className="flex items-center gap-3">
              <Seg
                label={t("retouch.sound")}
                options={[["keep", t("retouch.soundKeep")], ["mono", t("retouch.soundMono")], ["off", t("retouch.soundOff")]]}
                value={silent ? "off" : sound}
                onChange={setSound}
              />
              <Range label={t("retouch.volume")} min={0} max={200} value={volume} text={`${volume} %`} disabled={silent || sound === "off"} onChange={setVolume} />
            </div>
          </fieldset>
        </fieldset>

        <footer className="flex items-center gap-3 border-t border-gc-line px-4 py-3">
          <div className="min-w-0 flex-1 text-[12.5px]" aria-live="polite">
            {failure ? (
              <span className="block max-h-24 select-text overflow-auto break-all text-gc-record">{failure}</span>
            ) : exported ? (
              <span>{t("retouch.exported")}</span>
            ) : (
              <>
                <span className="text-gc-muted">{t("retouch.estimate")} </span>
                <span className="font-semibold tabular-nums">{estimate === undefined ? "…" : `≈ ${weight(estimate)}`}</span>
                {info && (
                  <span className="text-gc-muted">
                    {" "}
                    · {t("retouch.original")} {weight(info.bytes)}
                  </span>
                )}
              </>
            )}
          </div>
          <label title={t("retouch.closeHint")} className="flex shrink-0 items-center gap-2 text-[12.5px] text-gc-ink-2">
            <input type="checkbox" disabled={working} checked={close ?? true} onChange={(event) => setClose(event.target.checked)} className="accent-(--gc-primary-h)" />
            {t("retouch.closeAfter")}
          </label>
          <button
            disabled={!info || working}
            onClick={() => out("beside")}
            className="h-8 rounded-full bg-gc-fill px-3.5 text-[13px] font-[550] text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line)] enabled:hover:bg-gc-fill-h disabled:opacity-40"
          >
            {t(info?.thumb ? "retouch.besideThumb" : "retouch.beside")}
          </button>
          <button
            disabled={!info || working}
            title={info?.thumb ? undefined : t("retouch.replaceHint")}
            onClick={() => out("replace")}
            className="h-8 rounded-full bg-gc-primary px-3.5 text-[13px] font-[550] text-white shadow-[0_2px_6px_-1px_rgba(4,24,85,.28),inset_0_6px_14px_0_var(--gc-glow)] enabled:hover:bg-(--gc-primary-h) disabled:opacity-40"
          >
            {working ? t("retouch.working") : t("retouch.replace")}
          </button>
        </footer>
      </div>
    </Glass>
  );
}
