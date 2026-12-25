import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { convertFileSrc } from "@tauri-apps/api/core";
import { call, type ProjectAction, type ProjectEntry, type ProjectOpen, type ProjectView } from "../commands";
import { weight } from "../files";
import { t } from "../i18n";
import { ExportStatus, ProjectExport, type Exported, type Wanted } from "./ProjectExport";
import { Poster } from "./ProjectPoster";
import { action as button, applyTyped, primary } from "./ProjectFields";
import { stamp } from "./projectTime";
import { hideTimeline, Timeline } from "./Timeline";

const modal = "m-auto rounded-2xl bg-gc-bg p-5 text-[13px] text-gc-ink shadow-xl backdrop:bg-(--gc-veil)";

export function ProjectShelf() {
  const panel = useRef<HTMLDialogElement>(null);
  const [entries, setEntries] = useState<ProjectEntry[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  /** The interrupted take whose deletion waits for its confirmation. */
  const [doomed, setDoomed] = useState<string>();
  const load = async (request?: ProjectOpen) => {
    setBusy(true);
    setError(false);
    setDoomed(undefined);
    try {
      if (request) await call("project_open", { request });
      setEntries(await call("project_list"));
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  };
  useEffect(() => {
    const off = getCurrentWindow().onFocusChanged(({ payload }) => {
      if (payload && panel.current?.open) void load();
    });
    return () => void off.then((stop) => stop());
  }, []);

  return (
    <div data-projects>
      <button className={button} onClick={() => { panel.current?.showModal(); void load(); }}>{t("project.shelf")}</button>
      <dialog ref={panel} aria-labelledby="projects-title" className={modal + " w-[680px] max-h-[calc(100vh-2*var(--gc-margin))]"}>
        <div className="flex items-center gap-2">
          <h2 id="projects-title" className="mr-auto text-lg font-semibold">{t("project.shelf")}</h2>
          <button disabled={busy} className={primary} onClick={() => load("pick")}>{t("project.openFile")}</button>
          <button className={button} onClick={() => panel.current?.close()}>{t("window.close")}</button>
        </div>
        {busy && <p role="status" className="mt-3">{t("project.working")}</p>}
        {error && <p role="alert" className="mt-3 text-gc-record">{t("project.openFailed")}. {t("project.failure")}</p>}
        {([true, false] as const).map((draft) => {
          const rows = entries.filter((entry) => (entry.bytes !== null) === draft);
          return (
            <section key={String(draft)} className="mt-5">
              <h3 className="mb-1 font-semibold">{t(draft ? "project.drafts" : "project.recent")}</h3>
              {!busy && !rows.length && <p className="text-gc-muted">{t("project.empty")}</p>}
              {rows.map(({ id, folder, bytes, interrupted }) => doomed === id ? (
                <div key={id} role="group" aria-label={t("project.removeTake")} className="flex items-center gap-2 border-t border-gc-line py-2"
                  onKeyDown={(event) => { if (event.key === "Escape") { event.preventDefault(); setDoomed(undefined); } }}>
                  <p className="min-w-0 flex-1">{t("project.confirmTake")}</p>
                  <button autoFocus className={button} onClick={() => setDoomed(undefined)}>{t("project.cancel")}</button>
                  <button className={button + " text-gc-record"} disabled={busy} onClick={() => load({ delete: id })}>{t("project.removeTake")}</button>
                </div>
              ) : (
                <div key={id} className="flex items-center gap-2 border-t border-gc-line py-2">
                  <div className="min-w-0 flex-1">
                    <p className="break-all">{folder}</p>
                    {bytes !== null && <span className="text-gc-muted">{weight(bytes)}</span>}
                  </div>
                  {!draft && <>
                    <button className={button} disabled={busy} onClick={() => load({ forget: id })}>{t("project.forget")}</button>
                    <button className={button} disabled={busy} onClick={() => load({ locate: id })}>{t("project.locate")}</button>
                  </>}
                  {interrupted && <button className={button} disabled={busy} onClick={() => setDoomed(id)}>{t("project.removeTake")}…</button>}
                  <button className={button} disabled={busy} onClick={() => load(draft ? { draft: id } : { recent: id })}>
                    {t(interrupted ? "project.recover" : "project.resume")}
                  </button>
                </div>
              ))}
            </section>
          );
        })}
      </dialog>
    </div>
  );
}

export function ProjectDocument() {
  const [view, setView] = useState<ProjectView>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [discard, setDiscard] = useState(false);
  const [closing, setClosing] = useState<"close" | "export">();
  /** Drawings still on their way: whatever takes the whole project waits for the last one. */
  const [saving, setSaving] = useState(false);
  const [setting, setSetting] = useState(false);
  const held = busy || saving || setting;
  const panel = useRef<HTMLDialogElement>(null);
  const sheet = useRef<HTMLDialogElement>(null);
  const expired = useRef(false);
  const run = async (action: ProjectAction) => {
    setBusy(true);
    setError(false);
    if (action === "reconnect") setView((prior) => prior && { ...prior, preview: null });
    try {
      const current = await call("project_document", { action });
      if (current) setView(expired.current ? { ...current, preview: null } : current);
      return current ?? undefined;
    } catch {
      if (typeof action === "string") setError(true);
      // The window stays on the edit that was refused, which says so.
      else setClosing(undefined);
    } finally {
      setBusy(false);
    }
  };
  /** An aim, a drawing, a voice or a field under way: the window never closes by itself on it. */
  const working = useRef(false);
  const aiming = useRef(false);
  const [unapplied, setUnapplied] = useState(false);
  /** Whether all that is on the picture is in the project. A mask still being placed already hides it on screen, not in the film. */
  const applied = () => {
    setUnapplied(aiming.current);
    return !aiming.current;
  };
  const close = () => {
    if (!applied()) return;
    // A text still being typed over the film is one of the drawings to wait for.
    flushSync(applyTyped);
    sheet.current?.close();
    setClosing("close");
    setDiscard(false);
  };
  const [wanted, setWanted] = useState<Wanted>();
  const [output, setOutput] = useState<Exported>();
  const status = useRef<HTMLDivElement>(null);
  const exporting = output?.state === "running";
  /** Only what concerns the exports: the project can have gone on since this answer left. */
  const learn = (next: ProjectView) => setView(prior => prior?.preview !== next.preview ? prior
    : { ...prior, mp4: next.mp4, gif: next.gif, kbps: next.kbps, checked: next.checked, advised: next.advised, instead: next.instead });
  const leave = useEffectEvent(() => { if (!held && !closing && !working.current) close(); });
  const startExport = async (wanted: Wanted | { pdf: boolean } | { token: string }) => {
    // The button that had the focus goes with the dialog, and the next one with the end of the export.
    const tell = (next: Exported, focus = !!status.current?.contains(document.activeElement)) => {
      flushSync(() => setOutput(next));
      if (focus) status.current?.focus();
    };
    sheet.current?.close();
    // Its own event comes later: an answer before it would open the dialog again.
    setClosing(undefined);
    tell({ state: "running" }, true);
    try {
      const next = await call("project_document", { action: "pdf" in wanted ? { exportGuide: { preview: view!.preview!, ...wanted } } : "token" in wanted ? { exportNote: wanted } : { export: wanted } });
      if (!next) return;
      learn(next);
      tell({ state: "done", path: next.exported!, outdated: next.outdated, leave: "close" in wanted && !!wanted.close && !next.outdated });
    } catch (error) {
      if (error === "cancelled") return tell({ state: "cancelled" });
      if (error === "protection added") return tell({ state: "protected" });
      if (error === "guide changed") return tell({ state: "changed" });
      if (error === "note changed") return tell({ state: "noted" });
      console.error(error);
      const next = await call("project_document", { action: "info" }).catch(() => null);
      if (next) learn(next);
      tell({ state: error === "unsupported movie" ? "refused" : "failed" });
    }
  };
  useEffect(() => { if (output?.state === "done" && output.leave) leave(); }, [output]);
  const chooseExport = () => {
    if (!applied()) return;
    setOutput(undefined);
    setClosing("export");
  };
  useLayoutEffect(() => {
    const dialog = closing === "export" ? sheet.current : panel.current;
    if (!closing || held || dialog?.open) return;
    let active = true;
    const show = () => { if (active) dialog?.showModal(); };
    if (view?.preview && !view.readOnly) {
      void hideTimeline(view.preview).then(show, () => {
        if (active) { setClosing(undefined); setError(true); }
      });
    } else show();
    return () => { active = false; };
  }, [closing, held, view]);
  useEffect(() => {
    // Subscribe before obtaining a read-only grant. Invalidation wins over
    // both delayed info replies and outstanding bitmap decodes.
    let active = true;
    const revoke = getCurrentWindow().listen("poster-expired", () => {
      if (!active) return;
      expired.current = true;
      flushSync(() => setView(prior => prior && { ...prior, preview: null }));
    });
    void revoke.then(() => { if (active) void run("info"); }, () => setError(true));
    const off = getCurrentWindow().onCloseRequested((event) => {
      event.preventDefault();
      close();
    });
    return () => {
      active = false;
      void revoke.then(stop => stop(), () => {});
      void off.then(stop => stop());
    };
  }, []);

  const poster = (token: string) => <Poster key={token} url={convertFileSrc("project-" + token)} label={t("project.poster")}
    className="min-h-0 max-w-full rounded-lg object-contain shadow-lg" />;

  return (
    <div className="flex h-full flex-col bg-gc-bg text-[13px] text-gc-ink">
      <header className="flex items-center gap-3 border-b border-gc-line px-5 py-3" data-tauri-drag-region>
        <h1 className="flex-1 truncate text-base font-semibold" data-tauri-drag-region>{t("project.title")} · {view?.name}</h1>
        {view && !view.readOnly && <button className={primary} disabled={held || exporting || !view.preview} onClick={chooseExport}>{t("project.export")}</button>}
        <button className={button} onClick={close}>{t("window.close")}</button>
      </header>
      <main className="flex min-h-0 flex-1 flex-col justify-center bg-gc-bg-2">
        {view?.readOnly && !view.saved && <p role="status">{t("project.readOnly")}</p>}
        {view?.recovered && <p role="status">{t("project.recovered")}</p>}
        {view?.undrawn && <p role="status">{t("project.undrawn")}</p>}
        {view?.lost && <p role="status">{t("project.drawingsLost")}</p>}
        {view?.older && <p role="status">{t("project.older")}</p>}
        {view?.preview && (view.readOnly ? poster(view.preview) :
          <Timeline view={view} busy={busy} closing={!!closing || setting} poster={poster(view.preview)} saving={saving} onSaving={setSaving}
            onWorking={on => { working.current = on; }} onAiming={on => { aiming.current = on; if (!on) setUnapplied(false); }} onRefused={() => setClosing(undefined)}
            exporting={exporting} onExportGuide={pdf => void startExport({ pdf })} onExportNote={token => void startExport({ token })}
            change={change => run({ edit: { preview: view.preview!, change } })} />)}
        {view && !view.preview && !busy && <p role="alert">{t(view.readOnly ? "project.expired" : "project.blocked")}</p>}
        {busy && !view?.preview && <p role="status">{t("project.working")}</p>}
        {error && !panel.current?.open && <p role="alert">{t("project.failure")}</p>}
        {unapplied && <p role="alert">{t("project.aimPending")}</p>}
      </main>
      {/* As high with the longest message: the film would stop playing when its room changes. */}
      {view && <footer className="flex h-15 shrink-0 items-center justify-between border-t border-gc-line px-5">
        {output && view.preview ? <ExportStatus ref={status} export={output} onChoose={chooseExport} onDismiss={() => setOutput(undefined)} /> : <>
          <p className="text-gc-ink-2 tabular-nums">{view.edit.film.join(" × ")} · {stamp(view.edit.duration)} · {t("project.tracks")} {view.tracks}</p>
          {!view.readOnly && <button className={button} disabled={held} onClick={() => { if (applied()) void run("reconnect"); }}>{t("project.reconnect")}</button>}
        </>}
      </footer>}
      <dialog ref={sheet} aria-labelledby="export-project" className={modal + " w-[720px]"}
        onClose={() => setClosing(now => now === "export" ? undefined : now)}>
        {closing === "export" && view?.preview && <ProjectExport view={view} poster={poster(view.preview)} wanted={wanted} onWanted={setWanted} onView={setView} onSetting={setSetting}
          onClose={() => sheet.current?.close()} onExport={startExport} />}
      </dialog>
      <dialog ref={panel} onClose={() => setClosing(undefined)} aria-labelledby="close-project" className={modal + " w-[460px]"} onCancel={(event) => (busy || view?.saved) && event.preventDefault()}>
        <h2 id="close-project" className="mb-3 text-base font-semibold">{t(view?.saved ? "project.saved" : view?.readOnly ? "project.readOnly" : discard ? view?.recovered ? "project.confirmRecovered" : "project.confirm" : "project.closeAsk")}</h2>
        <div className="grid gap-2">
          {exporting && <p>{t("project.closeExporting")}</p>}
          {view?.readOnly ? (
            <>
              {view.saved && <p role="alert">{t("project.notIndexed")}
                <code className="mt-2 block select-text break-all rounded-lg bg-gc-fill p-2 text-gc-ink-2">{view.saved}</code>
              </p>}
              <button disabled={busy} className={primary} onClick={() => run("keep")}>{t("window.close")}</button>
            </>
          ) : discard ? (
            <button disabled={busy} className={button + " text-gc-record"} onClick={() => run("discard")}>{t("project.remove")}</button>
          ) : <>
            <p className="text-gc-ink-2">{t("project.saveHint")}</p>
            {view?.destination && <>
              <p className="break-all text-gc-ink-2">{view.destination}</p>
              <button disabled={busy || !view.preview} className={primary} onClick={() => run("save")}>{t("project.saveHere")}</button>
            </>}
            <button disabled={busy || !view?.preview} className={view?.destination ? button : primary} onClick={() => run("saveAs")}>{t(view?.destination ? "project.saveElsewhere" : "project.save")}</button>
            <button disabled={busy} className={button} onClick={() => run("keep")}>{t("project.keep")}</button>
            <button disabled={busy} className={button + " text-gc-record"} onClick={() => { setDiscard(true); void run("info"); }}>{t("project.discard")}</button>
          </>}
          {!view?.saved && <button disabled={busy} className={button} onClick={() => panel.current?.close()}>{t("project.cancel")}</button>}
          {error && <p role="alert">{t("project.closingFailed")}</p>}
        </div>
      </dialog>
    </div>
  );
}
