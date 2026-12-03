import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect } from "react";
import { call } from "../commands";
import { Glass } from "../components/Glass";
import { iconMaker } from "../components/icon";
import { type Key, t } from "../i18n";

/** How long a message stays. */
// ponytail: every message fades; AC42 (T19) keeps errors until they are closed.
const SHOWN_MS = 4000;

/** Messages the core may show, by the key it sends. Each has a title and a detail line. */
const MESSAGES = {
  noPrevious: ["toast.noPrevious", "toast.noPreviousDetail"],
  retried: ["toast.retried", "toast.retriedDetail"],
  black: ["toast.black", "toast.blackDetail"],
  noImage: ["toast.noImage", "toast.noImageDetail"],
  micMuted: ["toast.micMuted", "toast.micMutedDetail"],
  micMissing: ["toast.micMissing", "toast.micMissingDetail"],
  recordFailed: ["toast.recordFailed", "toast.recordFailedDetail"],
  scrollFailed: ["toast.scrollFailed", "toast.scrollFailedDetail"],
  recovery: ["toast.recovery", "toast.recoveryDetail"],
  linksOff: ["toast.linksOff", "toast.linksOffDetail"],
  linkUnknown: ["toast.linkUnknown", "toast.linkUnknownDetail"],
  linkInvalid: ["toast.linkInvalid", "toast.linkInvalidDetail"],
} satisfies Record<string, [Key, Key]>;

const warn = iconMaker(12, 2)(<path d="M6 2.5v4.5M6 9.2v.3" />);

/** A short warning at the bottom of the screen, which closes itself. */
export function Toast() {
  const key = new URLSearchParams(location.search).get("key") as keyof typeof MESSAGES;
  const [title, detail] = MESSAGES[key] ?? MESSAGES.black;

  // The offer to recover a recording waits for an answer.
  const asking = key === "recovery";
  useEffect(() => {
    if (asking) return;
    const timer = setTimeout(() => getCurrentWindow().close(), SHOWN_MS);
    return () => clearTimeout(timer);
  }, [asking]);
  const answer = (keep: boolean) => call("record_recover", { keep }).catch(console.error).finally(() => getCurrentWindow().close());

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="h-full rounded-[13px]">
        <div role="status" className="flex h-full items-center gap-2.5 py-2 pr-3.5 pl-3 text-[13px] leading-[18px] font-[550]">
          <span className="grid size-[22px] flex-none place-items-center rounded-full bg-gc-warn text-[#161618]">{warn}</span>
          <div className="min-w-0 flex-1">
            {t(title)}
            <small className="block text-[12.5px] font-[450] text-gc-ink-2">{t(detail)}</small>
          </div>
          {asking && (
            <>
              <button className="h-7 shrink-0 rounded-lg bg-gc-fill px-3 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h" onClick={() => answer(false)}>
                {t("toast.recoveryTrash")}
              </button>
              <button className="h-7 shrink-0 rounded-lg bg-gc-primary px-3 text-[13px] font-semibold text-white hover:bg-(--gc-primary-h)" onClick={() => answer(true)}>
                {t("toast.recoveryKeep")}
              </button>
            </>
          )}
        </div>
      </Glass>
    </div>
  );
}
