import { getCurrentWindow } from "@tauri-apps/api/window";
import { type CSSProperties, type ReactNode, useEffect, useLayoutEffect, useRef, useState } from "react";
import { call } from "../commands";

/** A popover drawn as glass. */
export const GLASS = "rounded-2xl bg-(--gc-glass) shadow-[var(--gc-sh-panel),var(--gc-edge)] backdrop-blur-[28px]";
/** A popover under its anchor `name`, above it when the window ends first. */
export const anchoredBelow = (name: string): CSSProperties =>
  ({ positionAnchor: name, inset: "auto", top: "anchor(bottom)", left: "anchor(left)", margin: "6px 0", positionTryFallbacks: "flip-block, flip-inline, flip-block flip-inline" }) as CSSProperties;

/** The shot under way: glass panels shown together share it, instead of each shooting the whole screen. */
let taking: Promise<ArrayBuffer> | undefined;
const shoot = () => (taking ??= call("glass_backdrop").finally(() => (taking = undefined)));

type Props = {
  thickness: "standard" | "thick";
  className?: string;
  children: ReactNode;
};

/**
 * Computed glass: the core shoots the screen behind the window (KeenShot's own
 * surfaces are excluded from captures) and this blurs it under a tint.
 * Falls back to the solid fill when the shot fails or the system asks for less transparency.
 */
export function Glass({ thickness, className = "", children }: Props) {
  const root = useRef<HTMLDivElement>(null);
  const previous = useRef<string>(undefined);
  const [backdrop, setBackdrop] = useState<string>();
  const [offset, setOffset] = useState({ left: 0, top: 0 });

  useLayoutEffect(() => {
    const box = root.current!.getBoundingClientRect();
    setOffset({ left: -box.left, top: -box.top });
  }, []);

  useEffect(() => {
    if (matchMedia("(prefers-reduced-transparency: reduce), (prefers-contrast: more)").matches) return;
    let timer = 0;
    const refresh = async () => {
      try {
        const bytes = await shoot();
        setBackdrop((current) => {
          previous.current = current;
          return URL.createObjectURL(new Blob([bytes], { type: "image/bmp" }));
        });
      } catch (error) {
        console.error("glass backdrop failed, using the solid fill:", error);
        setBackdrop(undefined);
      }
    };
    refresh();
    // The shot freezes while the window moves and is retaken once it stops.
    const unlisten = getCurrentWindow().onMoved(() => {
      clearTimeout(timer);
      timer = window.setTimeout(refresh, 60);
    });
    return () => {
      clearTimeout(timer);
      unlisten.then((off) => off());
    };
  }, []);

  return (
    <div
      ref={root}
      className={`gc-glass gc-glass-${thickness} ${className}`}
      data-solid={backdrop ? undefined : ""}
    >
      {backdrop && (
        <img
          className="gc-glass-backdrop"
          style={offset}
          src={backdrop}
          alt=""
          onLoad={() => previous.current && URL.revokeObjectURL(previous.current)}
        />
      )}
      <div className="gc-glass-tint" />
      <div className="relative h-full">{children}</div>
      <div className="gc-glass-edge" />
    </div>
  );
}
