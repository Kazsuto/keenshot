import { getCurrentWindow } from "@tauri-apps/api/window";
import { type KeyboardEvent, type ReactNode, useEffect, useRef } from "react";
import { call } from "../commands";
import { Glass } from "../components/Glass";
import { t } from "../i18n";

const icon = (path: ReactNode) => (
  <svg
    width="16"
    height="16"
    viewBox="0 0 16 16"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.5"
    strokeLinecap="round"
    strokeLinejoin="round"
  >
    {path}
  </svg>
);
const icons = {
  area: icon(<path d="M2 5.5V3a1 1 0 0 1 1-1h2.5M10.5 2H13a1 1 0 0 1 1 1v2.5M14 10.5V13a1 1 0 0 1-1 1h-2.5M5.5 14H3a1 1 0 0 1-1-1v-2.5" />),
  preferences: icon(<path d="M2 4.5h4M10 4.5h4M2 11.5h6M12 11.5h2M8 3v3M10 10v3" />),
  quit: icon(<path d="M4 4l8 8M12 4l-8 8" />),
};

type Entry = { icon: ReactNode; label: string; keys?: string; run: () => Promise<unknown> };

/** Tray menu. The core closes its window as soon as it loses the focus. */
export function Menu() {
  // Grouped by nature of action; each feature adds its entry to its group. Keep `MENU` in surfaces.rs at this height.
  // ponytail: the shortcut is written here until the preferences make it editable; the core will then send it.
  const groups: Entry[][] = [
    [
      {
        icon: icons.area,
        label: t("menu.captureArea"),
        keys: `Ctrl ${t("key.shift")} 1`,
        run: () => call("selection_start"),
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
                  // Opening another surface takes the focus, which closes the menu.
                  onClick={() => entry.run().catch(console.error)}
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
