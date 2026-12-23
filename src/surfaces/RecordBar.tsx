import { useEffect, useRef, useState } from "react";
import { Contained, InputLevel } from "./ProjectRecording";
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
  const [confirm, setConfirm] = useState(false);
  const erase = useRef<HTMLButtonElement>(null);
  const project = state?.project;
  const inProject = !!project;
  useEffect(() => {
    if (!inProject) return;
    const pulse = () => call("project_control", { action: "ready" }).catch(console.error);
    void pulse();
    const timer = setInterval(pulse, 200);
    return () => clearInterval(timer);
  }, [inProject]);

  useOn("record:state", setState);
  useEffect(() => void call("record_state").then(setState), []);

  const live = !!state?.recording && !state.paused;
  const apps = project?.levels.apps ?? [];
  const picture = project?.picture;
  // Without the window, or once nothing can be written, the take can only be kept: the line below says why.
  const stuck = project?.interrupted === "closed" || project?.interrupted === "failed";
  const kept = !!project && (!state?.recording || stuck || project.interrupted === "hidden");
  useEffect(() => {
    if (kept) setAsking((asked) => (asked === "restart" ? undefined : asked));
  }, [kept]);
  const act = (action: RecordAction) => {
    setAsking(undefined);
    call("record_do", { action }).catch(console.error);
  };
  const ctl = "grid size-[30px] place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink disabled:pointer-events-none disabled:opacity-40";

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className={project ? "h-full rounded-[18px]" : "h-full rounded-full"}>
        <div className={`flex items-center gap-1 px-[5px] ${project ? "h-10" : "h-full"}`}>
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
                aria-label={t("record.stop")}
                onClick={() => act("stop")}
                className={`flex h-[30px] items-center gap-2 rounded-full pr-3 pl-2.5 font-mono text-[13px] font-medium tabular-nums ${state?.paused ? "bg-gc-fill-h text-gc-ink" : "bg-gc-record text-white"}`}
              >
                <i className={`block size-2.5 ${state?.paused ? "rounded-full bg-gc-record" : "rounded-[2px] bg-white"}`} />
                {clock(state?.elapsedMs ?? 0)}
              </button>
              <button
                className={ctl}
                disabled={!!project && (!state?.recording || stuck)}
                aria-label={t(state?.paused ? "record.resume" : "record.pause")}
                title={t(state?.paused ? "record.resume" : "record.pause")}
                onClick={() => act("pause")}
              >
                {state?.paused ? icons.play : icons.pause}
              </button>
              <button disabled={kept} className={ctl} aria-label={t("record.restart")} title={t("record.restart")} onClick={() => setAsking("restart")}>
                {icons.restart}
              </button>
              <button className={ctl} aria-label={t("record.abandon")} title={t("record.abandon")} onClick={() => setAsking("abandon")}>
                {icons.trash}
              </button>
              <span data-tauri-drag-region className={`${ctl} cursor-grab`} title={t("record.move")}>
                <span className="pointer-events-none">{icons.grip}</span>
              </span>
              {project && (
                <div className="ml-auto flex items-center gap-2 text-xs font-semibold">
                  {project.countdown > 0 && <span>{t("project.countdown").replace("{n}", String(project.countdown))}</span>}
                  {project.gestures && state?.recording ? (
                    <button className="rounded-full bg-gc-fill px-3 py-1.5 hover:bg-gc-fill-h"
                      onClick={() => call("project_control", { action: "disable" }).catch(console.error)}>{t("project.disable")}</button>
                  ) : <span>{t(project.erased ? "project.erased" : project.gestures ? "project.on" : "project.off")}</span>}
                  {state?.recording && !project.erased && <button ref={erase} className="rounded-full bg-gc-fill px-3 py-1.5 hover:bg-gc-fill-h"
                    onClick={() => setConfirm(true)}>{t("project.erase")}</button>}
                </div>
              )}
            </>
          )}
        </div>
        {project && !state?.converting && (
          <div className={`flex ${["h-11", "h-16", "h-20", "h-24"][apps.length]} flex-col items-center justify-center gap-0.5 text-xs`} role="status">
            {confirm ? (
              <div className="flex items-center gap-2" onKeyDown={(e) => {
                if (e.key === "Escape") { setConfirm(false); erase.current?.focus(); }
              }}>
                {t("project.eraseAsk")}
                <button autoFocus className="rounded-full bg-gc-fill px-2 py-1" onClick={() => { setConfirm(false); erase.current?.focus(); }}>{t("project.cancel")}</button>
                <button className="rounded-full bg-gc-record px-2 py-1 text-white" onClick={() => {
                  setConfirm(false);
                  call("project_control", { action: "erase" }).catch(console.error);
                }}>{t("project.erase")}</button>
              </div>
            ) : (
              <>
                <div className="flex items-center gap-3 max-w-full px-3">
                  <strong>{t("project.title")}</strong>
                  {project.mic && <InputLevel name={t("record.mic")} value={project.levels.mic} missing={live} compact={apps.length > 0} />}
                  {project.system && !apps.length && <InputLevel name={t("record.system")} value={project.levels.system} missing={live} />}
                  {apps.map((app, index) => <InputLevel key={index} name={app.name} value={app.level} missing={live} compact />)}
                  {!project.mic && !project.system && t("project.silent")}
                  {!apps.length && t(project.gestures ? "project.on" : "project.off")}
                </div>
                {apps.map((app, index) => <Contained key={index} app={app} />)}
                {/* One line: what asks for an action takes the place of the measures. */}
                {project.interrupted ? <span role="alert" className="text-gc-warn">{t(`project.paused.${project.interrupted}`)}</span>
                  : project.eraseFailed ? <span role="alert" className="text-gc-warn">{t("project.eraseFailed")}</span>
                  : project.cropped ? <span role="alert" className="text-gc-warn">{t("project.cropped")}</span>
                  : !picture ? project.isolated && <span className="text-gc-ink-2">{t("project.window")}</span>
                  : (
                    // Changes all the time: read on demand, never announced.
                    <span aria-live="off" className="text-gc-ink-2 tabular-nums">
                      {[
                        project.isolated && t("project.window"),
                        [picture.source, picture.encoded].map((size) => size.join(" × ")).filter((size, index, all) => size !== all[index - 1]).join(" → "),
                        (picture.obtained == null ? t("project.rate") : t("project.obtained").replace("{o}", String(picture.obtained))).replace("{n}", String(picture.requested)),
                        t(picture.encoder === "card" ? "project.card" : picture.encoder === "processor" ? "project.processor" : "project.encoder"),
                      ].filter(Boolean).join(" · ")}
                    </span>
                  )}
              </>
            )}
          </div>
        )}
      </Glass>
    </div>
  );
}
