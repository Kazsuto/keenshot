import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { type AppInfo, call } from "../commands";
import { Glass } from "../components/Glass";
import { t } from "../i18n";

/** Preferences window. Only the frame and an About card for now; pages come with their features. */
export function Preferences() {
  const [info, setInfo] = useState<AppInfo>();
  useEffect(() => void call("app_info").then(setInfo), []);

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="thick" className="h-full rounded-2xl">
        <header
          data-tauri-drag-region
          className="flex items-center gap-2 border-b border-gc-line px-[11px] py-[9px]"
        >
          <h1 data-tauri-drag-region className="flex-1 pl-2 text-[20px] leading-[26px] font-semibold tracking-[-0.01em]">
            {t("preferences.title")}
          </h1>
          <button
            aria-label={t("window.close")}
            onClick={() => getCurrentWindow().close()}
            className="grid size-7 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink"
          >
            <svg width="10" height="10" viewBox="0 0 10 10" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round">
              <path d="M1 1l8 8M9 1l-8 8" />
            </svg>
          </button>
        </header>
        <main className="px-[26px] py-[22px]">
          <h2 className="mb-2 font-semibold tracking-[0.01em] text-gc-muted">{t("preferences.about")}</h2>
          <div className="rounded-xl bg-gc-fill px-3.5">
            <div className="flex min-h-[46px] items-center gap-4 py-[9px] text-[14px] leading-5 font-medium">
              <div className="flex-1">{t("preferences.version")}</div>
              <span className="font-mono text-[12px] text-gc-muted tabular-nums">
                {info ? `${info.name} ${info.version}` : ""}
              </span>
            </div>
          </div>
          <button
            onClick={() => call("quit")}
            className="mt-4 h-9 rounded-xl bg-gc-fill px-3.5 text-[14px] shadow-[inset_0_0_0_1px_var(--gc-line)] transition-[background,scale] duration-150 ease-gc hover:bg-gc-fill-h active:scale-[.96]"
          >
            {t("preferences.quit")}
          </button>
        </main>
      </Glass>
    </div>
  );
}
