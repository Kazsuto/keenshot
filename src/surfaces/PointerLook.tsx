import { type PointerLook as Look } from "../commands";
import { t, type Key } from "../i18n";
import { Colors } from "./DrawTools";
import { Numeric } from "./ProjectFields";

export const hex = (color: Look["color"]) => "#" + color.map(value => value.toString(16).padStart(2, "0")).join("");
/** Its red, green and blue, whatever its opacity. */
export const rgb = (color: string) => [1, 3, 5].map(i => parseInt(color.slice(i, i + 2), 16)) as Look["color"];

/** How the pointer drawn again shows, over the whole film. */
export function PointerLook({ look, onChange }: { look: Look; onChange: (look: Look) => void }) {
  const set = (patch: Partial<Look>) => onChange({ ...look, ...patch });
  const check = (label: Key, key: "hide" | "press" | "halo" | "wave" | "click") => (
    <label className="flex items-center gap-2">
      <input type="checkbox" className="size-4 accent-gc-primary" checked={look[key]} onChange={event => set({ [key]: event.target.checked })} />
      {t(label)}
    </label>
  );
  const choose = (label: Key, key: "light" | "steady" | "eased", names: [Key, Key]) => (
    <label className="flex items-center justify-between gap-1">{t(label)}
      <select className="rounded-md bg-gc-fill px-2 py-1" value={Number(look[key])} onChange={event => set({ [key]: event.target.value === "1" })}>
        {names.map((name, value) => <option key={name} value={value}>{t(name)}</option>)}
      </select>
    </label>
  );
  return (
    <details className="border-t border-gc-line pt-2">
      <summary className="font-bold">{t("project.pointer")}</summary>
      <div className="mt-2 flex flex-col gap-2">
        {choose("project.pointerStyle", "light", ["project.pointerDark", "project.pointerLight"])}
        <Numeric label={t("project.pointerSize")} value={look.size} min={25} max={400} commit={size => set({ size })} />
        {choose("project.pointerMotion", "steady", ["project.pointerNatural", "project.pointerSteady"])}
        <Numeric label={t("project.pointerSmoothing")} value={look.smoothing} min={0} max={100} commit={smoothing => set({ smoothing })} />
        <Numeric label={t("project.pointerBlur")} value={look.blur} min={0} max={100} commit={blur => set({ blur })} />
        {check("project.pointerHide", "hide")}
        {check("project.pointerPress", "press")}
        {check("project.pointerHalo", "halo")}
        {check("project.pointerWave", "wave")}
        {look.wave && <>
          <Numeric label={t("project.pointerDuration")} value={look.duration} min={100} max={2000} commit={duration => set({ duration })} />
          {choose("project.pointerCurve", "eased", ["project.pointerEven", "project.pointerEased"])}
        </>}
        {(look.halo || look.wave) && <div className="flex items-center justify-between gap-1">{t("editor.color")}
          <Colors value={hex(look.color)} tip={name => ({ "aria-label": name, title: name })}
            onPick={color => set({ color: rgb(color) })} />
        </div>}
        {check("project.pointerClick", "click")}
      </div>
    </details>
  );
}
