import { type CSSProperties, useRef, useState } from "react";
import { GLASS, anchoredBelow } from "../components/Glass";
import { icons } from "../components/icon";
import { t } from "../i18n";
import { NAME_LENGTH } from "./style";

type Named = { id: string; name: string };

const act = "grid size-7 shrink-0 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink";

/** The looks kept under a name, behind a button that says the one in use: apply one, manage it, or keep the current look. */
export function PresetMenu<P extends Named>({ id, className, label, field, all, active, name, changed, fixed, nameOf = (preset) => preset.name, onApply, onRename, onUpdate, onDuplicate, askRemove, onRemove, onCreate }: {
  /** Of the popover. */
  id: string;
  className: string;
  label: string;
  /** What the field for a new name is called. */
  field: string;
  all: P[];
  active?: string;
  /** Of the one in use. */
  name: string;
  /** The current look is not its own any more. */
  changed: boolean;
  /** The one that can only be applied. */
  fixed?: string;
  nameOf?: (preset: P) => string;
  onApply: (preset: P) => void;
  onRename: (preset: P, name: string) => void;
  onUpdate?: (preset: P) => void;
  /** Gives the copy, whose name can then be typed. */
  onDuplicate?: (preset: P) => Promise<P | undefined>;
  /** The question asked before one is removed. */
  askRemove?: (preset: P) => string;
  onRemove: (preset: P) => void;
  onCreate: (name: string) => void;
}) {
  const [made, setMade] = useState("");
  const [renaming, setRenaming] = useState<Named | null>(null);
  const [doomed, setDoomed] = useState<string>();
  /** Escape leaves the name as it was. */
  const dropped = useRef(false);
  const anchor = `--${id}`;
  const rename = (preset: P) => {
    const named = renaming?.name.trim().slice(0, NAME_LENGTH);
    if (named && !dropped.current) onRename(preset, named);
    dropped.current = false;
    setRenaming(null);
  };
  const remove = (preset: P) => {
    setDoomed(undefined);
    onRemove(preset);
  };
  return (
    <div className="flex items-center gap-1.5">
      <button
        popoverTarget={id}
        title={label}
        style={{ anchorName: anchor } as CSSProperties}
        className="flex h-8 min-w-0 flex-1 items-center gap-2 rounded-lg bg-gc-fill px-2.5 text-left shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"
      >
        <span className="truncate">{name}</span>
        {changed && <span className="shrink-0 text-[11.5px] text-gc-muted">· {t("style.modified")}</span>}
        <span className="ml-auto shrink-0 text-gc-muted">{icons.chevron}</span>
      </button>
      <div id={id} popover="auto" role="menu" style={anchoredBelow(anchor)} onToggle={(event) => { if (event.newState === "closed") setDoomed(undefined); }} className={`${className} p-[5px] ${GLASS}`}>
        {/* Half of the window at most with the form, so that it opens above or below. The margin leaves room for the focus ring. */}
        <div className="-m-1 max-h-[calc(50vh-100px)] overflow-y-auto p-1">
          {all.map((preset) => doomed === preset.id ? (
            <div
              key={preset.id}
              role="group"
              aria-label={t("style.delete")}
              className="grid gap-1.5 rounded-[7px] bg-gc-fill p-2"
              onKeyDown={(event) => {
                if (event.key !== "Escape") return;
                event.preventDefault();
                event.stopPropagation();
                setDoomed(undefined);
              }}
            >
              <p>{askRemove?.(preset)}</p>
              <div className="flex gap-1.5">
                <button autoFocus onClick={() => setDoomed(undefined)} className="h-7 rounded-lg bg-gc-fill px-2.5 hover:bg-gc-fill-h">{t("project.cancel")}</button>
                <button onClick={() => remove(preset)} className="h-7 rounded-lg bg-gc-fill px-2.5 text-gc-record hover:bg-gc-fill-h">{t("style.delete")}</button>
              </div>
            </div>
          ) : (
            <div key={preset.id} className="flex items-center gap-0.5">
              {renaming?.id === preset.id ? (
                <input
                  autoFocus
                  aria-label={t("style.rename")}
                  maxLength={NAME_LENGTH}
                  value={renaming.name}
                  onChange={(event) => setRenaming({ ...renaming, name: event.target.value })}
                  onKeyDown={(event) => {
                    event.stopPropagation();
                    if (event.key === "Escape") {
                      event.preventDefault();
                      dropped.current = true;
                    }
                    // Leaving the field ends it.
                    if (event.key === "Enter" || event.key === "Escape") event.currentTarget.blur();
                  }}
                  onBlur={() => rename(preset)}
                  className="h-7 min-w-0 flex-1 rounded-[7px] bg-gc-fill px-2 text-[13px]"
                />
              ) : (
                <button
                  role="menuitemradio"
                  aria-checked={preset.id === active}
                  popoverTarget={id}
                  popoverTargetAction="hide"
                  onClick={() => onApply(preset)}
                  className="flex h-7 min-w-0 flex-1 items-center gap-2 rounded-[7px] px-[9px] text-left hover:bg-gc-primary hover:text-white"
                >
                  <span className="truncate">{nameOf(preset)}</span>
                  {preset.id === active && <span className="ml-auto">✓</span>}
                </button>
              )}
              {preset.id !== fixed && (
                <>
                  <button aria-label={`${t("style.rename")} · ${preset.name}`} title={t("style.rename")} onClick={() => setRenaming({ id: preset.id, name: preset.name })} className={act}>
                    {icons.pencil}
                  </button>
                  {onUpdate && <button aria-label={`${t("style.update")} · ${preset.name}`} title={t("style.update")} onClick={() => onUpdate(preset)} className={act}>
                    {icons.save}
                  </button>}
                  {onDuplicate && <button aria-label={`${t("project.duplicate")} · ${preset.name}`} title={t("project.duplicate")} onClick={() => void onDuplicate(preset).then((copy) => copy && setRenaming({ id: copy.id, name: copy.name }))} className={act}>
                    {icons.copy}
                  </button>}
                  <button aria-label={`${t("style.delete")} · ${preset.name}`} title={t("style.delete")} onClick={() => askRemove ? setDoomed(preset.id) : remove(preset)} className={act.replace("hover:text-gc-ink", "hover:text-gc-record")}>
                    {icons.trash}
                  </button>
                </>
              )}
            </div>
          ))}
        </div>
        {all.length > 0 && <hr className="mx-[9px] my-[5px] h-px border-0 bg-gc-line" />}
        <form
          className="flex items-center gap-1.5 p-1"
          onSubmit={(event) => {
            event.preventDefault();
            const named = made.trim().slice(0, NAME_LENGTH);
            if (!named) return;
            onCreate(named);
            setMade("");
          }}
        >
          <input
            aria-label={field}
            placeholder={field}
            maxLength={NAME_LENGTH}
            value={made}
            onChange={(event) => setMade(event.target.value.slice(0, NAME_LENGTH))}
            onKeyDown={(event) => event.stopPropagation()}
            className="h-7 min-w-0 flex-1 rounded-lg bg-gc-fill px-2 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)]"
          />
          <button type="submit" disabled={!made.trim()} className="h-7 rounded-lg bg-gc-primary px-2.5 text-[12.5px] font-[550] text-white disabled:opacity-40">
            {t("style.save")}
          </button>
        </form>
      </div>
    </div>
  );
}
