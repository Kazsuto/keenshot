import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { type Listed, type Settings, call } from "../commands";
import { Glass } from "../components/Glass";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { Seg } from "./Preferences";

/** Opened by a `keenshot://` link, which any web page can open: no tile waits for Enter. */
const linked = new URLSearchParams(location.search).has("link");

/** The window picker: every open window in a grid, covered ones included. A click captures one; Escape cancels. */
export function Windows() {
  const [windows, setWindows] = useState<Listed[]>();
  const settings = appSettings();

  useEffect(() => {
    call("windows_list").then(setWindows);
    const onKey = (event: KeyboardEvent) => event.key === "Escape" && getCurrentWindow().close();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Applied at once, like every setting: the page renders again when the core has kept it.
  const change = (patch: Partial<Settings>) => call("settings_set", { settings: { ...settings, ...patch } }).catch(console.error);

  return (
    <div className="h-full p-(--gc-margin)">
      <Glass thickness="standard" className="h-full rounded-[18px]">
        <div className="flex h-full flex-col gap-3 p-3.5">
          <h1 className="px-1 text-[14px] font-semibold">{t("windows.title")}</h1>
          <div className="-mx-1 grid min-h-0 flex-1 auto-rows-min grid-cols-3 gap-2.5 overflow-y-auto px-1">
            {windows?.length === 0 && <p className="col-span-3 py-8 text-center text-gc-muted">{t("windows.empty")}</p>}
            {windows?.map((listed, index) => <Tile key={listed.id} listed={listed} first={index === 0 && !linked} />)}
          </div>
          <div className="flex flex-wrap items-center gap-3.5 text-[13px] font-semibold">
            <Seg
              label={t("prefs.windowBackground")}
              options={[["wallpaper", t("windows.wallpaper")], ["transparent", t("windows.transparent")]]}
              value={settings.windowWallpaper ? "wallpaper" : "transparent"}
              onChange={(background) => change({ windowWallpaper: background === "wallpaper" })}
            />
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
