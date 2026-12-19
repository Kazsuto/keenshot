import { type PointerEvent, useEffect, useRef, useState } from "react";
import { icons } from "../components/icon";
import { t } from "../i18n";

/** The fixed palette, in the order the style gives. */
export const FIXED = ["#161618", "#ff3b30", "#ff9500", "#ffe14d", "#30d158", "#0d44e8", "#8b5cf6", "#ff4f8b", "#ffffff"];
export const MINE = 10;
export const RECENT = 6;

/** The web view's eyedropper (Chromium), which TypeScript's DOM types do not know yet. */
declare const EyeDropper: { new (): { open(): Promise<{ sRGBHex: string }> } };

/** A colour is `#rrggbb`, followed by its opacity `aa` when it is not opaque. */
export const rgbOf = (color: string) => color.slice(0, 7).toLowerCase();
export const alphaOf = (color: string) => (color.length > 7 ? parseInt(color.slice(7, 9), 16) / 255 : 1);
export const withAlpha = (rgb: string, alpha: number) =>
  alpha >= 1 ? rgb : rgb + Math.round(Math.max(0, alpha) * 255).toString(16).padStart(2, "0");

/** Reads `abc`, `#abc`, `aabbcc` or `#aabbcc`; anything else is not a colour. */
export function parseHex(text: string) {
  const hex = text.trim().replace(/^#/, "").toLowerCase();
  if (/^[0-9a-f]{3}$/.test(hex)) return `#${[...hex].map((c) => c + c).join("")}`;
  return /^[0-9a-f]{6}$/.test(hex) ? `#${hex}` : null;
}

function toHsv(rgb: string) {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(rgb.slice(i, i + 2), 16) / 255);
  const [max, min] = [Math.max(r, g, b), Math.min(r, g, b)];
  const d = max - min;
  const h = !d ? 0 : max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return { h: (h * 60 + 360) % 360, s: max ? d / max : 0, v: max };
}

function toRgb(h: number, s: number, v: number) {
  const f = (n: number) => {
    const k = (n + h / 60) % 6;
    return v - v * s * Math.max(0, Math.min(k, 4 - k, 1));
  };
  return `#${[f(5), f(3), f(1)].map((x) => Math.round(x * 255).toString(16).padStart(2, "0")).join("")}`;
}

type Props = {
  value: string;
  mine: string[];
  recent: string[];
  /** `final` once the gesture ends: a click, the end of a drag, a code typed. */
  onPick: (color: string, final: boolean) => void;
  onAddMine: (color: string) => void;
};

const swatch = "size-[18px] rounded-full shadow-[inset_0_0_0_1px_var(--gc-line-2)]";

/** The colour of the selected annotation: the fixed palette, the user's colours, the recent ones, any colour and its opacity. */
export function ColorPicker({ value, mine, recent, onPick, onAddMine }: Props) {
  const rgb = rgbOf(value);
  const alpha = alphaOf(value);
  const [hsv, setHsv] = useState(() => toHsv(rgb));
  const [code, setCode] = useState(rgb.slice(1).toUpperCase());
  const area = useRef<HTMLDivElement>(null);

  // Follows a colour chosen elsewhere, keeping the hue of a grey.
  useEffect(() => {
    setCode(rgb.slice(1).toUpperCase());
    setHsv((now) => {
      if (toRgb(now.h, now.s, now.v) === rgb) return now;
      const next = toHsv(rgb);
      return next.s ? next : { ...next, h: now.h };
    });
  }, [rgb]);

  const pick = (next: string, final: boolean) => onPick(withAlpha(next, alpha), final);
  /** The colour of any point of the screen, through the web view's own eyedropper; Escape gives up. */
  const eyedrop = () =>
    new EyeDropper().open().then(
      ({ sRGBHex }) => {
        const read = parseHex(sRGBHex);
        if (read) pick(read, true);
      },
      () => undefined,
    );
  const onArea = (event: PointerEvent, final: boolean) => {
    const box = area.current!.getBoundingClientRect();
    const s = Math.min(Math.max((event.clientX - box.left) / box.width, 0), 1);
    const v = 1 - Math.min(Math.max((event.clientY - box.top) / box.height, 0), 1);
    setHsv({ ...hsv, s, v });
    pick(toRgb(hsv.h, s, v), final);
  };
  const dot = (color: string) => (
    <button
      key={color}
      aria-label={color}
      aria-pressed={rgbOf(color) === rgb}
      onClick={() => pick(rgbOf(color), true)}
      className={`${swatch} ${rgbOf(color) === rgb ? "shadow-[0_0_0_2px_var(--gc-bg-2),0_0_0_4px_var(--gc-ink)]" : ""}`}
      style={{ background: color }}
    />
  );

  return (
    <div className="flex w-[300px] gap-3 p-3 text-left text-gc-ink">
      <div className="grid content-start gap-[7px]">{FIXED.map((color) => dot(color))}</div>
      <div className="grid min-w-0 flex-1 content-start gap-2.5">
        <div
          ref={area}
          role="slider"
          aria-label={t("editor.shade")}
          aria-valuenow={Math.round(hsv.s * 100)}
          tabIndex={0}
          className="relative h-[116px] cursor-crosshair touch-none rounded-[10px]"
          style={{ background: `linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, hsl(${hsv.h} 100% 50%))` }}
          onPointerDown={(event) => {
            event.currentTarget.setPointerCapture(event.pointerId);
            onArea(event, false);
          }}
          onPointerMove={(event) => event.buttons && onArea(event, false)}
          onPointerUp={(event) => onArea(event, true)}
        >
          <span
            className="pointer-events-none absolute size-3 -translate-1/2 rounded-full border-2 border-white shadow-[0_0_0_1px_rgba(0,0,0,.4)]"
            style={{ left: `${hsv.s * 100}%`, top: `${(1 - hsv.v) * 100}%` }}
          />
        </div>
        <input
          type="range"
          min={0}
          max={359}
          aria-label={t("editor.hue")}
          value={Math.round(hsv.h)}
          onChange={(event) => {
            const h = Number(event.target.value);
            setHsv({ ...hsv, h });
            pick(toRgb(h, hsv.s, hsv.v), false);
          }}
          onPointerUp={() => pick(toRgb(hsv.h, hsv.s, hsv.v), true)}
          onKeyUp={() => pick(toRgb(hsv.h, hsv.s, hsv.v), true)}
          className="gc-hue h-2.5 w-full"
        />
        <div className="flex items-center gap-2">
          <span className="font-mono text-[12px] text-gc-muted">#</span>
          <input
            aria-label={t("editor.hex")}
            value={code}
            maxLength={7}
            spellCheck={false}
            onChange={(event) => setCode(event.target.value)}
            onKeyDown={(event) => {
              if (event.key !== "Enter") return;
              const parsed = parseHex(code);
              if (parsed) pick(parsed, true);
            }}
            onBlur={() => {
              const parsed = parseHex(code);
              if (parsed && parsed !== rgb) pick(parsed, true);
              else setCode(rgb.slice(1).toUpperCase());
            }}
            className="h-7 min-w-0 flex-1 rounded-lg bg-gc-fill px-2 font-mono text-[12px] text-gc-ink uppercase shadow-[inset_0_0_0_1px_var(--gc-line)]"
          />
          {"EyeDropper" in window && (
            <button
              aria-label={t("editor.eyedropper")}
              title={t("editor.eyedropper")}
              onClick={eyedrop}
              className="grid size-7 shrink-0 place-items-center rounded-lg bg-gc-fill text-gc-ink-2 shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h hover:text-gc-ink"
            >
              {icons.picker}
            </button>
          )}
        </div>
        <label className="flex items-center gap-2 text-[12px] text-gc-muted">
          {t("editor.opacity")}
          <input
            type="range"
            min={10}
            max={100}
            aria-label={t("editor.opacity")}
            value={Math.round(alpha * 100)}
            onChange={(event) => onPick(withAlpha(rgb, Number(event.target.value) / 100), false)}
            onPointerUp={(event) => onPick(withAlpha(rgb, Number(event.currentTarget.value) / 100), true)}
            onKeyUp={(event) => onPick(withAlpha(rgb, Number(event.currentTarget.value) / 100), true)}
            className="min-w-0 flex-1 accent-(--gc-primary-h)"
          />
          <output className="w-8 text-right font-mono tabular-nums">{Math.round(alpha * 100)}</output>
        </label>
        <div className="flex flex-wrap items-center gap-[7px] text-[12px] text-gc-muted">
          {t("editor.recent")}
          {Array.from({ length: RECENT }, (_, i) =>
            recent[i] ? dot(recent[i]) : <i key={i} className={`${swatch} border border-dashed border-(--gc-line-2) shadow-none`} />,
          )}
        </div>
        {mine.length > 0 && (
          <div className="flex flex-wrap items-center gap-[7px] text-[12px] text-gc-muted">
            {t("editor.mine")}
            {mine.map((color) => dot(color))}
          </div>
        )}
        <button
          onClick={() => onAddMine(value)}
          disabled={mine.includes(value)}
          className="h-7 w-full rounded-full bg-gc-fill text-[12.5px] font-[550] text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line)] enabled:hover:bg-gc-fill-h disabled:opacity-40"
        >
          {t("editor.addMine")}
        </button>
      </div>
    </div>
  );
}
