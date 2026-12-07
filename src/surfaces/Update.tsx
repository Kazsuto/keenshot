import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { type UpdateState, call } from "../commands";
import { Glass } from "../components/Glass";
import { CloseButton, icons } from "../components/icon";
import { locale, t } from "../i18n";

const close = () => getCurrentWindow().close();

/** The card by the clock that says a new version is out, once per launch: its number, the first items of its
 * release notes, and the download. It waits for an answer. Keep `open_update` in surfaces.rs at its height. */
export function Update() {
  const [state, setState] = useState<UpdateState>();
  useEffect(() => void call("updates_state").then(setState), []);
  const update = state?.available;
  if (!update) return null;
  // In the language of the labels, read at each render: a change of language moves both together.
  const notes = locale === "fr" && update.french.length > 0 ? update.french : update.notes;
  const get = () => call("updates_get").catch(console.error).finally(close);

  const button = "h-7 shrink-0 rounded-lg px-3 text-[13px] transition-[background,scale] duration-150 ease-gc active:scale-[.96]";
  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="gc-enter h-full rounded-[14px]">
        <section role="status" aria-labelledby="update-title" className="flex h-full flex-col px-4 pt-3.5 pb-4 text-[13px] leading-[19px]">
          <div className="flex h-[22px] items-center gap-2.5">
            <span className="grid size-[22px] flex-none place-items-center rounded-full bg-gc-primary text-white">{icons.save}</span>
            <h1 id="update-title" className="flex-1 text-[14px] font-semibold">
              {t("update.title").replace("{version}", update.version)}
            </h1>
            <CloseButton />
          </div>
          <p className="mt-1 pl-8 text-gc-ink-2">
            {t("update.current").replace("{version}", state.current)}
            {notes.length > 0 && ` ${t("update.news")}`}
          </p>
          {notes.length > 0 && (
            <ul className="mt-2.5 min-h-0 list-disc overflow-hidden pl-[50px] text-gc-ink-2 marker:text-gc-muted">
              {notes.map((note) => (
                // The clamp on an inner span: on the item itself it would drop the bullet.
                <li key={note}>
                  <span className="line-clamp-2">{note}</span>
                </li>
              ))}
            </ul>
          )}
          <div className="mt-auto flex gap-2 pt-3 pl-8">
            <button onClick={get} className={`${button} bg-gc-primary font-semibold text-white hover:bg-(--gc-primary-h)`}>
              {t("update.get").replace("{version}", update.version)}
            </button>
            <button onClick={close} className={`${button} bg-gc-fill shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h`}>
              {t("update.later")}
            </button>
          </div>
        </section>
      </Glass>
    </div>
  );
}
