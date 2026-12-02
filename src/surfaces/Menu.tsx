import { getCurrentWindow } from "@tauri-apps/api/window";
import { type KeyboardEvent, type ReactNode, useEffect, useRef } from "react";
import { type HistoryAction, type Mode, type PinAction, type StackAction, type ThumbAction, call } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { t } from "../i18n";


/** `plain`: Shift was held at the pick, the capture leaves without the preset of every capture. */
type Entry = { icon: ReactNode; label: string; keys?: string; run: (plain: boolean) => Promise<unknown> };

/** Right-click menu of thumbnail `id`. Keep `MENU_HEIGHT` in thumbs.rs at the height of these rows. */
const thumbGroups = (id: number): Entry[][] => {
  const one = (action: ThumbAction) => () => call("thumb_do", { action, id });
  const all = (action: StackAction) => () => call("thumb_do", { action });
  return [
    [
      { icon: icons.annotate, label: t("menu.annotate"), keys: "Ctrl E", run: one("annotate") },
      { icon: icons.pin, label: t("menu.pin"), run: one("pin") },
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

/** Right-click menu of pin `id`. Keep `MENU_HEIGHT` in pins.rs at the height of these rows. */
const pinGroups = (id: number): Entry[][] => {
  const one = (action: PinAction) => () => call("pin_do", { action, id });
  return [
    [
      { icon: icons.copy, label: t("thumb.copy"), keys: "Ctrl C", run: one("copy") },
      { icon: icons.save, label: t("thumb.save"), keys: "Ctrl S", run: one("save") },
      { icon: icons.annotate, label: t("menu.annotate"), keys: "Ctrl E", run: one("annotate") },
    ],
    [{ icon: icons.lock, label: t("pin.lock"), run: one("lock") }],
    [
      { icon: icons.quit, label: t("window.close"), keys: "Esc", run: one("close") },
      { icon: icons.quit, label: t("pin.closeAll"), run: one("close_all") },
    ],
  ];
};

/** Right-click menu of history entry `id`. Keep `MENU_HEIGHT` in history.rs at the height of these rows. */
const historyGroups = (id: number): Entry[][] => {
  const one = (action: HistoryAction) => () => call("history_do", { action, id });
  return [
    [
      { icon: icons.annotate, label: t("menu.annotate"), run: one("annotate") },
      { icon: icons.pin, label: t("menu.pin"), run: one("pin") },
    ],
    [{ icon: icons.trash, label: t("history.delete"), keys: t("key.delete"), run: one("delete") }],
  ];
};

/** A menu: the tray menu, or the menu of a thumbnail, a pin or a history entry when the route names one (`&thumb=<id>`, `&pin=<id>`, `&history=<id>`). The core closes its window as soon as it loses the focus. */
export function Menu() {
  const route = new URLSearchParams(location.search);
  const [thumb, pin, history] = [route.get("thumb"), route.get("pin"), route.get("history")];
  const mode = (mode: Mode) => (plain: boolean) => call("capture_mode", { mode, plain });
  const [shift, alt] = [t("key.shift"), t("key.alt")];
  // Grouped by nature of action; each feature adds its entry to its group. Keep `TRAY_MENU` in surfaces.rs at this height.
  // ponytail: the shortcuts are written here until the preferences make them editable; the core will then send them.
  const groups: Entry[][] = thumb ? thumbGroups(Number(thumb)) : pin ? pinGroups(Number(pin)) : history ? historyGroups(Number(history)) : [
    [{ icon: icons.bar, label: t("menu.bar"), keys: `Ctrl ${shift} 5`, run: () => call("selection_start", { start: "bar" }) }],
    [
      { icon: icons.area, label: t("menu.captureArea"), keys: `Ctrl ${shift} 1`, run: () => call("selection_start", { start: "area" }) },
      { icon: icons.annotate, label: t("menu.editArea"), keys: `Ctrl ${shift} 2`, run: () => call("selection_start", { start: "editor" }) },
      { icon: icons.previous, label: t("menu.previous"), keys: `Ctrl ${alt} ${shift} 1`, run: mode("previous") },
      { icon: icons.fullscreen, label: t("menu.fullscreen"), keys: `Ctrl ${shift} 3`, run: mode("fullscreen") },
      { icon: icons.window, label: t("menu.window"), keys: `Ctrl ${shift} 4`, run: mode("window") },
      { icon: icons.timer, label: `${t("menu.timer")} · ${route.get("timer")} s`, keys: `Ctrl ${alt} ${shift} 3`, run: mode("timer") },
    ],
    [
      { icon: icons.image, label: t("menu.openFile"), run: () => call("editor_open", { from: "file" }) },
      { icon: icons.paste, label: t("menu.openClipboard"), run: () => call("editor_open", { from: "clipboard" }) },
      { icon: icons.pin, label: t("menu.pinFile"), run: () => call("pin_open") },
    ],
    [
      // ponytail: no shortcut while Ctrl Shift 7 hides the pins; the preferences (T12) settle it.
      { icon: icons.clock, label: t("history.title"), run: () => call("history_open") },
      { icon: icons.folder, label: t("library.title"), run: () => call("library_open") },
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
                  onClick={(event) => entry.run(event.shiftKey).catch(console.error).finally(close)}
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
