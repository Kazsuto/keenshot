import type { ReactNode } from "react";
import { icons } from "../components/icon";
import { DRAW_TOOLS, type DrawTool, type Pen } from "../editor/board";
import { type Key, t } from "../i18n";

const LABELS: Record<DrawTool, Key> = {
  select: "project.drawSelect", pencil: "editor.pencil", hl: "editor.hl", arrow: "editor.arrow", rect: "editor.rect", rectf: "editor.rectf", ell: "editor.ell", ellf: "editor.ellf", text: "editor.text",
  count: "editor.count", zoom: "editor.loupe", spot: "editor.spot", mask: "project.mosaic",
};
const COLORS: [string, Key][] = [
  ["#ff453a", "project.red"], ["#ff9f0a", "project.orange"], ["#ffd60a", "project.yellow"], ["#30d158", "project.green"], ["#0a84ff", "project.blue"], ["#ffffff", "project.white"],
];
const SIZES: Key[] = ["project.thin", "project.medium", "project.thick"];

/** The colours of a drawing, and of what shows a click. */
export function Colors({ value, disabled, tip, onPick }: { value: string; disabled?: boolean; tip: (text: string) => object; onPick: (color: string) => void }) {
  return (
    <div role="group" aria-label={t("editor.color")} className="flex justify-center gap-0.5">
      {COLORS.map(([color, name]) => (
        <button key={color} className="grid size-6 place-items-center rounded-lg hover:bg-gc-fill-h disabled:pointer-events-none disabled:opacity-40" disabled={disabled} aria-pressed={value === color} {...tip(t(name))}
          onClick={() => onPick(color)}>
          <i className={`size-4 rounded-full shadow-[inset_0_0_0_1px_var(--gc-line-2)] ${value === color ? "outline-2 outline-offset-1 outline-gc-primary" : ""}`} style={{ background: color }} />
        </button>
      ))}
    </div>
  );
}

/** The drawing tools of a take, or all those of a project. `tip` says what a button does. */
export function DrawTools({ tools = DRAW_TOOLS, pen, on, disabled, tip, onPen, onPaste, children }: {
  /** The pen is in hand: its tool shows as pressed. */
  on: boolean; tools?: readonly DrawTool[]; pen: Pen; disabled?: boolean; tip: (text: string) => object; onPen: (pen: Pen) => void; onPaste: () => void; children?: ReactNode;
}) {
  const button = "grid size-7 place-items-center rounded-lg text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink aria-pressed:bg-gc-primary aria-pressed:text-white disabled:pointer-events-none disabled:opacity-40";
  return (
    <>
      <div role="group" aria-label={t("project.tools")} className="flex flex-wrap justify-center gap-0.5">
        {tools.map((tool) => (
          <button key={tool} className={button} disabled={disabled} aria-pressed={on && pen.tool === tool} {...tip(t(LABELS[tool]))} onClick={() => onPen({ ...pen, tool })}>{icons[tool === "zoom" ? "loupe" : tool]}</button>
        ))}
        <button className={button} disabled={disabled} {...tip(t("project.drawPaste"))} onClick={onPaste}>{icons.image}</button>
      </div>
      <Colors value={pen.color} disabled={disabled} tip={tip} onPick={color => onPen({ ...pen, color })} />
      <div role="group" aria-label={t("editor.size")} className="flex justify-center gap-0.5">
        {SIZES.map((name, i) => (
          <button key={name} className={button} disabled={disabled} aria-pressed={pen.size === i + 1} {...tip(t(name))} onClick={() => onPen({ ...pen, size: i + 1 })}>
            <i className="rounded-full bg-current" style={{ width: 4 + 4 * i, height: 4 + 4 * i }} />
          </button>
        ))}
      </div>
      {children}
    </>
  );
}
