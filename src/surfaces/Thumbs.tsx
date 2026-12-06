import { type PointerEvent, useEffect, useRef, useState } from "react";
import { type RecordingInfo, type ThumbAction, type ThumbsState, call } from "../commands";
import { iconMaker } from "../components/icon";
import { dressJob } from "../editor/style";
import { weight } from "../files";
import { useAfter, useOn } from "../hooks";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { DRAG_START } from "./Library";
import { clock } from "./RecordBar";

/** The factory thumbnail, in CSS pixels, and the five sizes as a share of it. Keep `SIZE` and `SIZES` in thumbs.rs equal. */
const SIZE = [168, 120];
const SIZES = [0.667, 0.833, 1, 1.25, 1.5];
/** How long a thumbnail or a pin says "Copied", and a thumbnail "Saved" with its Show button or that the captures
 *  folder refused its file (a message at the bottom of the screen keeps that error until it is closed). */
export const DONE_MS = 1200;
const SAVED_MS = 3000;

const glyph = iconMaker(12, 1.8);
export const glyphs = {
  close: glyph(<path d="M2.5 2.5l7 7M9.5 2.5l-7 7" />),
  delete: glyph(<path d="M2 3.5h8M4.5 3.5V2h3v1.5M3.2 3.5l.5 6.5h4.6l.5-6.5" />),
  show: glyph(<path d="M2.5 7.5L6 4l3.5 3.5" />),
  pin: glyph(<path d="M4.5 1.5h3l-.4 3.4L9 6.8H3l1.9-1.9zM6 6.8v3.7" />),
  annotate: glyph(<path d="M2 10l.6-2.4L8 2.2a1 1 0 0 1 1.4 0l.4.4a1 1 0 0 1 0 1.4L4.4 9.4zM7 3.2l1.8 1.8" />),
  trim: glyph(<path d="M3.5 2v8M8.5 2v8M3.5 6h5M1.5 4l2-2 2 2M6.5 8l2 2 2-2" />),
  folder: glyph(<path d="M1.5 3h3l1 1.2h5v5.3h-9z" />),
};

/** The stack of thumbnails, newest on top, in a window the core sizes to it. */
export function Thumbs() {
  const [state, setState] = useState<ThumbsState>({ thumbs: [], hidden: false, menu: null });

  useOn("thumbs:state", setState);
  useEffect(() => void call("thumbs_state").then(setState), []);
  // This window stays loaded: it dresses the captures a preset applies to, with the editor's own drawing.
  useOn("style:job", dressJob);

  const top = appSettings().thumbCorner.startsWith("top");
  if (state.hidden)
    return (
      <button
        aria-label={t("thumb.show")}
        onClick={() => call("thumb_do", { action: "hide" })}
        className={`grid h-full w-full place-items-center ${top ? "rotate-180 rounded-t-lg" : "rounded-t-lg"} bg-white/90 text-[#161618] shadow-[inset_0_0_0_1px_rgba(22,22,24,.2)] hover:bg-white`}
      >
        {glyphs.show}
      </button>
    );

  return (
    <div className={`flex h-full flex-col gap-2 p-8 ${top ? "justify-start" : "justify-end"}`}>
      {state.thumbs.map((thumb) => (
        <Thumb key={thumb.id} {...thumb} held={state.menu === thumb.id || thumb.editing} />
      ))}
    </div>
  );
}

type ThumbProps = { id: number; rev: number; held: boolean; saved: boolean; copied: boolean; recording: RecordingInfo | null };

/** One capture: bare at rest, its buttons on hover. `held` while its right-click menu or an editor is open on it.
 *  The hover leads to the next step, annotate or retouch, and offers a save or a copy only while it is left to do. */
function Thumb({ id, rev, held, saved, copied, recording }: ThumbProps) {
  const [image, setImage] = useState<string>();
  const [hovered, setHovered] = useState(false);
  const [dragging, setDragging] = useState(false);
  const [done, setDone] = useState<"copied" | "saved" | "unusable">();
  const press = useRef<{ x: number; y: number }>(undefined);

  useEffect(() => {
    let url: string | undefined;
    call("thumb_image", { id })
      .then((bytes) => {
        url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
        setImage(url);
      })
      .catch(console.error);
    return () => {
      if (url) URL.revokeObjectURL(url);
    };
  }, [id, rev]);

  useOn("thumbs:done", (event) => event.id === id && setDone(event.what));
  useAfter(done, done === "copied" ? DONE_MS : SAVED_MS, () => setDone(undefined));

  // The delay runs only while nothing holds the thumbnail, and starts again in full afterwards.
  const busy = hovered || held || dragging || done !== undefined;
  const { thumbAutoClose, thumbDelay, thumbSize } = appSettings();
  useEffect(() => {
    if (busy || !thumbAutoClose) return;
    const timer = setTimeout(() => act("close"), thumbDelay * 1000);
    return () => clearTimeout(timer);
  }, [busy, thumbAutoClose, thumbDelay]);
  const k = SIZES[thumbSize - 1];

  // The pointer is over this thumbnail: the core gives it the hover keys.
  useEffect(() => {
    if (!hovered) return;
    call("thumb_hover", { id });
    return () => void call("thumb_hover", { id: null });
  }, [hovered, id]);

  const act = (action: ThumbAction) => call("thumb_do", { action, id }).catch(console.error);

  const onDown = (event: PointerEvent) => {
    // The centre stays free to grab; a press on a button is a click.
    if (event.button === 0 && !(event.target as Element).closest("button"))
      press.current = { x: event.clientX, y: event.clientY };
  };
  const drag = () => {
    press.current = undefined;
    setDragging(true);
    // Returns once the mouse button is released, wherever that is.
    call("thumb_drag", { id })
      .catch(console.error)
      .finally(() => setDragging(false));
  };
  const onMove = (event: PointerEvent) => {
    const from = press.current;
    if (from && Math.hypot(event.clientX - from.x, event.clientY - from.y) >= DRAG_START) drag();
  };

  // Annotate an image, retouch a video whose MP4 is at hand; a GIF without it has no next step here.
  const edit = !recording ? { label: "menu.annotate", icon: glyphs.annotate } as const : recording.editable ? { label: "thumb.retouch", icon: glyphs.trim } as const : null;
  // The two smallest sizes keep the corners clear: lower pills without icon, and the smallest the next step alone.
  const compact = thumbSize <= 2;
  const pill = `rounded-full bg-white/92 text-[#161618] hover:bg-white ${compact ? "h-[22px] px-2.5 text-[11.5px] leading-[22px]" : "h-6 px-3 text-[12px] leading-6"}`;
  const corner = "absolute grid size-[22px] place-items-center rounded-full bg-white/92 text-[#161618] hover:bg-white";

  return (
    <div
      style={{ width: Math.round(SIZE[0] * k), height: Math.round(SIZE[1] * k) }}
      className={`gc-thumb relative shrink-0 cursor-grab overflow-hidden rounded-[11px] bg-gc-bg-2 ${dragging ? "opacity-45" : ""}`}
      onPointerEnter={() => setHovered(true)}
      onPointerLeave={(event) => {
        setHovered(false);
        // A quick flick leaves the thumbnail before any move inside it: still a drag while the button is down.
        if (press.current && event.buttons & 1) drag();
        press.current = undefined;
      }}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={() => (press.current = undefined)}
      onContextMenu={() => act("menu")}
    >
      {image && <img src={image} alt="" draggable={false} className="size-full object-cover" />}
      {recording && (
        <div className="pointer-events-none absolute inset-x-0 bottom-0 flex justify-between bg-gradient-to-t from-black/60 to-transparent px-2 pt-3 pb-1.5 font-mono text-[11px] font-medium text-white tabular-nums">
          <span>{recording.gif ? `GIF · ${clock(recording.durationMs)}` : clock(recording.durationMs)}</span>
          <span>{weight(recording.bytes)}</span>
        </div>
      )}
      <div
        className={`absolute inset-0 flex flex-col items-center justify-center gap-1.5 bg-[rgba(13,13,17,.46)] backdrop-blur-[6px] transition-opacity duration-[180ms] ease-gc ${hovered || done ? "opacity-100" : "pointer-events-none opacity-0"}`}
      >
        {done ? (
          <>
            <span role="status" className={`${pill} ${done === "unusable" ? "text-gc-record!" : ""}`}>
              {t(`thumb.${done}`)}
            </span>
            {done === "saved" && (
              <button className={pill} onClick={() => act("reveal")}>
                {t("toast.savedShow")}
              </button>
            )}
          </>
        ) : (
          <>
            {edit && (
              <button className={`${pill} flex items-center gap-1.5 bg-gc-primary! font-semibold text-white! hover:bg-(--gc-primary-h)!`} title={`${t(edit.label)} · Ctrl E`} onClick={() => act("annotate")}>
                {!compact && edit.icon}
                {t(edit.label)}
              </button>
            )}
            {thumbSize === 1 ? null : !saved ? (
              <button className={pill} title={`${t("thumb.save")} · Ctrl S`} onClick={() => act("save")}>
                {t("thumb.save")}
              </button>
            ) : (
              !copied && (
                <button className={pill} title={`${t("thumb.copy")} · Ctrl C`} onClick={() => act("copy")}>
                  {t("thumb.copy")}
                </button>
              )
            )}
            <button className={`${corner} top-[7px] left-[7px]`} aria-label={t("window.close")} title={`${t("window.close")} · Ctrl W`} onClick={() => act("close")}>
              {glyphs.close}
            </button>
            {saved && (
              <button className={`${corner} top-[7px] right-[7px]`} aria-label={t("menu.reveal")} title={t("menu.reveal")} onClick={() => act("reveal")}>
                {glyphs.folder}
              </button>
            )}
            {!recording && (
              <button className={`${corner} bottom-[7px] left-[7px]`} aria-label={t("menu.pin")} title={t("menu.pin")} onClick={() => act("pin")}>
                {glyphs.pin}
              </button>
            )}
            <button className={`${corner} right-[7px] bottom-[7px]`} aria-label={t("thumb.delete")} title={t("thumb.delete")} onClick={() => act("delete")}>
              {glyphs.delete}
            </button>
          </>
        )}
      </div>
    </div>
  );
}
