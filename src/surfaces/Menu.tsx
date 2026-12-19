import { getCurrentWindow } from "@tauri-apps/api/window";
import { type KeyboardEvent, type ReactNode, useEffect, useRef, useState } from "react";
import { type Action, type HistoryAction, type Mode, type PinAction, type ShortcutsView, type StackAction, type ThumbAction, call } from "../commands";
import { Glass } from "../components/Glass";
import { icons } from "../components/icon";
import { t } from "../i18n";
import { appSettings } from "../settings";
import { keyNames } from "../shortcuts";


/** `plain`: Shift was held at the pick, the capture leaves without the preset of every capture. `accent`: the entry
 * stands out in the primary color. */
type Entry = { icon: ReactNode; label: string; keys?: string; accent?: boolean; run: (plain: boolean) => Promise<unknown> };

/** Right-click menu of thumbnail `id`; a recording's has nothing that works on an image, and the retouch when it
 * opens it (`retouch`). Keep `MENU_HEIGHT` and `RECORDING_MENU_HEIGHT` in thumbs.rs at the height of these rows. */
const thumbGroups = (id: number, recording: boolean, retouch: boolean): Entry[][] => {
  const one = (action: ThumbAction) => () => call("thumb_do", { action, id });
  const all = (action: StackAction) => () => call("thumb_do", { action });
  return [
    ...(retouch ? [[{ icon: icons.video, label: t("menu.retouch"), keys: "Ctrl E", run: one("annotate") }]] : []),
    ...(recording ? [] : [[
      { icon: icons.annotate, label: t("menu.annotate"), keys: "Ctrl E", run: one("annotate") },
      { icon: icons.pin, label: t("menu.pin"), run: one("pin") },
      { icon: icons.rotate, label: t("menu.rotate"), run: one("rotate") },
      { icon: icons.flip, label: t("menu.flip"), run: one("flip") },
    ]]),
    [
      { icon: icons.copy, label: t("thumb.copy"), keys: "Ctrl C", run: one("copy") },
      ...(recording ? [] : [{ icon: icons.text, label: t("menu.copyText"), run: one("copy_text") }]),
      { icon: icons.folder, label: t("menu.copyPath"), run: one("copy_path") },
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
      { icon: icons.text, label: t("menu.copyText"), run: one("copy_text") },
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

/** Right-click menu of history entry `id`; a recording's has neither annotate nor pin. Keep `MENU_HEIGHT` and
 * `RECORDING_MENU_HEIGHT` in history.rs at the height of these rows. */
const historyGroups = (id: number, recording: boolean): Entry[][] => {
  const one = (action: HistoryAction) => () => call("history_do", { action, id });
  return [
    ...(recording ? [] : [[
      { icon: icons.annotate, label: t("menu.annotate"), run: one("annotate") },
      { icon: icons.pin, label: t("menu.pin"), run: one("pin") },
    ]]),
    [
      { icon: icons.folder, label: t("menu.copyPath"), run: one("copy_path") },
      { icon: icons.trash, label: t("history.delete"), keys: t("key.delete"), run: one("delete") },
    ],
  ];
};

/** A menu: the tray menu, or the menu of a thumbnail, a pin or a history entry when the route names one (`&thumb=<id>`, `&pin=<id>`, `&history=<id>`). The core closes its window as soon as it loses the focus. */
export function Menu() {
  const route = new URLSearchParams(location.search);
  const [thumb, pin, history] = [route.get("thumb"), route.get("pin"), route.get("history")];
  const recording = route.get("recording") === "1";
  const retouch = route.get("retouch") === "1";
  // A newer version found since launch: its download comes first (`tray_menu_height` in surfaces.rs counts it).
  const update = route.get("update");
  const mode = (mode: Mode) => (plain: boolean) => call("capture_mode", { mode, plain });
  // Each entry recalls the shortcut the preferences give its action, when it has one that is on.
  const [shortcuts, setShortcuts] = useState<ShortcutsView>();
  useEffect(() => void (thumb || pin || history || call("shortcuts_get").then(setShortcuts)), []);
  const keysOf = (action: Action) => {
    const row = shortcuts?.rows.find((one) => one.action === action);
    return row?.on && row.keys ? keyNames(row.keys).join(" ") : undefined;
  };
  // Grouped by nature of action; each feature adds its entry to its group. Keep `TRAY_MENU` in surfaces.rs at this height.
  const groups: Entry[][] = thumb ? thumbGroups(Number(thumb), recording, retouch) : pin ? pinGroups(Number(pin)) : history ? historyGroups(Number(history), recording) : [
    ...(update ? [[{ icon: icons.save, label: t("menu.update").replace("{version}", update), accent: true, run: () => call("updates_get") }]] : []),
    [{ icon: icons.bar, label: t("menu.bar"), keys: keysOf("bar"), run: () => call("selection_start", { start: "bar" }) }],
    [
      { icon: icons.area, label: t("menu.captureArea"), keys: keysOf("area"), run: () => call("selection_start", { start: "area" }) },
      { icon: icons.annotate, label: t("menu.editArea"), keys: keysOf("areaEditor"), run: () => call("selection_start", { start: "editor" }) },
      { icon: icons.text, label: t("menu.captureText"), keys: keysOf("areaText"), run: () => call("selection_start", { start: "area", then: "text" }) },
      { icon: icons.previous, label: t("menu.previous"), keys: keysOf("previous"), run: mode("previous") },
      { icon: icons.fullscreen, label: t("menu.fullscreen"), keys: keysOf("fullscreen"), run: mode("fullscreen") },
      { icon: icons.window, label: t("menu.window"), keys: keysOf("window"), run: mode("window") },
      { icon: icons.scroll, label: t("menu.scrolling"), keys: keysOf("scrolling"), run: () => call("selection_start", { start: "scroll" }) },
      { icon: icons.timer, label: `${t("menu.timer")} · ${route.get("timer")} s`, keys: keysOf("timer"), run: mode("timer") },
    ],
    // While a recording runs, the group stops it or pauses it.
    recording
      ? [
          { icon: icons.record, label: t("menu.recordStop"), keys: keysOf("recordArea"), run: () => call("record_do", { action: "stop" }) },
          { icon: icons.pause, label: t("action.recordPause"), keys: keysOf("recordPause"), run: () => call("record_do", { action: "pause" }) },
        ]
      : [
          { icon: icons.record, label: t("menu.record"), keys: keysOf("recordArea"), run: () => call("selection_start", { start: "record" }) },
          { icon: icons.fullscreen, label: t("menu.recordScreen"), keys: keysOf("recordScreen"), run: () => call("record_screen") },
        ],
    [
      { icon: icons.annotate, label: t("menu.newEditor"), run: () => call("editor_open", { from: "empty" }) },
      { icon: icons.image, label: t("menu.openFile"), run: () => call("editor_open", { from: "file" }) },
      { icon: icons.paste, label: t("menu.openClipboard"), run: () => call("editor_open", { from: "clipboard" }) },
      { icon: icons.pin, label: t("menu.pinFile"), run: () => call("pin_open") },
    ],
    [
      { icon: icons.clock, label: t("history.title"), keys: keysOf("history"), run: () => call("history_open") },
      { icon: icons.folder, label: t("library.title"), run: () => call("library_open") },
    ],
    [
      {
        icon: icons.hide,
        // Says what a click will do.
        label: t(route.get("icons") === "0" ? "menu.showIcons" : "menu.hideIcons"),
        keys: keysOf("icons"),
        run: mode("icons"),
      },
    ],
    [
      // Says what a click will do, like the icons entry.
      {
        icon: icons.agent,
        label: t(appSettings().agents ? "menu.agentsOff" : "menu.agentsOn"),
        run: () => call("agents_set", { on: !appSettings().agents }),
      },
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
                  className={`group flex h-7 w-full items-center gap-2.5 rounded-[7px] px-[9px] text-left outline-none! focus:bg-gc-primary focus:text-white ${entry.accent ? "font-semibold text-gc-primary-text" : ""}`}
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
