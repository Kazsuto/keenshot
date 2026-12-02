import { type PointerEvent, useEffect, useRef, useState } from "react";
import { type Settings, call, on } from "../commands";

/** A rectangle in physical pixels of the screen, which are the pixels of the captured image. */
type Area = { x: number; y: number; width: number; height: number };
type Aim = Pick<Settings, "crosshair" | "loupe" | "freeze">;

/** Cells across the loupe; the middle one is the pixel under the pointer. */
const CELLS = 11;
const LOUPE = 116;
const ARROWS: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

/** The rectangle between two points given in CSS pixels, kept inside the screen. */
function areaBetween(ax: number, ay: number, bx: number, by: number): Area {
  const scale = devicePixelRatio;
  const edge = (value: number, max: number) => Math.round(Math.min(Math.max(value, 0), max) * scale);
  const [left, right] = [edge(Math.min(ax, bx), innerWidth), edge(Math.max(ax, bx), innerWidth)];
  const [top, bottom] = [edge(Math.min(ay, by), innerHeight), edge(Math.max(ay, by), innerHeight)];
  return { x: left, y: top, width: right - left, height: bottom - top };
}

/** The pixels the core sends: width and height as little-endian u32, then RGBA. */
function decode(buffer: ArrayBuffer): ImageData {
  const [width, height] = new Uint32Array(buffer, 0, 2);
  return new ImageData(new Uint8ClampedArray(buffer, 8), width, height);
}

/** Full-screen selection overlay, one per monitor. Kept hidden and empty between captures. */
export function Overlay() {
  const [active, setActive] = useState(false);
  const [area, setArea] = useState<Area>();
  const [aim, setAim] = useState<Aim>();
  /** The pointer, in CSS pixels. */
  const [pointer, setPointer] = useState<{ x: number; y: number }>();
  const [alt, setAlt] = useState(false);
  /** What the screen showed when the selection began, for the loupe and the frozen screen. */
  const [shot, setShot] = useState<ImageData>();
  const frozen = useRef<HTMLCanvasElement>(null);
  // Anchor of the drag in progress, in CSS pixels.
  const drag = useRef<{ x: number; y: number }>(undefined);

  useEffect(() => {
    const clear = () => {
      drag.current = undefined;
      setArea(undefined);
      setAim(undefined);
      setPointer(undefined);
      setAlt(false);
      setShot(undefined);
    };
    const listeners = Promise.all([
      on("overlay:show", async () => {
        setActive(true);
        const settings = await call("settings_get");
        setAim(settings);
        if (settings.freeze || (settings.crosshair !== "off" && settings.loupe))
          call("overlay_shot").then((buffer) => setShot(decode(buffer))).catch(console.error);
      }),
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
      if (event.key === "Alt") {
        event.preventDefault(); // the web view would move the focus to a menu bar it does not have
        setAlt(event.type === "keydown");
      }
      const by = ARROWS[event.key];
      if (by && event.type === "keydown") {
        event.preventDefault();
        call("cursor_nudge", { dx: by[0], dy: by[1] });
      }
    };
    const onBlur = () => setAlt(false);
    window.addEventListener("keydown", onKey);
    window.addEventListener("keyup", onKey);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("keyup", onKey);
      window.removeEventListener("blur", onBlur);
      listeners.then((offs) => offs.forEach((off) => off()));
    };
  }, []);

  useEffect(() => {
    if (shot && aim?.freeze) frozen.current?.getContext("2d")?.putImageData(shot, 0, 0);
  }, [shot, aim]);

  if (!active) return null;

  const onDown = (event: PointerEvent) => {
    if (event.button !== 0) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, y: event.clientY };
  };
  const onMove = (event: PointerEvent) => {
    setPointer({ x: event.clientX, y: event.clientY });
    const from = drag.current;
    if (from) setArea(areaBetween(from.x, from.y, event.clientX, event.clientY));
  };
  const onUp = (event: PointerEvent) => {
    if (!drag.current) return;
    drag.current = undefined;
    // A click without a drag captures nothing and leaves the selection open.
    if (area && area.width > 0 && area.height > 0)
      call("selection_capture", { ...area, copy: event.ctrlKey }).catch(console.error);
    else setArea(undefined);
  };

  const css = (value: number) => value / devicePixelRatio;
  // The size sits inside the rectangle, or under it when it would not fit.
  const inside = area && css(area.width) >= 96 && css(area.height) >= 36;
  const crosshair = pointer && (aim?.crosshair === "always" || (aim?.crosshair === "alt" && alt));

  return (
    <div
      className="fixed inset-0 cursor-crosshair overflow-hidden"
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={onUp}
      onPointerCancel={onUp}
    >
      {aim?.freeze && shot && (
        <canvas ref={frozen} width={shot.width} height={shot.height} className="absolute inset-0 size-full" />
      )}
      {!area && <div className="absolute inset-0 bg-gc-veil" />}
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
      {crosshair && (
        <>
          <div className="pointer-events-none absolute inset-x-0 h-px bg-white/90 shadow-[0_0_0_.5px_rgba(0,0,0,.45)]" style={{ top: pointer.y }} />
          <div className="pointer-events-none absolute inset-y-0 w-px bg-white/90 shadow-[0_0_0_.5px_rgba(0,0,0,.45)]" style={{ left: pointer.x }} />
          {aim?.loupe && shot && <Loupe shot={shot} x={pointer.x} y={pointer.y} />}
        </>
      )}
    </div>
  );
}

/** Pixels around the pointer, enlarged on a grid, with their coordinates and the color of the middle one. */
function Loupe({ shot, x, y }: { shot: ImageData; x: number; y: number }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [px, py] = [Math.round(x * devicePixelRatio), Math.round(y * devicePixelRatio)];
  const at = (cx: number, cy: number) => {
    if (cx < 0 || cy < 0 || cx >= shot.width || cy >= shot.height) return [0, 0, 0];
    const index = (cy * shot.width + cx) * 4;
    return [shot.data[index], shot.data[index + 1], shot.data[index + 2]];
  };
  const hex = `#${at(px, py).map((value) => value.toString(16).padStart(2, "0")).join("").toUpperCase()}`;

  useEffect(() => {
    const context = canvas.current!.getContext("2d")!;
    const cell = (LOUPE * devicePixelRatio) / CELLS;
    const half = Math.floor(CELLS / 2);
    for (let row = 0; row < CELLS; row++)
      for (let column = 0; column < CELLS; column++) {
        context.fillStyle = `rgb(${at(px + column - half, py + row - half).join(",")})`;
        context.fillRect(column * cell, row * cell, cell + 1, cell + 1);
      }
    context.strokeStyle = "rgba(255,255,255,.16)";
    context.lineWidth = 1;
    for (let line = 1; line < CELLS; line++) {
      context.beginPath();
      context.moveTo(line * cell, 0);
      context.lineTo(line * cell, CELLS * cell);
      context.moveTo(0, line * cell);
      context.lineTo(CELLS * cell, line * cell);
      context.stroke();
    }
    context.strokeStyle = "#fff";
    context.lineWidth = 2;
    context.strokeRect(half * cell, half * cell, cell, cell);
  });

  // Below and to the right of the pointer, on the other side near an edge.
  const gap = 24;
  const left = x + gap + LOUPE > innerWidth ? x - gap - LOUPE : x + gap;
  const top = y + gap + LOUPE + 30 > innerHeight ? y - gap - LOUPE - 30 : y + gap;
  return (
    <div className="pointer-events-none absolute flex flex-col items-center gap-2" style={{ left, top, width: LOUPE }}>
      <canvas
        ref={canvas}
        width={LOUPE * devicePixelRatio}
        height={LOUPE * devicePixelRatio}
        className="rounded-full shadow-[0_0_0_2px_#fff,0_10px_26px_rgba(0,0,0,.45)]"
        style={{ width: LOUPE, height: LOUPE }}
      />
      <span className="rounded-[7px] bg-[rgba(13,13,17,.78)] px-2 py-0.5 font-mono text-[11px] leading-[18px] font-medium whitespace-nowrap text-white tabular-nums">
        X {px} · Y {py} · {hex}
      </span>
    </div>
  );
}
