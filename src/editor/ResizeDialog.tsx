import { useState } from "react";
import { icons } from "../components/icon";
import { t } from "../i18n";
import { clamp } from "./annotations";
import { MAX_SIDE } from "./transform";

type Props = {
  width: number;
  height: number;
  onApply: (width: number, height: number, flat: boolean) => void;
  onCancel: () => void;
};

/** The image's new size, in pixels or in percent, its proportions kept while the lock is closed. */
export function ResizeDialog({ width, height, onApply, onCancel }: Props) {
  // The fields hold what was typed, in the unit shown; pixels are worked out when the dialog is sent.
  const [typed, setTyped] = useState({ w: width, h: height });
  const [unit, setUnit] = useState<"px" | "%">("px");
  const [linked, setLinked] = useState(true);
  const [flat, setFlat] = useState(false);
  const px = (value: number, whole: number) => clamp(Math.round(unit === "px" ? value : (value / 100) * whole), 1, MAX_SIDE);
  const [w, h] = [px(typed.w, width), px(typed.h, height)];
  const set = (side: "w" | "h", value: number) => {
    if (!(value > 0)) return;
    // Linked: in percent both sides take the same share; in pixels the other side follows the proportions.
    const other = unit === "%" ? value : side === "w" ? (value * height) / width : (value * width) / height;
    const follow = !linked ? (side === "w" ? typed.h : typed.w) : unit === "px" ? Math.round(other) : Math.round(other * 10) / 10;
    setTyped(side === "w" ? { w: value, h: follow } : { w: follow, h: value });
  };
  const switchUnit = (next: "px" | "%") => {
    setUnit(next);
    setTyped(next === "px" ? { w, h } : { w: Math.round((w / width) * 1000) / 10, h: Math.round((h / height) * 1000) / 10 });
  };
  const field = "h-7 w-[64px] rounded-lg bg-gc-fill px-1.5 font-mono text-[12px] text-gc-ink tabular-nums";
  const button = "h-7 rounded-full px-3 text-[13px] font-[550]";
  return (
    <form
      className="grid w-[268px] gap-3 p-3.5 text-[13px] text-gc-ink"
      onSubmit={(event) => {
        event.preventDefault();
        onApply(w, h, flat);
      }}
    >
      <b className="font-[650]">{t("editor.imageSize")}</b>
      <div className="flex items-center gap-1.5">
        <input type="number" min={1} aria-label={t("editor.width")} value={typed.w} onChange={(event) => set("w", Number(event.target.value))} className={field} />
        <button
          type="button"
          aria-pressed={linked}
          aria-label={t("editor.linked")}
          title={t("editor.linked")}
          onClick={() => setLinked(!linked)}
          className={`grid size-7 place-items-center rounded-full ${linked ? "bg-gc-primary text-white" : "text-gc-ink-2 hover:bg-gc-fill-h"}`}
        >
          {icons.lock}
        </button>
        <input type="number" min={1} aria-label={t("editor.height")} value={typed.h} onChange={(event) => set("h", Number(event.target.value))} className={field} />
        <select aria-label={t("editor.unit")} value={unit} onChange={(event) => switchUnit(event.target.value as "px" | "%")} className="h-7 rounded-lg bg-gc-fill px-1.5 text-[12px] text-gc-ink">
          <option value="px">px</option>
          <option value="%">%</option>
        </select>
      </div>
      <label className="flex items-start gap-2" title={t("editor.flattenHint")}>
        <input type="checkbox" checked={flat} onChange={(event) => setFlat(event.target.checked)} className="mt-0.5 accent-(--gc-primary-h)" />
        <span>
          {t("editor.flatten")}
          {flat && <span className="block text-[12px] text-gc-muted">{t("editor.flattenHint")}</span>}
        </span>
      </label>
      <div className="flex justify-end gap-2">
        <button
          type="button"
          onClick={() => {
            setTyped(unit === "px" ? { w: width, h: height } : { w: 100, h: 100 });
            onCancel();
          }}
          className={`${button} bg-gc-fill text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h`}
        >
          {t("editor.cancel")}
        </button>
        <button type="submit" disabled={w === width && h === height && !flat} className={`${button} bg-gc-primary text-white enabled:hover:bg-(--gc-primary-h) disabled:opacity-40`}>
          {t("editor.resize")}
        </button>
      </div>
    </form>
  );
}
