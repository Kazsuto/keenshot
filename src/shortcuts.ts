import type { Action } from "./commands";
import { type Key, t } from "./i18n";

/** The actions of the shortcuts page, by group, with their label. */
export const SHORTCUT_GROUPS: [Key, [Action, Key][]][] = [
  [
    "shortcuts.general",
    [
      ["bar", "action.bar"],
      ["history", "action.history"],
      ["reopen", "action.reopen"],
      ["icons", "action.icons"],
    ],
  ],
  [
    "shortcuts.captures",
    [
      ["area", "action.area"],
      ["areaEditor", "action.areaEditor"],
      ["previous", "action.previous"],
      ["fullscreen", "action.fullscreen"],
      ["window", "action.window"],
      ["timer", "action.timer"],
      ["scrolling", "action.scrolling"],
    ],
  ],
  [
    "shortcuts.recording",
    [
      ["recordScreen", "action.recordScreen"],
      ["recordArea", "action.recordArea"],
      ["recordPause", "action.recordPause"],
    ],
  ],
  [
    "shortcuts.stack",
    [
      ["thumbsHide", "action.thumbsHide"],
      ["saveAll", "action.saveAll"],
      ["closeAll", "action.closeAll"],
      ["pinsHide", "action.pinsHide"],
    ],
  ],
];

export const actionLabel = (action: Action) => t(SHORTCUT_GROUPS.flatMap(([, rows]) => rows).find(([one]) => one === action)![1]);

/** What each key of `keys` (`Ctrl+Shift+Digit1`) is called on the keyboard: Ctrl, Maj, 1. */
export function keyNames(keys: string): string[] {
  return keys
    .split("+")
    .filter(Boolean)
    .map((key) => {
      if (key === "Shift") return t("key.shift");
      if (key === "Super") return "Win";
      if (key === "PrintScreen") return t("key.printScreen");
      if (key.startsWith("Key") || key.startsWith("Digit")) return key.replace(/^(Key|Digit)/, "");
      if (key.startsWith("Numpad")) return `Num ${key.slice(6)}`;
      return ARROWS[key] ?? key;
    });
}
const ARROWS: Record<string, string> = { ArrowUp: "↑", ArrowDown: "↓", ArrowLeft: "←", ArrowRight: "→" };

const MODIFIERS = ["Control", "Alt", "Shift", "Meta", "AltGraph"];

/** The keys of a key press as the core reads them, modifiers first; `null` while only modifiers are down. */
export function keysOf(event: KeyboardEvent): string | null {
  const held = [event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift", event.metaKey && "Super"].filter(Boolean);
  if (MODIFIERS.includes(event.key) || !event.code) return null;
  return [...held, event.code].join("+");
}

/** The modifiers held, for the field to show while the user builds a combination. */
export const heldOf = (event: KeyboardEvent) =>
  [event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift", event.metaKey && "Super"].filter(Boolean).join("+");
