import { useEffect, useState } from "react";
import { type ScrollOrder, type ScrollState, call, on } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { t } from "../i18n";

/**
 * The control bar of a scrolling capture, under the area: the automatic scroll, down (Enter) or to the right,
 * then cancel (Escape) and done. It never takes the keyboard, nor shows in the image.
 */
export function ScrollBar() {
  const [state, setState] = useState<ScrollState>();

  useEffect(() => {
    const off = on("scroll:state", setState);
    call("scroll_state").then(setState);
    return () => void off.then((stop) => stop());
  }, []);

  const order = (order: ScrollOrder) => call("scroll_do", { order }).catch(console.error);
  const pill = "flex h-[30px] items-center whitespace-nowrap gap-1.5 rounded-full px-3 text-[13px] font-semibold";
  const down = state?.auto && !state.sideways;
  const right = state?.auto && state.sideways;

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="h-full rounded-full">
        <div className="flex h-full items-center gap-1 px-[5px]">
          <button
            aria-pressed={down}
            title={`${t("scroll.auto")} · ${t("key.enter")}`}
            onClick={() => order("auto")}
            className={`${pill} ${down ? "bg-gc-primary text-white" : "text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"}`}
          >
            {icons.scroll}
            {t("scroll.auto")}
          </button>
          <button
            aria-pressed={right}
            aria-label={t("scroll.autoSideways")}
            title={t("scroll.autoSideways")}
            onClick={() => order("auto_sideways")}
            className={`grid size-[30px] place-items-center rounded-full ${right ? "bg-gc-primary text-white" : "text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"}`}
          >
            <span className="-rotate-90">{icons.scroll}</span>
          </button>
          <span className="mx-1 h-[18px] w-px bg-gc-line" />
          <button title={`${t("scroll.cancel")} · ${t("key.escape")}`} onClick={() => order("cancel")} className={`${pill} text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink`}>
            {t("scroll.cancel")}
          </button>
          <button onClick={() => order("done")} className={`${pill} ml-auto bg-gc-primary text-white hover:bg-(--gc-primary-h)`}>
            {icons.check}
            {t("scroll.done")}
          </button>
        </div>
      </Glass>
    </div>
  );
}
