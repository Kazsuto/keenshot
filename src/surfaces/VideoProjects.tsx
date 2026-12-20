import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { call, type ProjectAction, type ProjectEntry, type ProjectOpen, type ProjectView } from "../commands";
import { weight } from "../files";
import { t } from "../i18n";
import { clock } from "./RecordBar";

const button = "rounded-lg bg-gc-fill px-3 py-1.5 text-[13px] font-medium hover:bg-gc-fill-h disabled:opacity-50";
const primary = "rounded-lg bg-gc-primary px-3 py-1.5 text-[13px] font-medium text-white hover:bg-(--gc-primary-h) disabled:opacity-50";
const modal = "m-auto rounded-2xl bg-gc-bg p-5 text-[13px] text-gc-ink shadow-xl backdrop:bg-(--gc-veil)";

export function ProjectShelf() {
  const panel = useRef<HTMLDialogElement>(null);
  const [entries, setEntries] = useState<ProjectEntry[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const load = async (request?: ProjectOpen) => {
    setBusy(true);
    setError(false);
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
              {rows.map(({ id, folder, bytes, interrupted }) => (
                <div key={id} className="flex items-center gap-2 border-t border-gc-line py-2">
                  <div className="min-w-0 flex-1">
                    <p className="break-all">{folder}</p>
                    {bytes !== null && <span className="text-gc-muted">{weight(bytes)}</span>}
                  </div>
                  {!draft && <>
                    <button className={button} disabled={busy} onClick={() => load({ forget: id })}>{t("project.forget")}</button>
                    <button className={button} disabled={busy} onClick={() => load({ locate: id })}>{t("project.locate")}</button>
                  </>}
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

// An <img> can reuse a decoded resource even after its grant was revoked.
// Never put the address in the image cache. Drop the canvas on revocation.
function Poster({ token }: { token: string }) {
  const ref = useRef<HTMLCanvasElement>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const request = new AbortController();
    const draw = async () => {
      const response = await fetch(convertFileSrc("project-" + token), { signal: request.signal, cache: "no-store" });
      if (!response.ok) throw Error();
      const bitmap = await createImageBitmap(await response.blob());
      const canvas = ref.current;
      if (canvas && !request.signal.aborted) {
        canvas.width = bitmap.width;
        canvas.height = bitmap.height;
        canvas.getContext("2d")?.drawImage(bitmap, 0, 0);
      }
      bitmap.close();
    };
    void draw().catch(() => !request.signal.aborted && setFailed(true));
    return () => request.abort();
  }, [token]);
  return failed ? <p role="alert">{t("project.openFailed")}</p> :
    <canvas ref={ref} width={0} role="img" aria-label={t("project.poster")} className="min-h-0 max-w-full rounded-lg object-contain shadow-lg" />;
}

export function ProjectDocument() {
  const [view, setView] = useState<ProjectView>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState(false);
  const [discard, setDiscard] = useState(false);
  const panel = useRef<HTMLDialogElement>(null);
  const run = async (action: ProjectAction) => {
    setBusy(true);
    setError(false);
    if (action === "reconnect") setView((prior) => prior && { ...prior, preview: null });
    try {
      const current = await call("project_document", { action });
      if (current) setView(current);
    } catch {
      setError(true);
    } finally {
      setBusy(false);
    }
  };
  const close = () => {
    setDiscard(false);
    panel.current?.showModal();
  };
  useEffect(() => {
    void run("info");
    const off = getCurrentWindow().onCloseRequested((event) => {
      event.preventDefault();
      close();
    });
    return () => void off.then((stop) => stop());
  }, []);

  return (
    <div className="flex h-full flex-col bg-gc-bg text-[13px] text-gc-ink">
      <header className="flex items-center gap-3 border-b border-gc-line px-5 py-3" data-tauri-drag-region>
        <h1 className="flex-1 truncate text-base font-semibold" data-tauri-drag-region>{t("project.title")} · {view?.name}</h1>
        <button className={button} onClick={close}>{t("window.close")}</button>
      </header>
      <main className="flex min-h-0 flex-1 flex-col items-center justify-center gap-3 bg-gc-bg-2 p-6">
        {view?.readOnly && !view.saved && <p role="status">{t("project.readOnly")}</p>}
        {view?.recovered && <p role="status">{t("project.recovered")}</p>}
        {view?.preview && <Poster key={view.preview} token={view.preview} />}
        {view && !view.preview && !busy && <p role="alert">{t("project.blocked")}</p>}
        {busy && <p role="status">{t("project.working")}</p>}
        {error && !panel.current?.open && <p role="alert">{t("project.failure")}</p>}
      </main>
      {view && <footer className="flex items-center justify-between border-t border-gc-line px-5 py-3">
        <p className="text-gc-ink-2 tabular-nums">{view.size.join(" × ")} · {clock(view.durationMs, true)} · {t("project.tracks")} {view.tracks}</p>
        {!view.readOnly && <button className={button} disabled={busy} onClick={() => run("reconnect")}>{t("project.reconnect")}</button>}
      </footer>}
      <dialog ref={panel} aria-labelledby="close-project" className={modal + " w-[460px]"} onCancel={(event) => (busy || view?.saved) && event.preventDefault()}>
        <h2 id="close-project" className="mb-3 text-base font-semibold">{t(view?.saved ? "project.saved" : view?.readOnly ? "project.readOnly" : discard ? "project.confirm" : "project.closeAsk")}</h2>
        <div className="grid gap-2">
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
            <button disabled={busy} className={button + " text-gc-record"} onClick={() => setDiscard(true)}>{t("project.discard")}</button>
          </>}
          {!view?.saved && <button disabled={busy} className={button} onClick={() => panel.current?.close()}>{t("project.cancel")}</button>}
          {error && <p role="alert">{t("project.closingFailed")}</p>}
        </div>
      </dialog>
    </div>
  );
}
