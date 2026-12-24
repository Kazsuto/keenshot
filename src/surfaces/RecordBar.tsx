import { type CSSProperties, type MouseEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { DrawTools } from "./DrawTools";
import { Contained, Filmed, InputLevel } from "./ProjectRecording";
import { type Action, type DrawOrder, type ProjectBoard, type ProjectOrder, type RecordAction, type RecordState, call } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { useOn } from "../hooks";
import { type Key, t } from "../i18n";
import { appSettings } from "../settings";
import { keyNames } from "../shortcuts";

const AIDS: Partial<Record<Action, Key>> = { recordScreen: "project.aidStop", recordPause: "project.aidPause", recordMark: "project.aidMark", recordTools: "project.aidTools", recordDraw: "project.aidDraw" };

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
  const [hint, setHint] = useState<string>();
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
  const order = (action: ProjectOrder) => call("project_control", { action }).catch(console.error);
  // A click took the keyboard from the application: it gets it back. Used from the keyboard, the bar keeps it. So does
  // what opens a question, or ends the take: the montage then opens in front.
  const freed = (event: MouseEvent) => {
    if (project && state?.recording && event.detail && !(event.target as Element).closest("[data-keeps]")) void order("release");
  };
  const full = project?.layout === "full";
  const vertical = project?.layout === "vertical";
  const ctl = "grid size-[30px] place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink disabled:pointer-events-none disabled:opacity-40";
  // A project's bar says it itself (`Filmed`).
  const tip = (text: string) => ({ "aria-label": text, ...(project ? { "data-hint": text } : { title: text }) });
  const look = appSettings().projectLook;

  const show = (event: { target: EventTarget }) => project && setHint((event.target as Element).closest<HTMLElement>("[data-hint]")?.dataset.hint);
  return (
    <div className="h-full p-(--gc-margin)" onPointerOver={show} onPointerLeave={() => setHint(undefined)} onClickCapture={() => setHint(undefined)} onClick={freed} onBlur={() => setHint(undefined)}
      onFocus={(event) => event.target.matches(":focus-visible") && show(event)} style={project && { "--faint": look.barOpacity / 100 } as CSSProperties}>
      {/* A question is answered on the whole bar. */}
      <Filmed value={inProject}>
      <Glass thickness="standard" className={project ? `h-full rounded-[18px] ${asking || confirm ? "" : "gc-faint"}` : "h-full rounded-full"}>
        <div className={project && "flex h-full flex-col"} style={project ? undefined : { display: "contents" }}>
        <div className={`flex items-center gap-1 px-[5px] ${!project ? "h-full" : vertical ? "flex-wrap justify-center py-1" : "h-10 shrink-0"}`}>
          {state?.converting ? (
            <span role="status" className="flex items-center gap-2 px-3 text-[13px] font-[550]">
              <span className="size-2.5 animate-pulse rounded-full bg-gc-record" />
              {t(state.gif ? "record.makingGif" : "record.making")}
            </span>
          ) : asking ? (
            <>
              <span className="px-2.5 text-[13px] font-[550]">{t(asking === "restart" ? "record.restartAsk" : "record.abandonAsk")}</span>
              <button data-keeps className="h-[30px] rounded-full bg-gc-record px-3 text-[13px] font-semibold text-white" onClick={() => act(asking)}>
                {t(asking === "restart" ? "record.restart" : "record.abandon")}
              </button>
              <button className={ctl} {...tip(t("record.keep"))} onClick={() => setAsking(undefined)}>
                {icons.quit}
              </button>
            </>
          ) : (
            <>
              <button
                data-keeps {...tip(t("record.stop"))}
                onClick={() => act("stop")}
                className={`flex h-[30px] items-center gap-2 rounded-full pr-3 pl-2.5 font-mono text-[13px] font-medium tabular-nums ${!state?.paused ? "bg-gc-record text-white" : project ? "bg-gc-bg-2 text-gc-ink shadow-[inset_0_0_0_1px_var(--gc-line-2)]" : "bg-gc-fill-h text-gc-ink"}`}
              >
                <i className={`block size-2.5 ${state?.paused ? "rounded-full bg-gc-record" : "rounded-[2px] bg-white"}`} />
                {clock(state?.elapsedMs ?? 0)}
              </button>
              <button
                className={`${ctl} gc-fades`}
                disabled={!!project && (!state?.recording || stuck)}
                {...tip(t(state?.paused ? "record.resume" : "record.pause"))}
                onClick={() => act("pause")}
              >
                {state?.paused ? icons.play : icons.pause}
              </button>
              {project && (
                <button className={`${ctl} gc-fades relative`} disabled={!state?.recording || stuck} {...tip(t("project.mark"))} onClick={() => order("mark")}>
                  {icons.mark}
                  {project.marks > 0 && <span aria-hidden className="absolute -right-0.5 -bottom-0.5 min-w-3.5 rounded-full bg-gc-bg-2 px-0.5 text-center text-[10px] leading-3.5 font-semibold tabular-nums">{project.marks}</span>}
                </button>
              )}
              {project && (
                <button className={`${ctl} gc-fades aria-pressed:bg-gc-fill-h aria-pressed:text-gc-ink`} aria-pressed={project.board.open} disabled={!state?.recording || !!project.interrupted} {...tip(t("project.tools"))} data-hint={t(project.board.open ? "project.drawHide" : "project.drawShow")} onClick={() => order("tools")}>
                  {icons.pencil}
                </button>
              )}
              <button disabled={kept} className={`${ctl} gc-fades`} {...tip(t("record.restart"))} data-keeps onClick={() => setAsking("restart")}>
                {icons.restart}
              </button>
              <button className={`${ctl} gc-fades`} {...tip(t("record.abandon"))} data-keeps onClick={() => setAsking("abandon")}>
                {icons.trash}
              </button>
              {project && !full && (
                <>
                  <button className={`${ctl} gc-fades`} disabled={!project.gestures || !state?.recording} onClick={() => order("disable")}
                    {...tip(t(project.gestures ? "project.disable" : "project.off"))} {...(project.gestures && project.rebuilt && { "data-hint": t("project.disableRebuilt") })}>
                    {icons.hide}
                  </button>
                  <button ref={erase} className={`${ctl} gc-fades`} disabled={!state?.recording || project.erased} data-keeps onClick={() => setConfirm(true)}
                    {...tip(t(project.erased ? "project.erased" : "project.erase"))}>
                    {icons.eraser}
                  </button>
                </>
              )}
              <span data-tauri-drag-region className={`${ctl} gc-fades cursor-grab`} {...(project ? { "data-hint": t("record.move") } : { title: t("record.move") })}>
                <span className="pointer-events-none">{icons.grip}</span>
              </span>
              {project && full && (
                <div className="gc-fades ml-auto flex items-center gap-2 text-xs font-semibold">
                  {project.countdown > 0 && <span>{t("project.countdown").replace("{n}", String(project.countdown))}</span>}
                  {project.gestures && state?.recording ? (
                    <button className="rounded-full bg-gc-fill px-3 py-1.5 hover:bg-gc-fill-h"
                      onClick={() => order("disable")} data-hint={project.rebuilt ? t("project.disableRebuilt") : undefined}>{t("project.disable")}</button>
                  ) : <span>{t(project.erased ? "project.erased" : project.gestures ? "project.on" : "project.off")}</span>}
                  {state?.recording && !project.erased && <button ref={erase} className="rounded-full bg-gc-fill px-3 py-1.5 hover:bg-gc-fill-h"
                    data-keeps onClick={() => setConfirm(true)}>{t("project.erase")}</button>}
                </div>
              )}
            </>
          )}
        </div>
        {project && !state?.converting && (
          <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-0.5 px-2 pb-2 text-center text-xs leading-4" role="status">
            {confirm ? (
              <div className="flex flex-wrap items-center justify-center gap-x-2 gap-y-1" onKeyDown={(e) => {
                if (e.key === "Escape") { setConfirm(false); erase.current?.focus(); }
              }}>
                {t(project.rebuilt ? "project.eraseAskRebuilt" : "project.eraseAsk")}
                <button autoFocus className="rounded-full bg-gc-fill px-2 py-1" onClick={() => { setConfirm(false); erase.current?.focus(); }}>{t("project.cancel")}</button>
                <button className="rounded-full bg-gc-record px-2 py-1 text-white" onClick={() => {
                  setConfirm(false);
                  void order("erase");
                }}>{t("project.erase")}</button>
              </div>
            ) : (
              <>
                <div className={`gc-fades flex max-w-full items-center justify-center gap-x-3 ${full ? "" : "flex-wrap"}`}>
                  <strong>{t("project.title")}</strong>
                  {!full && project.countdown > 0 && <span>{t("project.countdown").replace("{n}", String(project.countdown))}</span>}
                  {project.marks > 0 && <span>{t("project.markCount").replace("{n}", String(project.marks))}</span>}
                  {project.mic && <InputLevel name={t("record.mic")} value={project.levels.mic} missing={live} compact={apps.length > 0} />}
                  {project.system && !apps.length && <InputLevel name={t("record.system")} value={project.levels.system} missing={live} />}
                  {apps.map((app, index) => <InputLevel key={index} name={app.name} value={app.level} missing={live} compact />)}
                  {!project.mic && !project.system && <span>{t("project.silent")}</span>}
                  {/* Written once: the full bar has it above. */}
                  {!full && !apps.length && <span>{t(project.erased ? "project.erased" : project.gestures ? "project.on" : "project.off")}</span>}
                </div>
                {apps.map((app, index) => <Contained key={index} app={app} wrap={!full} />)}
                {/* One line: what asks for an action takes the place of the measures. */}
                {project.interrupted ? <span role="alert" className="text-gc-warn">{t(`project.paused.${project.interrupted}`)}</span>
                  : project.eraseFailed ? <span role="alert" className="text-gc-warn">{t("project.eraseFailed")}</span>
                  : project.cropped ? <span role="alert" className="text-gc-warn">{t("project.cropped")}</span>
                  : !picture ? project.isolated && <span className="text-gc-ink-2">{t("project.window")}</span>
                  : (
                    // Changes all the time: read on demand, never announced.
                    <span aria-live="off" className="gc-fades text-gc-ink-2 tabular-nums">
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
        {project?.board.open && !state?.converting && <Drawing board={project.board} vertical={vertical} disabled={!state?.recording || !!project.interrupted} tip={tip} order={order} />}
        {!!project?.aids.length && !state?.converting && (
          <ul aria-label={t("project.aidsList")} className={`gc-fades flex shrink-0 flex-wrap items-center justify-center gap-x-3 px-2 pb-2 text-[11px] leading-4 text-gc-ink-2 ${vertical ? "flex-col" : ""}`}>
            {project.aids.map(([action, keys]) => AIDS[action] && (
              <li key={action} className="whitespace-nowrap">{t(AIDS[action])} <kbd className="font-mono text-gc-ink">{keyNames(keys).join(" ")}</kbd></li>
            ))}
          </ul>
        )}
        </div>
        {hint && !asking && !confirm && !state?.converting && (
          <span aria-hidden data-tip className={`pointer-events-none absolute left-1/2 max-w-[calc(100%-12px)] -translate-x-1/2 rounded-md bg-gc-bg-2 px-2 py-0.5 text-center text-xs font-semibold text-gc-ink shadow-[0_0_0_1px_var(--gc-line-2)] ${vertical ? "top-[72px] w-max" : "top-10 w-max"}`}>{hint}</span>
        )}
      </Glass>
      </Filmed>
    </div>
  );
}

/** The drawing tools of the take, under the bar. They work whether the pointer draws or not. */
function Drawing({ board, vertical, disabled, tip, order }: { board: ProjectBoard; vertical: boolean; disabled: boolean; tip: (text: string) => object; order: (action: ProjectOrder) => void }) {
  const { active, held, pen } = board;
  const act = "grid size-7 place-items-center rounded-lg text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink disabled:pointer-events-none disabled:opacity-40";
  const button = (label: Key, content: ReactNode, action: DrawOrder, can: boolean) => (
    <button className={act} disabled={disabled || !can} {...tip(t(label))} onClick={() => order({ order: action })}>{content}</button>
  );
  return (
    <div data-draw className={`flex shrink-0 flex-wrap items-center justify-center gap-x-3 gap-y-1 px-2 pb-2 ${vertical ? "flex-col" : ""}`}>
      <button role="switch" aria-checked={active} disabled={disabled} {...tip(t("project.drawing"))} data-hint={t(active ? "project.drawStop" : "project.drawStart")} onClick={() => order("draw")}
        className={`h-7 rounded-full px-3 text-xs font-semibold whitespace-nowrap disabled:opacity-40 ${active ? "bg-gc-primary text-white" : "bg-gc-fill text-gc-ink hover:bg-gc-fill-h"}`}>
        {t(active ? "project.drawing" : "project.interacting")}
      </button>
      <DrawTools pen={pen} on={active} disabled={disabled} tip={tip} onPen={(pen) => order({ pen })} onPaste={() => order({ order: "paste" })}>
        <div role="group" aria-label={t("project.drawings")} className="flex justify-center gap-0.5">
          {button("editor.undo", icons.undo, "undo", held.undo)}
          {button("editor.redo", icons.redo, "redo", held.redo)}
          {button("editor.delete", icons.quit, "delete", held.picked)}
          {button("project.drawClear", icons.eraser, "clear", held.any)}
        </div>
      </DrawTools>
      {board.full && <span role="alert" className="text-center text-xs text-gc-warn">{t("project.drawFull")}</span>}
    </div>
  );
}
