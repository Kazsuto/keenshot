import { getCurrentWindow } from "@tauri-apps/api/window";
import { useState } from "react";
import { call } from "../commands";
import { Glass } from "../components/Glass";
import { CloseButton, iconMaker } from "../components/icon";
import { useAfter } from "../hooks";
import { type Key, t } from "../i18n";

/** How long a confirmation stays; the pointer over it holds it. */
const SHOWN_MS = 3000;

/** How a message behaves: a confirmation (`ok`) or a notice fades, an error stays until it is closed,
 *  the offer to recover a recording waits for an answer. */
type Tone = "ok" | "notice" | "error" | "ask";

/** Messages the core may show, by the key it sends: title, detail line, tone, and the label of its
 *  button when it has one (`toast_act` runs it). */
const MESSAGES = {
  copied: ["toast.copied", "toast.copiedDetail", "ok"],
  saved: ["toast.saved", "toast.savedDetail", "ok", "toast.savedShow"],
  retried: ["toast.retried", "toast.retriedDetail", "notice"],
  noPrevious: ["toast.noPrevious", "toast.noPreviousDetail", "error"],
  black: ["toast.black", "toast.blackDetail", "error"],
  noImage: ["toast.noImage", "toast.noImageDetail", "error"],
  networkFile: ["toast.networkFile", "toast.networkFileDetail", "error"],
  textCopied: ["toast.textCopied", "toast.textCopiedDetail", "ok"],
  pathCopied: ["toast.pathCopied", "toast.pathCopiedDetail", "ok"],
  historyDeleteFailed: ["toast.historyDeleteFailed", "toast.historyDeleteFailedDetail", "error"],
  linkFound: ["toast.linkFound", "toast.linkFoundDetail", "ok", "toast.linkFoundOpen"],
  noText: ["toast.noText", "toast.noTextDetail", "error"],
  noOcrLanguage: ["toast.noOcrLanguage", "toast.noOcrLanguageDetail", "error", "toast.noOcrLanguageOpen"],
  unusable: ["toast.unusable", "toast.unusableDetail", "error"],
  shortcutTaken: ["toast.shortcutTaken", "toast.shortcutTakenDetail", "error"],
  micMuted: ["toast.micMuted", "toast.micMutedDetail", "error"],
  micMissing: ["toast.micMissing", "toast.micMissingDetail", "error"],
  micStopped: ["toast.micStopped", "toast.micStoppedDetail", "error"],
  recordFailed: ["toast.recordFailed", "toast.recordFailedDetail", "error"],
  projectNoWindow: ["project.noWindow", "project.noWindowDetail", "error"],
  projectUnfinished: ["project.unfinished", "project.unfinishedDetail", "error"],
  projectIconsKept: ["project.iconsKept", "project.iconsKeptDetail", "error"],
  projectIconsLeft: ["project.iconsLeft", "project.iconsLeftDetail", "error"],
  projectExposed: ["project.exposed", "project.exposedDetail", "error"],
  projectPrompterExposed: ["project.prompterExposed", "project.prompterExposedDetail", "error"],
  projectPrompterFailed: ["project.prompterExposed", "project.prompterFailedDetail", "error"],
  projectPrompterEmpty: ["project.prompterExposed", "project.prompterEmptyDetail", "error"],
  projectMarkUsed: ["project.markTaken", "project.markUsedDetail", "notice"],
  projectKeysTaken: ["project.keysTaken", "project.keysTakenDetail", "notice"],
  projectDrawExposed: ["project.drawExposed", "project.drawExposedDetail", "error"],
  projectDrawFailed: ["project.drawExposed", "project.drawFailedDetail", "error"],
  projectDrawFull: ["project.drawFull", "project.drawFullDetail", "error"],
  projectDrawLost: ["project.drawLost", "project.drawLostDetail", "error"],
  projectMarkTaken: ["project.markTaken", "project.markTakenDetail", "notice"],
  projectFailed: ["toast.recordFailed", "toast.recordFailedDetail", "error"],
  projectUndeleted: ["toast.historyDeleteFailed", "toast.historyDeleteFailedDetail", "error"],
  projectOpenFailed: ["project.openFailed", "project.kept", "error"],
  settingsFailed: ["toast.settingsFailed", "toast.settingsFailedDetail", "error"],
  scrollFailed: ["toast.scrollFailed", "toast.scrollFailedDetail", "error"],
  linksOff: ["toast.linksOff", "toast.linksOffDetail", "error"],
  linkUnknown: ["toast.linkUnknown", "toast.linkUnknownDetail", "error"],
  linkInvalid: ["toast.linkInvalid", "toast.linkInvalidDetail", "error"],
  channelFailed: ["toast.channelFailed", "toast.channelFailedDetail", "error"],
  recovery: ["toast.recovery", "toast.recoveryDetail", "ask"],
  agentCapture: ["toast.agentCapture", "toast.agentCaptureDetail", "notice"],
  agentReplied: ["toast.agentReplied", "toast.agentRepliedDetail", "notice", "toast.agentRepliedOpen"],
} satisfies Record<string, [Key, Key, Tone, Key?]>;

const icon = iconMaker(12, 2);
const glyphs = {
  ok: icon(<path d="M3 6.2l2 2 4-4.4" />),
  warn: icon(<path d="M6 2.5v4.5M6 9.2v.3" />),
};

const close = () => getCurrentWindow().close();

/** A short message at the bottom of the screen. */
export function Toast() {
  const query = new URLSearchParams(location.search);
  const key = query.get("key") as keyof typeof MESSAGES;
  // How many lines a text capture copied.
  const lines = query.get("n");
  // The host a found link opens, shown for the reader to judge before opening it.
  const host = key === "linkFound" ? query.get("host") : null;
  const [title, detail, tone, action]: [Key, Key, Tone, Key?] = MESSAGES[key] ?? MESSAGES.black;
  const [held, setHeld] = useState(false);

  const fades = tone === "ok" || tone === "notice";
  useAfter(fades && !held, SHOWN_MS, close);
  const answer = (keep: boolean) => call("record_recover", { keep }).catch(console.error).finally(close);
  const act = () => call("toast_act", { key }).catch(console.error).finally(close);

  const button = "h-7 shrink-0 rounded-lg px-3 text-[13px]";
  const secondary = `${button} bg-gc-fill shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h`;
  return (
    <div className="h-full p-(--gc-margin)" onPointerEnter={() => setHeld(true)} onPointerLeave={() => setHeld(false)}>
      <Glass thickness="standard" className="h-full rounded-[13px]">
        <div role={tone === "error" ? "alert" : "status"} className="flex h-full items-center gap-2.5 py-2 pr-2.5 pl-3 text-[13px] leading-[18px] font-[550]">
          <span className={`grid size-[22px] flex-none place-items-center rounded-full text-[#161618] ${tone === "ok" ? "bg-gc-success" : "bg-gc-warn"}`}>
            {tone === "ok" ? glyphs.ok : glyphs.warn}
          </span>
          <div className="min-w-0 flex-1">
            {t(title)}
            {host ? (
              // Cut from the start when too long: the end of a host names who owns it.
              <small dir="rtl" className="block truncate text-left text-[12.5px] font-[450] text-gc-ink-2">
                <bdi dir="ltr">{t("toast.linkFoundHost").replace("{host}", host)}</bdi>
              </small>
            ) : (
              <small className="block truncate text-[12.5px] font-[450] text-gc-ink-2">
                {lines === "1" ? t("toast.textCopiedDetailOne") : t(detail).replace("{n}", lines ?? "")}
              </small>
            )}
          </div>
          {action && (
            <button className={secondary} onClick={act}>
              {t(action)}
            </button>
          )}
          {tone === "error" && (
            // Without a `title`: its tip is a window of its own, which a take would film.
            <CloseButton />
          )}
          {tone === "ask" && (
            <>
              <button className={secondary} onClick={() => answer(false)}>
                {t("toast.recoveryTrash")}
              </button>
              <button className={`${button} bg-gc-primary font-semibold text-white hover:bg-(--gc-primary-h)`} onClick={() => answer(true)}>
                {t("toast.recoveryKeep")}
              </button>
            </>
          )}
        </div>
      </Glass>
    </div>
  );
}
