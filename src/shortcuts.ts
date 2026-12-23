import { type Action, call, studio } from "./commands";
import { type Key, t } from "./i18n";

/** The actions of the shortcuts page, by group. */
export const SHORTCUT_GROUPS: [Key, Action[]][] = [
  ["shortcuts.general", ["bar", "history", "reopen", "icons"]],
  ["shortcuts.captures", ["area", "areaEditor", "areaText", "areaCopy", "areaSave", "areaPin", "previous", "fullscreen", "window", "timer", "scrolling"]],
  ["shortcuts.recording", ["recordScreen", "recordArea", "recordPause", ...(studio ? (["recordMark", "recordTools", "recordDraw"] as const) : [])]],
  ["shortcuts.stack", ["closeAll", "pinsHide"]],
];

export const actionLabel = (action: Action) => t(`action.${action}`);

/** Takes every shortcut again after `shortcuts_suspend`, and tells which ones Windows or another application refused. */
export const reloadShortcuts = () => call("shortcuts_suspend", { on: false }).then(() => call("shortcuts_get"));

/** What each key of `keys` (`Ctrl+Shift+Digit1`) is called on the keyboard: Ctrl, Maj, 1. */
export function keyNames(keys: string): string[] {
  return keys
    .split("+")
    .filter(Boolean)
    .map((key) => {
      if (key === "Shift") return t("key.shift");
      if (key === "Super") return t("key.win");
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
