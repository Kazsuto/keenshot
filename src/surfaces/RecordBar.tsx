import { useEffect, useState } from "react";
import { type RecordAction, type RecordState, call } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { useOn } from "../hooks";
import { t } from "../i18n";

/** Minutes and seconds of a duration, 01:07, and its tenths when asked: 01:07.4. */
export const clock = (ms: number, tenths = false) => {
  const seconds = Math.floor(ms / 1000);
  const text = `${String(Math.floor(seconds / 60)).padStart(2, "0")}:${String(seconds % 60).padStart(2, "0")}`;
  return tenths ? `${text}.${Math.floor(ms / 100) % 10}` : text;
};

/**
 * The control bar of a recording: stop next to the time, pause or resume, restart, abandon, and a handle to
 * move it. It never shows in the recording: like every surface, it is left out of screen captures. Restart and
 * abandon ask first, in the bar itself.
 */
export function RecordBar() {
  const [state, setState] = useState<RecordState>();
  const [asking, setAsking] = useState<"restart" | "abandon">();

  useOn("record:state", setState);
  useEffect(() => void call("record_state").then(setState), []);

  const act = (action: RecordAction) => {
    setAsking(undefined);
    call("record_do", { action }).catch(console.error);
  };
  const ctl = "grid size-[30px] place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink";

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="h-full rounded-full">
        <div className="flex h-full items-center gap-1 px-[5px]">
          {state?.converting ? (
            <span role="status" className="flex items-center gap-2 px-3 text-[13px] font-[550]">
              <span className="size-2.5 animate-pulse rounded-full bg-gc-record" />
              {t(state.gif ? "record.makingGif" : "record.making")}
            </span>
          ) : asking ? (
            <>
              <span className="px-2.5 text-[13px] font-[550]">{t(asking === "restart" ? "record.restartAsk" : "record.abandonAsk")}</span>
              <button className="h-[30px] rounded-full bg-gc-record px-3 text-[13px] font-semibold text-white" onClick={() => act(asking)}>
                {t(asking === "restart" ? "record.restart" : "record.abandon")}
              </button>
              <button className={ctl} aria-label={t("record.keep")} title={t("record.keep")} onClick={() => setAsking(undefined)}>
                {icons.quit}
              </button>
            </>
          ) : (
            <>
              <button
                title={t("record.stop")}
                onClick={() => act("stop")}
                className={`flex h-[30px] items-center gap-2 rounded-full pr-3 pl-2.5 font-mono text-[13px] font-medium tabular-nums ${state?.paused ? "bg-gc-fill-h text-gc-ink" : "bg-gc-record text-white"}`}
              >
                <i className={`block size-2.5 ${state?.paused ? "rounded-full bg-gc-record" : "rounded-[2px] bg-white"}`} />
                {clock(state?.elapsedMs ?? 0)}
              </button>
              <button
                className={ctl}
                aria-label={t(state?.paused ? "record.resume" : "record.pause")}
                title={t(state?.paused ? "record.resume" : "record.pause")}
                onClick={() => act("pause")}
              >
                {state?.paused ? icons.play : icons.pause}
              </button>
              <button className={ctl} aria-label={t("record.restart")} title={t("record.restart")} onClick={() => setAsking("restart")}>
                {icons.restart}
              </button>
              <button className={ctl} aria-label={t("record.abandon")} title={t("record.abandon")} onClick={() => setAsking("abandon")}>
                {icons.trash}
              </button>
              <span data-tauri-drag-region className={`${ctl} cursor-grab`} title={t("record.move")}>
                <span className="pointer-events-none">{icons.grip}</span>
              </span>
            </>
          )}
        </div>
      </Glass>
    </div>
  );
}
