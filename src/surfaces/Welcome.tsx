import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { type Folder, type ShortcutsView, call, on } from "../commands";
import { Glass } from "../components/Glass";
import { t } from "../i18n";
import { keyNames } from "../shortcuts";
import { FolderRow, PrintScreenHelp, Switch } from "./Preferences";

/** The two shortcuts offered for the area capture: Print Screen takes the key from Windows' tool, Ctrl+Shift+1 leaves it. */
const CHOICES = [
  ["PrintScreen", "welcome.printScreen"],
  ["Ctrl+Shift+Digit1", "welcome.keepWindows"],
] as const;

/** The first launch, one decision per step: the capture shortcut, the captures folder, a trial capture, the end. */
export function Welcome() {
  const [step, setStep] = useState(0);
  const [keys, setKeys] = useState<string>(CHOICES[0][0]);
  /** Windows or another application keeps Print Screen: the step says how to free it before going on. */
  const [blocked, setBlocked] = useState(false);
  const [reserved, setReserved] = useState(false);
  const [folder, setFolder] = useState<Folder>();
  const [refused, setRefused] = useState(false);
  const [captured, setCaptured] = useState(false);
  const [autostart, setAutostart] = useState(false);

  useEffect(() => {
    call("folder_info").then(setFolder).catch(console.error);
    call("autostart_get").then(setAutostart);
  }, []);

  // The trial succeeds when a capture reaches the stack, whatever the user did with it.
  useEffect(() => {
    if (step !== 2) return;
    let count = -1;
    const off = on("thumbs:state", (state) => {
      if (count >= 0 && state.thumbs.length > count) setCaptured(true);
      count = state.thumbs.length;
    });
    call("thumbs_state").then((state) => (count = state.thumbs.length));
    return () => void off.then((stop) => stop());
  }, [step]);

  const blockedBy = (view: ShortcutsView) => {
    const row = view.rows.find((one) => one.action === "area")!;
    setReserved(view.printScreenReserved);
    return row.keys === "PrintScreen" && (view.printScreenReserved || row.refused);
  };
  const chooseShortcut = async () => {
    const view = await call("shortcut_set", { action: "area", keys, on: true }).catch(console.error);
    if (view && blockedBy(view) && !blocked) return setBlocked(true);
    setStep(1);
  };
  const retry = async () => {
    await call("shortcuts_suspend", { on: false });
    const view = await call("shortcuts_get");
    setBlocked(blockedBy(view));
  };
  const pick = async () => {
    const picked = await call("folder_pick").catch(console.error);
    if (!picked) return;
    setRefused(!picked.usable);
    if (picked.usable) setFolder(picked);
  };
  const finish = async () => {
    await call("welcome_done").catch(console.error);
    getCurrentWindow().close();
  };

  const primary = "h-9 rounded-xl bg-gc-primary px-4 text-[14px] font-[550] text-white shadow-[0_2px_6px_-1px_rgba(4,24,85,.28),inset_0_6px_14px_0_var(--gc-glow)] hover:bg-(--gc-primary-h) active:scale-[.96] transition-[background,scale] duration-150 ease-gc";
  const secondary = "h-9 rounded-xl bg-gc-fill px-4 text-[14px] shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h disabled:opacity-40 enabled:active:scale-[.96] transition-[background,scale] duration-150 ease-gc";
  const titles = ["welcome.shortcutTitle", "welcome.folderTitle", "welcome.tryTitle", "welcome.doneTitle"] as const;
  const leads = ["welcome.shortcutLead", "welcome.folderLead", "welcome.tryLead", "welcome.doneLead"] as const;

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="thick" className="h-full rounded-[18px]">
        <div data-tauri-drag-region className="flex h-full flex-col items-center gap-3.5 px-7 pt-6 pb-[22px] text-center">
          <div className="flex w-full items-center">
            <span className="flex-1" />
            <div aria-label={t("welcome.progress").replace("{n}", String(step + 1))} role="img" className="flex gap-1.5">
              {titles.map((_, index) => (
                <i key={index} className={`h-1 w-[22px] rounded-sm ${index <= step ? "bg-(--gc-primary-h)" : "bg-gc-fill-h"}`} />
              ))}
            </div>
            <span className="flex flex-1 justify-end">
              <button aria-label={t("window.close")} onClick={finish} className="grid size-7 place-items-center rounded-full text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink">
                <svg width="10" height="10" viewBox="0 0 10 10" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round">
                  <path d="M1 1l8 8M9 1l-8 8" />
                </svg>
              </button>
            </span>
          </div>
          <h1 className="text-[20px] leading-[26px] font-semibold tracking-[-0.01em]">{t(titles[step])}</h1>
          <p className="max-w-[44ch] text-[14px] text-gc-muted">{t(leads[step])}</p>

          <div className="flex w-full flex-1 flex-col items-center justify-center">
            {step === 0 && (
              <>
                <div role="radiogroup" aria-label={t(titles[0])} className="grid w-full grid-cols-2 gap-2.5">
                  {CHOICES.map(([value, label]) => (
                    <button
                      key={value}
                      role="radio"
                      aria-checked={keys === value}
                      onClick={() => {
                        setKeys(value);
                        setBlocked(false);
                      }}
                      className={`grid justify-items-center gap-2 rounded-xl px-2.5 py-4 text-[13px] font-medium ${keys === value ? "bg-[color-mix(in_srgb,var(--gc-primary)_14%,transparent)] shadow-[inset_0_0_0_2px_var(--gc-primary-h)]" : "bg-gc-fill shadow-[inset_0_0_0_1px_var(--gc-line)] hover:bg-gc-fill-h"}`}
                    >
                      <span className="inline-flex gap-[3px]">
                        {keyNames(value).map((name) => (
                          <b key={name} className="grid h-6 min-w-6 place-items-center rounded-md bg-gc-fill px-1.5 text-[12px] font-[550] shadow-[inset_0_0_0_1px_var(--gc-line),0_1px_0_var(--gc-line)]">
                            {name}
                          </b>
                        ))}
                      </span>
                      {t(label)}
                    </button>
                  ))}
                </div>
                {blocked && <PrintScreenHelp windows={reserved} onRetry={retry} />}
              </>
            )}
            {step === 1 && (
              <div className="w-full rounded-xl bg-gc-fill px-3.5">
                <FolderRow folder={folder} refused={refused} onPick={pick} />
              </div>
            )}
            {step === 2 && (
              <div className="grid justify-items-center gap-3">
                <button className={primary} onClick={() => call("selection_start", { start: "area" }).catch(console.error)}>
                  {t("welcome.tryButton")}
                </button>
                <p role="status" className={`text-[14px] ${captured ? "text-gc-ink" : "text-gc-muted"}`}>
                  {t(captured ? "welcome.tried" : "welcome.tryHint")}
                </p>
              </div>
            )}
            {step === 3 && (
              <div className="w-full rounded-xl bg-gc-fill px-3.5">
                <div className="flex min-h-[46px] items-center gap-4 py-[9px] text-left">
                  <span className="flex-1 text-[14px] font-medium">{t("prefs.autostart")}</span>
                  <Switch label={t("prefs.autostart")} checked={autostart} onChange={(on) => call("autostart_set", { on }).then(setAutostart).catch(console.error)} />
                </div>
              </div>
            )}
          </div>

          <div className="mt-1 flex w-full justify-between">
            <button className={secondary} disabled={step === 0} onClick={() => setStep(step - 1)}>
              {t("welcome.back")}
            </button>
            {step === 0 && (
              <button className={primary} onClick={chooseShortcut}>
                {t(blocked ? "welcome.continueAnyway" : "welcome.continue")}
              </button>
            )}
            {(step === 1 || step === 2) && (
              <button className={primary} onClick={() => setStep(step + 1)}>
                {t(step === 2 && !captured ? "welcome.skip" : "welcome.continue")}
              </button>
            )}
            {step === 3 && (
              <button className={primary} onClick={finish}>
                {t("welcome.finish")}
              </button>
            )}
          </div>
        </div>
      </Glass>
    </div>
  );
}
