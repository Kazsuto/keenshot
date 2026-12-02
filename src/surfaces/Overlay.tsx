import { type PointerEvent, useEffect, useRef, useState } from "react";
import { call, on } from "../commands";

/** A rectangle in physical pixels of the screen, which are the pixels of the captured image. */
type Area = { x: number; y: number; width: number; height: number };

/** The rectangle between two points given in CSS pixels, kept inside the screen. */
function areaBetween(ax: number, ay: number, bx: number, by: number): Area {
  const scale = devicePixelRatio;
  const edge = (value: number, max: number) => Math.round(Math.min(Math.max(value, 0), max) * scale);
  const [left, right] = [edge(Math.min(ax, bx), innerWidth), edge(Math.max(ax, bx), innerWidth)];
  const [top, bottom] = [edge(Math.min(ay, by), innerHeight), edge(Math.max(ay, by), innerHeight)];
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** Full-screen selection overlay, one per monitor. Kept hidden and empty between captures. */
export function Overlay() {
  const [active, setActive] = useState(false);
  const [area, setArea] = useState<Area>();
  // Anchor and pointer of the drag in progress, in CSS pixels.
  const drag = useRef<{ ax: number; ay: number; px: number; py: number }>(undefined);

  useEffect(() => {
    const clear = () => {
      drag.current = undefined;
      setArea(undefined);
    };
    const listeners = Promise.all([
      on("overlay:show", () => setActive(true)),
      on("overlay:reset", () => {
        clear();
        setActive(false);
        // A window shown again first displays its last painted frame:
        // let the empty state reach the screen before hiding.
        requestAnimationFrame(() => requestAnimationFrame(() => call("overlay_hide")));
      }),
    ]);
    listeners.then(() => call("overlay_ready"));

    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") call("overlay_dismiss");
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      listeners.then((offs) => offs.forEach((off) => off()));
    };
  }, []);

  if (!active) return null;

  const onDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { ax: event.clientX, ay: event.clientY, px: event.clientX, py: event.clientY };
  };
  const onMove = (event: PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    d.px = event.clientX;
    d.py = event.clientY;
    setArea(areaBetween(d.ax, d.ay, d.px, d.py));
  };
  const onUp = () => {
    const d = drag.current;
    drag.current = undefined;
    if (!d) return;
    const traced = areaBetween(d.ax, d.ay, d.px, d.py);
    // A click without a drag captures nothing and leaves the selection open.
    if (traced.width > 0 && traced.height > 0) call("selection_capture", traced).catch(console.error);
    else setArea(undefined);
  };

  const css = (value: number) => value / devicePixelRatio;
  // The size sits inside the rectangle, or under it when it would not fit.
  const inside = area && css(area.width) >= 96 && css(area.height) >= 36;

  return (
    <div
      className={`fixed inset-0 cursor-crosshair overflow-hidden ${area ? "" : "bg-gc-veil"}`}
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onUp}
    >
      {area && (
        <div
          className="absolute shadow-[0_0_0_1px_#fff,0_0_0_9999px_var(--gc-veil)]"
          style={{ left: css(area.x), top: css(area.y), width: css(area.width), height: css(area.height) }}
        >
          <span
            className={`absolute left-2 rounded-md bg-[rgba(13,13,17,.72)] px-[7px] py-px font-mono text-[11px] leading-[18px] font-medium whitespace-nowrap text-white tabular-nums ${inside ? "top-2" : "top-full mt-2"}`}
          >
            {area.width} × {area.height}
          </span>
        </div>
      )}
    </div>
  );
}
