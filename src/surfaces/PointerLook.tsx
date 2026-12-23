import { type PointerLook as Look } from "../commands";
import { t, type Key } from "../i18n";
import { Numeric } from "./ProjectFields";

/** How the pointer drawn again shows, over the whole film. */
export function PointerLook({ look, onChange }: { look: Look; onChange: (look: Look) => void }) {
  const set = (patch: Partial<Look>) => onChange({ ...look, ...patch });
  const check = (label: Key, key: "hide") => (
    <label className="flex items-center gap-2">
      <input type="checkbox" className="size-4 accent-gc-primary" checked={look[key]} onChange={event => set({ [key]: event.target.checked })} />
      {t(label)}
    </label>
  );
  const choose = (label: Key, key: "light" | "steady", names: [Key, Key]) => (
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
        {check("project.pointerHide", "hide")}
      </div>
    </details>
  );
}
