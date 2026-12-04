import { getCurrentWindow } from "@tauri-apps/api/window";
import { type CSSProperties, type ReactNode, useEffect, useRef, useState } from "react";
import { call } from "../commands";

/** A popover drawn as glass. */
export const GLASS = "rounded-2xl bg-(--gc-glass) shadow-[var(--gc-sh-panel),var(--gc-edge)] backdrop-blur-[28px]";
/** A popover under its anchor `name`, above it when the window ends first. */
export const anchoredBelow = (name: string): CSSProperties =>
  ({ positionAnchor: name, inset: "auto", top: "anchor(bottom)", left: "anchor(left)", margin: "6px 0", positionTryFallbacks: "flip-block, flip-inline, flip-block flip-inline" }) as CSSProperties;

/** The shot under way: glass panels shown together share it, instead of each shooting the whole screen. */
let taking: Promise<ArrayBuffer> | undefined;
const shoot = () => (taking ??= call("glass_backdrop").finally(() => (taking = undefined)));

/** Pixels of the shot added on each side by repeating its rim: a blur fades to nothing past the end of
    an image, which would darken the rim of the glass. */
const PAD = 32;

type Props = {
  thickness: "standard" | "thick";
  className?: string;
  children: ReactNode;
};

/**
 * Computed glass: the core shoots the screen behind the window (KeenShot's own
 * surfaces are excluded from captures) and this blurs it, evens out its light, and tints it.
 * Falls back to the solid fill when the shot fails or the system asks for less transparency.
 */
export function Glass({ thickness, className = "", children }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  // Where the padded shot sits under the glass. None: no shot, the solid fill shows.
  const [frame, setFrame] = useState<CSSProperties>();

  useEffect(() => {
    if (matchMedia("(prefers-reduced-transparency: reduce), (prefers-contrast: more)").matches) return;
    let timer = 0;
    const refresh = async () => {
      try {
        const shot = await createImageBitmap(new Blob([await shoot()], { type: "image/bmp" }));
        const { width, height } = shot;
        // The glass may have left while the shot was taken.
        if (!canvas.current) return shot.close();
        const pen = canvas.current.getContext("2d")!;
        pen.canvas.width = width + 2 * PAD;
        pen.canvas.height = height + 2 * PAD;
        // Source and target of the rim before, the shot, and the rim after, along one axis.
        const spans = (size: number) => [[0, 1, 0, PAD], [0, size, PAD, size], [size - 1, 1, PAD + size, PAD]];
        for (const [sx, sw, dx, dw] of spans(width)) for (const [sy, sh, dy, dh] of spans(height)) pen.drawImage(shot, sx, sy, sw, sh, dx, dy, dw, dh);
        shot.close();
        // The shot covers the whole window: placed from the window's corner, in its units.
        const box = root.current!.getBoundingClientRect();
        setFrame({
          left: `calc(${-box.left}px - ${(PAD / width) * 100}vw)`,
          top: `calc(${-box.top}px - ${(PAD / height) * 100}vh)`,
          width: `${(1 + (2 * PAD) / width) * 100}vw`,
          height: `${(1 + (2 * PAD) / height) * 100}vh`,
        });
      } catch (error) {
        console.error("glass backdrop failed, using the solid fill:", error);
        setFrame(undefined);
      }
    };
    refresh();
    // The shot freezes while the window moves or changes size, and is retaken once it stops.
    // It is retaken too when the window comes back in front: what lies behind may have changed.
    const later = () => {
      clearTimeout(timer);
      timer = window.setTimeout(refresh, 60);
    };
    const current = getCurrentWindow();
    const unlisten = [current.onMoved(later), current.onResized(later), current.onFocusChanged(({ payload }) => payload && later())];
    // A glass that arrives scaled (`gc-enter`) was measured smaller than it is: placed again once it has settled.
    const glass = root.current!;
    const settled = (event: AnimationEvent) => event.target === glass && later();
    glass.addEventListener("animationend", settled);
    return () => {
      glass.removeEventListener("animationend", settled);
      clearTimeout(timer);
      for (const off of unlisten) off.then((stop) => stop());
    };
  }, []);

  return (
    <div
      ref={root}
      className={`gc-glass gc-glass-${thickness} ${className}`}
      data-solid={frame ? undefined : ""}
    >
      <canvas ref={canvas} className="gc-glass-backdrop" style={frame} hidden={!frame} />
      <div className="gc-glass-lum" />
      <div className="gc-glass-tint" />
      <div className="relative h-full">{children}</div>
      <div className="gc-glass-edge" />
    </div>
  );
}
