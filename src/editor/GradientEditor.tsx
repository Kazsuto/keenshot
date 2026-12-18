import { useState } from "react";
import { icons } from "../components/icon";
import { type Key, t } from "../i18n";
import { ColorPicker, FIXED } from "./ColorPicker";
import { type CustomFill, type Shape, SHAPES, geometryOf, gradientCss } from "./style";

const SHAPE_LABELS: Record<Shape, Key> = {
  vertical: "style.gradientVertical",
  diagonal: "style.gradientDiagonal",
  radial: "style.gradientRadial",
  corner: "style.gradientCorner",
  conic: "style.gradientConic",
  mesh: "style.gradientMesh",
};
const MIN_STOPS = 2;
const MAX_STOPS = 5;

type Props = {
  value: CustomFill;
  onChange: (fill: CustomFill) => void;
  /** `kept`: already in the user's gradients as it is; `full`: no room left there. */
  keep: "ready" | "kept" | "full";
  onKeep: () => void;
  mine: string[];
  recent: string[];
  onAddMine: (color: string) => void;
};

/** Composes a gradient: a style that places the colours, 2 to 5 colours, and a button to keep it. */
export function GradientEditor({ value, onChange, keep, onKeep, mine, recent, onAddMine }: Props) {
  const [open, setOpen] = useState<number | null>(null);
  const { shape, stops } = value;
  const setStops = (next: string[]) => onChange({ ...value, stops: next });

  return (
    <div className="grid w-[300px] gap-2.5 pt-3 text-[12.5px] font-medium text-gc-ink">
      <div role="radiogroup" aria-label={t("style.gradientShape")} className="grid grid-cols-6 gap-1.5 px-3">
        {SHAPES.map((option) => (
          <button
            key={option}
            role="radio"
            aria-checked={option === shape}
            aria-label={t(SHAPE_LABELS[option])}
            title={t(SHAPE_LABELS[option])}
            onClick={() => onChange({ ...value, shape: option })}
            className={`aspect-square rounded-[7px] shadow-[inset_0_0_0_1px_var(--gc-line)] ${option === shape ? "outline-2 outline-offset-2 outline-(--gc-primary-h)" : "hover:brightness-110"}`}
            style={{ background: gradientCss(geometryOf({ kind: "custom", shape: option, stops })) }}
          />
        ))}
      </div>
      <div className="flex items-center gap-2 px-3">
        {stops.map((color, i) => (
          <span key={i} className="group relative">
            <button
              aria-label={`${t("style.gradientColor")} ${i + 1}`}
              aria-expanded={open === i}
              onClick={() => setOpen(open === i ? null : i)}
              className={`block size-7 rounded-full shadow-[inset_0_0_0_1px_var(--gc-line-2)] ${open === i ? "outline-2 outline-offset-2 outline-(--gc-primary-h)" : ""}`}
              style={{ background: color }}
            />
            {stops.length > MIN_STOPS && (
              <button
                aria-label={t("style.gradientRemoveColor")}
                title={t("style.gradientRemoveColor")}
                onClick={() => {
                  setStops(stops.filter((_, j) => j !== i));
                  setOpen(null);
                }}
                className="absolute -top-2 -right-2 hidden size-5 place-items-center rounded-full bg-gc-bg-2 text-gc-ink shadow-[0_0_0_1px_var(--gc-line)] group-hover:grid"
              >
                {icons.quit}
              </button>
            )}
          </span>
        ))}
        {stops.length < MAX_STOPS && (
          <button
            aria-label={t("style.gradientAddColor")}
            title={t("style.gradientAddColor")}
            onClick={() => {
              setStops([...stops, FIXED.find((color) => !stops.includes(color)) ?? "#ffffff"]);
              setOpen(stops.length);
            }}
            className="grid size-7 place-items-center rounded-full text-[16px] text-gc-muted shadow-[inset_0_0_0_1px_var(--gc-line-2)] hover:bg-gc-fill-h"
          >
            +
          </button>
        )}
      </div>
      {open !== null && stops[open] && (
        <ColorPicker value={stops[open]} mine={mine} recent={recent} onPick={(color) => setStops(stops.map((other, j) => (j === open ? color : other)))} onAddMine={onAddMine} />
      )}
      <div className="px-3 pb-3">
        <button
          onClick={onKeep}
          disabled={keep !== "ready"}
          title={keep === "full" ? t("style.gradientFull") : undefined}
          className="h-7 w-full rounded-full bg-gc-primary text-[12.5px] font-[550] text-white disabled:opacity-40"
        >
          {keep === "kept" ? t("style.gradientKept") : t("style.gradientKeep")}
        </button>
      </div>
    </div>
  );
}
