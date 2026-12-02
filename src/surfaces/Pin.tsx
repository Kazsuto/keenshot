import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { type KeyboardEvent, type PointerEvent, type WheelEvent, useEffect, useRef, useState } from "react";
import { type PinAction, call, pinReady } from "../commands";
import { iconMaker } from "../components/icon";
import { t } from "../i18n";
import { appSettings } from "../settings";

/** How long a pin says "Copied" or "Saved", and that the captures folder refused its file. */
const DONE_MS = 1200;
/** Opacity bounds and step of the wheel. */
const OPACITY = { least: 0.1, step: 0.1 };

const glyph = iconMaker(12, 1.8);
const glyphs = {
  close: glyph(<path d="M2.5 2.5l7 7M9.5 2.5l-7 7" />),
  unlocked: glyph(<path d="M3 5.5h6a.8.8 0 0 1 .8.8V10a.8.8 0 0 1-.8.8H3a.8.8 0 0 1-.8-.8V6.3a.8.8 0 0 1 .8-.8zM4 5.5V4a2 2 0 0 1 3.9-.6" />),
  locked: glyph(<path d="M3 5.5h6a.8.8 0 0 1 .8.8V10a.8.8 0 0 1-.8.8H3a.8.8 0 0 1-.8-.8V6.3a.8.8 0 0 1 .8-.8zM4 5.5V4a2 2 0 0 1 4 0v1.5" />),
};

/** An image kept above every window, bare at rest, in a window the core sizes to it. Its controls show on
 * hover; locked, only the badge that unlocks it stays, and the pointer goes through the rest. */
export function Pin() {
  const route = new URLSearchParams(location.search);
  const id = Number(route.get("id"));
  const canvas = useRef<HTMLCanvasElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const [natural, setNatural] = useState(0);
  const [width, setWidth] = useState(innerWidth * devicePixelRatio);
  const [opacity, setOpacity] = useState(1);
  const [locked, setLocked] = useState(false);
  const [hovered, setHovered] = useState(false);
  const [done, setDone] = useState<"copied" | "saved" | "unusable">();

  useEffect(() => {
    box.current!.focus(); // for the keys, once the window has the focus
    (async () => {
      const bytes = await call("pin_image");
      let bitmap: ImageBitmap;
      if (route.get("file") === "1") bitmap = await createImageBitmap(new Blob([bytes]));
      else {
        const head = new DataView(bytes, 0, 8);
        const [w, h] = [head.getUint32(0, true), head.getUint32(4, true)];
        const pixels = new ImageData(new Uint8ClampedArray(bytes, 8, w * h * 4), w, h);
        // Taken as they are: no colour conversion, so the pin shows the capture's own pixels.
        bitmap = await createImageBitmap(pixels, { premultiplyAlpha: "none", colorSpaceConversion: "none" });
      }
      const target = canvas.current!;
      [target.width, target.height] = [bitmap.width, bitmap.height];
      const context = target.getContext("2d")!;
      context.drawImage(bitmap, 0, 0);
      setNatural(bitmap.width);
      // A file's pixels go to the core, which copies, saves and annotates what the pin shows.
      const decoded = route.get("file") === "1" ? context.getImageData(0, 0, bitmap.width, bitmap.height) : undefined;
      await pinReady(bitmap.width, bitmap.height, decoded);
    })().catch(console.error);
    const window = getCurrentWebviewWindow();
    const resized = () => setWidth(innerWidth * devicePixelRatio);
    addEventListener("resize", resized);
    const offs = [
      window.listen<"copied" | "saved" | "unusable">("pin:done", (event) => setDone(event.payload)),
      window.listen<{ locked: boolean }>("pin:state", (event) => setLocked(event.payload.locked)),
    ];
    return () => {
      removeEventListener("resize", resized);
      offs.forEach((off) => off.then((stop) => stop()));
    };
  }, []);

  useEffect(() => {
    if (!done) return;
    const timer = setTimeout(() => setDone(undefined), DONE_MS);
    return () => clearTimeout(timer);
  }, [done]);

  const act = (action: PinAction) => call("pin_do", { action, id }).catch(console.error);

  const onDown = (event: PointerEvent) => {
    if (event.button === 1) {
      event.preventDefault(); // no autoscroll
      act("close");
    } else if (event.button === 0 && !locked && !(event.target as Element).closest("button"))
      getCurrentWebviewWindow().startDragging().catch(console.error);
  };
  // The wheel changes the opacity; with Ctrl, the size.
  const onWheel = (event: WheelEvent) => {
    if (locked || event.deltaY === 0) return;
    const up = event.deltaY < 0;
    if (event.ctrlKey) call("pin_zoom", { steps: up ? 1 : -1 }).catch(console.error);
    else setOpacity((now) => Math.min(1, Math.max(OPACITY.least, Math.round((now + (up ? 1 : -1) * OPACITY.step) * 10) / 10)));
  };
  const onKey = (event: KeyboardEvent) => {
    if (locked) return;
    const step = event.shiftKey ? 10 : 1;
    const moves: Record<string, [number, number]> = {
      ArrowLeft: [-step, 0],
      ArrowRight: [step, 0],
      ArrowUp: [0, -step],
      ArrowDown: [0, step],
    };
    const ctrl = event.ctrlKey && !event.shiftKey && !event.altKey;
    const key = event.key.toLowerCase();
    if (moves[event.key]) call("pin_move", { dx: moves[event.key][0], dy: moves[event.key][1] }).catch(console.error);
    else if (event.key === "+" || event.key === "=") call("pin_zoom", { steps: 1 }).catch(console.error);
    else if (event.key === "-") call("pin_zoom", { steps: -1 }).catch(console.error);
    else if (event.key === "Escape") act("close");
    else if (ctrl && key === "c") act("copy");
    else if (ctrl && key === "s") act("save");
    else if (ctrl && key === "e") act("annotate");
    else return;
    event.preventDefault();
  };

  const pill = "h-6 rounded-full bg-white/92 px-3 text-[12px] leading-6 text-[#161618]";
  const corner = "absolute top-[7px] grid size-[22px] place-items-center rounded-full bg-white/92 text-[#161618] hover:bg-white";
  const zoom = natural ? Math.round((width / natural) * 100) : 100;

  return (
    <div
      tabIndex={-1}
      // Locked, the window only takes the pointer over the badge: the core lets it through elsewhere.
      className={`relative size-full cursor-grab overflow-hidden outline-none ${appSettings().pinRound ? "rounded-[11px]" : ""}`}
      onPointerEnter={() => setHovered(true)}
      onPointerLeave={() => setHovered(false)}
      onPointerDown={onDown}
      onWheel={onWheel}
      onKeyDown={onKey}
      onContextMenu={() => !locked && act("menu")}
      ref={box}
    >
      <canvas ref={canvas} className="block size-full" style={{ opacity }} />
      {appSettings().pinBorder && <span className="pointer-events-none absolute inset-0 rounded-[inherit] shadow-[inset_0_0_0_1px_rgba(255,255,255,.35),inset_0_0_0_2px_rgba(0,0,0,.25)]" />}
      {locked ? (
        <button className={`${corner} right-[7px]`} aria-label={t("pin.unlock")} title={t("pin.unlock")} onClick={() => act("unlock")}>
          {glyphs.locked}
        </button>
      ) : (
        <div
          className={`absolute inset-0 bg-[rgba(13,13,17,.14)] transition-opacity duration-[180ms] ease-gc ${hovered || done ? "opacity-100" : "pointer-events-none opacity-0"}`}
        >
          <button className={`${corner} left-[7px]`} aria-label={t("window.close")} title={t("window.close")} onClick={() => act("close")}>
            {glyphs.close}
          </button>
          <span className="absolute top-[7px] left-1/2 h-[22px] -translate-x-1/2 rounded-full bg-white/92 px-[9px] font-mono text-[11px] leading-[22px] text-[#161618] tabular-nums">
            {zoom} %{opacity < 1 && ` · ${Math.round(opacity * 100)} %`}
          </span>
          <button className={`${corner} right-[7px]`} aria-label={t("pin.lock")} title={t("pin.lock")} onClick={() => act("lock")}>
            {glyphs.unlocked}
          </button>
          {done && (
            <span role="status" className={`absolute top-1/2 left-1/2 -translate-1/2 ${pill} ${done === "unusable" ? "text-gc-record!" : ""}`}>
              {t(`thumb.${done}`)}
            </span>
          )}
        </div>
      )}
    </div>
  );
}
