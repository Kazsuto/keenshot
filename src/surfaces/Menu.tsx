import { getCurrentWindow } from "@tauri-apps/api/window";
import { type KeyboardEvent, type ReactNode, useEffect, useRef } from "react";
import { type Mode, type StackAction, type ThumbAction, call } from "../commands";
import { Glass } from "../components/Glass";
import { iconMaker } from "../components/icon";
import { t } from "../i18n";

const icon = iconMaker(16, 1.5);
const icons = {
  area: icon(<path d="M2 5.5V3a1 1 0 0 1 1-1h2.5M10.5 2H13a1 1 0 0 1 1 1v2.5M14 10.5V13a1 1 0 0 1-1 1h-2.5M5.5 14H3a1 1 0 0 1-1-1v-2.5" />),
  preferences: icon(<path d="M2 4.5h4M10 4.5h4M2 11.5h6M12 11.5h2M8 3v3M10 10v3" />),
  quit: icon(<path d="M4 4l8 8M12 4l-8 8" />),
  rotate: icon(<path d="M3 3v3.5h3.5M3.4 6.5A5 5 0 1 1 3 9.5" />),
  flip: icon(<path d="M8 2v12M5.5 4.5L2 8l3.5 3.5zM10.5 4.5L14 8l-3.5 3.5z" />),
  copy: icon(<path d="M5.5 5.5v-2a1 1 0 0 1 1-1h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-2M3.5 5.5h6a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-6a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1z" />),
  save: icon(<path d="M8 2.5v7.5M5 7l3 3 3-3M3 13.5h10" />),
  folder: icon(<path d="M2 4.5a1 1 0 0 1 1-1h3l1.5 1.5H13a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1H3a1 1 0 0 1-1-1z" />),
  trash: icon(<path d="M2.5 4.5h11M6 4.5v-2h4v2M4 4.5l.7 9h6.6l.7-9" />),
  hide: icon(<path d="M2 8s2.2-4 6-4 6 4 6 4-2.200 4-6 4-6-4-6-4zM2.5 13.5l11-11" />),
  previous: icon(<path d="M3 8a5 5 0 1 0 1.6-3.7M3 2.5v3h3" />),
  fullscreen: icon(<path d="M3 2.5h10a1.5 1.5 0 0 1 1.5 1.5v6a1.5 1.5 0 0 1-1.5 1.5H3A1.5 1.5 0 0 1 1.5 10V4A1.5 1.5 0 0 1 3 2.5zM5.5 14h5" />),
  window: icon(<path d="M3.5 2.5h9a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2zM1.5 6h13" />),
  timer: icon(<path d="M8 4a5 5 0 1 1 0 10A5 5 0 0 1 8 4zM8 6.5V9l1.8 1.2M6.5 1.5h3" />),
};

type Entry = { icon: ReactNode; label: string; keys?: string; run: () => Promise<unknown> };

/** Right-click menu of thumbnail `id`. Keep `MENU_HEIGHT` in thumbs.rs at the height of these rows. */
const thumbGroups = (id: number): Entry[][] => {
  const one = (action: ThumbAction) => () => call("thumb_do", { action, id });
  const all = (action: StackAction) => () => call("thumb_do", { action });
  return [
    [
      { icon: icons.rotate, label: t("menu.rotate"), run: one("rotate") },
      { icon: icons.flip, label: t("menu.flip"), run: one("flip") },
    ],
    [
      { icon: icons.copy, label: t("thumb.copy"), keys: "Ctrl C", run: one("copy") },
      { icon: icons.save, label: t("menu.saveAs"), run: one("save_as") },
      { icon: icons.folder, label: t("menu.reveal"), run: one("reveal") },
      { icon: icons.trash, label: t("menu.trash"), run: one("delete") },
    ],
    [
      { icon: icons.hide, label: t("menu.hide"), run: all("hide") },
      { icon: icons.quit, label: t("menu.closeAll"), run: all("close_all") },
    ],
  ];
};

/** A menu: the tray menu, or the menu of a thumbnail when the route names one (`&thumb=<id>`). The core closes its window as soon as it loses the focus. */
export function Menu() {
  const route = new URLSearchParams(location.search);
  const thumb = route.get("thumb");
  const mode = (mode: Mode) => () => call("capture_mode", { mode });
  const [shift, alt] = [t("key.shift"), t("key.alt")];
  // Grouped by nature of action; each feature adds its entry to its group. Keep `TRAY_MENU` in surfaces.rs at this height.
  // ponytail: the shortcuts are written here until the preferences make them editable; the core will then send them.
  const groups: Entry[][] = thumb ? thumbGroups(Number(thumb)) : [
    [
      { icon: icons.area, label: t("menu.captureArea"), keys: `Ctrl ${shift} 1`, run: () => call("selection_start") },
      { icon: icons.previous, label: t("menu.previous"), keys: `Ctrl ${alt} ${shift} 1`, run: mode("previous") },
      { icon: icons.fullscreen, label: t("menu.fullscreen"), keys: `Ctrl ${shift} 3`, run: mode("fullscreen") },
      { icon: icons.window, label: t("menu.window"), keys: `Ctrl ${shift} 4`, run: mode("window") },
      { icon: icons.timer, label: `${t("menu.timer")} · ${route.get("timer")} s`, keys: `Ctrl ${alt} ${shift} 3`, run: mode("timer") },
    ],
    [
      {
        icon: icons.hide,
        // Says what a click will do.
        label: t(route.get("icons") === "0" ? "menu.showIcons" : "menu.hideIcons"),
        keys: `Ctrl ${alt} ${shift} D`,
        run: mode("icons"),
      },
    ],
    [
      { icon: icons.preferences, label: t("preferences.title"), run: () => call("preferences_open") },
      { icon: icons.quit, label: t("menu.quit"), run: () => call("quit") },
    ],
  ];

  const list = useRef<HTMLDivElement>(null);
  const close = () => getCurrentWindow().close();
  useEffect(() => list.current?.querySelector("button")?.focus(), []);

  const onKey = (event: KeyboardEvent) => {
    if (event.key === "Escape") close();
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    event.preventDefault();
    const buttons = [...list.current!.querySelectorAll("button")];
    const next = buttons.indexOf(document.activeElement as HTMLButtonElement) + (event.key === "ArrowDown" ? 1 : -1);
    buttons[(next + buttons.length) % buttons.length].focus();
  };

  return (
    // The transparent margin around the glass counts as outside the menu.
    <div className="h-full p-(--gc-margin)" onPointerDown={(event) => event.target === event.currentTarget && close()}>
      <Glass thickness="standard" className="h-full rounded-xl">
        <div ref={list} role="menu" onKeyDown={onKey} className="p-[5px] font-medium">
          {groups.map((entries, index) => (
            <div key={index}>
              {index > 0 && <hr className="mx-[9px] my-[5px] h-px border-0 bg-gc-line" />}
              {entries.map((entry) => (
                <button
                  key={entry.label}
                  role="menuitem"
                  // A pick closes the menu, unless a dialog it opened took the focus and closed it already.
                  onClick={() => entry.run().catch(console.error).finally(close)}
                  onPointerEnter={(event) => event.currentTarget.focus()}
                  className="group flex h-7 w-full items-center gap-2.5 rounded-[7px] px-[9px] text-left outline-none! focus:bg-gc-primary focus:text-white"
                >
                  {entry.icon}
                  {entry.label}
                  {entry.keys && (
                    <span className="ml-auto text-[12px] leading-none text-gc-muted tabular-nums group-focus:text-white/80">
                      {entry.keys}
                    </span>
                  )}
                </button>
              ))}
            </div>
          ))}
        </div>
      </Glass>
    </div>
  );
}
