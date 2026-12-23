import { useState, type ReactNode, type RefObject } from "react";
import { call, type ProjectView } from "../commands";
import { weight } from "../files";
import { useOn } from "../hooks";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { Seg } from "./Preferences";
import { action as button, primary } from "./ProjectFields";
import { stamp } from "./projectTime";


/** Exports a new copy, with its progress. The project stays open unless the user chose otherwise. */
export function ProjectExport({ view, poster, running, onView, onClose, onLeave }: {
  view: ProjectView; poster: ReactNode; running: RefObject<boolean>;
  onView: (view: ProjectView) => void; onClose: () => void;
  /** The export succeeded and the user wants the window closed: its usual question about the draft follows. */
  onLeave: () => void;
}) {
  const [gif, setGif] = useState(appSettings().videoAction === "gif");
  const [close, setClose] = useState(appSettings().videoClose);
  const [percent, setPercent] = useState<number>();
  const [stage, setStage] = useState<"choose" | "running" | "done" | "cancelled" | "failed">("choose");
  const [unseen, setUnseen] = useState(false);
  useOn("project:export", setPercent);
  const cancel = () => void call("project_document", { action: "cancelExport" });
  const go = async () => {
    running.current = true;
    setPercent(undefined);
    setStage("running");
    setUnseen(false);
    try {
      const next = await call("project_document", { action: { export: { gif, close } } });
      running.current = false;
      if (next) onView(next);
      setStage("done");
      if (close) onLeave();
    } catch (error) {
      running.current = false;
      if (error !== "cancelled") console.error(error);
      setStage(error === "cancelled" ? "cancelled" : "failed");
    }
  };
  const { size, bytes } = gif ? view.gif : view.mp4;
  const busy = stage === "running";
  return <div className="grid gap-3">
    <h2 id="export-project" className="text-base font-semibold">{t("project.exportTitle")}</h2>
    <div className="flex h-40 justify-center">{poster}</div>
    {view.undrawn && <p role="status">{t("project.undrawn")}</p>}
    <fieldset disabled={busy} className="grid gap-3 disabled:opacity-60">
      <Seg label={t("retouch.format")} options={[["mp4", "MP4"], ["gif", "GIF"]]} value={gif ? "gif" : "mp4"} disabled={busy}
        onChange={format => { setGif(format === "gif"); setStage("choose"); }} />
      <p className="tabular-nums text-gc-ink-2">{stamp(view.edit.duration)} · {size.join(" × ")} · ≈ {weight(bytes)}{gif && " · " + t("retouch.gifNoSound")}</p>
      <label className="flex items-center gap-2"><input type="checkbox" checked={close ?? false} onChange={e => setClose(e.target.checked)} />{t("editor.closeAfter")}</label>
    </fieldset>
    <p className="text-gc-ink-2">{t("project.exportHint")}</p>
    {busy && <div className="flex items-center gap-3">
      <progress className="min-w-0 flex-1 accent-(--gc-primary)" max={100} value={percent} aria-label={t("project.exportRunning")} />
      <span className="w-[4ch] text-right tabular-nums">{percent === undefined ? "…" : percent + "%"}</span>
    </div>}
    <div aria-live="polite">
      {stage === "failed" && <p className="text-gc-record">{t("project.exportFailed")}</p>}
      {stage === "cancelled" && <p>{t("project.exportCancelled")}</p>}
      {stage === "done" && <p>{t("project.exported")} <code className="block select-text break-all text-gc-ink-2">{view.exported}</code></p>}
      {stage === "done" && unseen && <p className="text-gc-record">{t("project.revealFailed")}</p>}
    </div>
    <div className="flex justify-end gap-2">
      {stage === "done" && <button className={button} onClick={() => call("project_document", { action: "reveal" }).then(() => setUnseen(false), error => { console.error(error); setUnseen(true); })}>{t("menu.reveal")}</button>}
      <button className={button} onClick={busy ? cancel : onClose}>{t(busy ? "project.cancel" : "window.close")}</button>
      <button className={primary} disabled={busy} onClick={go}>{t("project.export")}</button>
    </div>
  </div>;
}
