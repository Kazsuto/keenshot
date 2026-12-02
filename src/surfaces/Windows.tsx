import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { type Listed, type Settings, call } from "../commands";
import { Glass } from "../components/Glass";
import { t } from "../i18n";

/** The window picker: every open window in a grid, covered ones included. A click captures one; Escape cancels. */
export function Windows() {
  const [windows, setWindows] = useState<Listed[]>();
  const [settings, setSettings] = useState<Settings>();

  useEffect(() => {
    call("windows_list").then(setWindows);
    call("settings_get").then(setSettings);
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && getCurrentWindow().close();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Applied at once, like every setting.
  const change = (patch: Partial<Settings>) => {
    if (!settings) return;
    const next = { ...settings, ...patch };
    setSettings(next);
    call("settings_set", { settings: next }).catch(console.error);
  };

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="h-full rounded-[18px]">
        <div className="flex h-full flex-col gap-3 p-3.5">
          <h1 className="px-1 text-[14px] font-semibold">{t("windows.title")}</h1>
          <div className="-mx-1 grid min-h-0 flex-1 auto-rows-min grid-cols-3 gap-2.5 overflow-y-auto px-1">
            {windows?.length === 0 && <p className="col-span-3 py-8 text-center text-gc-muted">{t("windows.empty")}</p>}
            {windows?.map((listed, index) => <Tile key={listed.id} listed={listed} first={index === 0} />)}
          </div>
          {settings && (
            <div className="flex flex-wrap items-center gap-3.5 text-[13px] font-semibold">
              <div role="radiogroup" aria-label={t("prefs.windowBackground")} className="inline-flex gap-0.5 rounded-[11px] bg-gc-fill p-[3px]">
                {([true, false] as const).map((wallpaper) => (
                  <button
                    key={String(wallpaper)}
                    role="radio"
                    aria-checked={settings.windowWallpaper === wallpaper}
                    onClick={() => change({ windowWallpaper: wallpaper })}
                    className={`h-[26px] rounded-lg px-[11px] text-[12.5px] font-semibold ${settings.windowWallpaper === wallpaper ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "text-gc-ink-2 hover:bg-gc-fill-h"}`}
                  >
                    {t(wallpaper ? "windows.wallpaper" : "windows.transparent")}
                  </button>
                ))}
              </div>
              <label className="inline-flex items-center gap-2">
                <input
                  type="checkbox"
                  checked={settings.windowShadow}
                  onChange={(event) => change({ windowShadow: event.target.checked })}
                  className="size-[15px] accent-gc-primary"
                />
                {t("windows.shadow")}
              </label>
              <span className="ml-auto text-[12px] font-medium text-gc-muted">{t("windows.keys")}</span>
            </div>
          )}
          <p className="px-1 text-[12px] font-medium text-gc-muted">{t("windows.hint")}</p>
        </div>
      </Glass>
    </div>
  );
}

/** One window: its picture and its title. */
function Tile({ listed, first }: { listed: Listed; first: boolean }) {
  const [image, setImage] = useState<string>();

  useEffect(() => {
    let url = "";
    call("window_image", { id: listed.id })
      .then((png) => setImage((url = URL.createObjectURL(new Blob([png], { type: "image/png" })))))
      .catch(console.error);
    return () => URL.revokeObjectURL(url);
  }, [listed.id]);

  return (
    <button
      autoFocus={first}
      onClick={(event) =>
        call("window_capture", { id: listed.id, held: { ctrl: event.ctrlKey, shift: event.shiftKey, alt: event.altKey } }).catch(console.error)
      }
      className="group grid min-w-0 gap-1.5 rounded-[11px] p-[7px] pb-1.5 text-left text-[12px] leading-[18px] font-medium text-gc-ink-2 hover:bg-gc-fill-h hover:text-gc-ink focus-visible:bg-gc-fill-h"
    >
      <span className="grid aspect-[1.55] place-items-center overflow-hidden rounded-[5px] bg-gc-fill group-hover:shadow-[0_0_0_2px_var(--gc-primary-h)]">
        {image && <img src={image} alt="" className="max-h-full max-w-full object-contain" />}
      </span>
      <span className="truncate">{listed.title}</span>
    </button>
  );
}
