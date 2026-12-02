// The typed contract between the UI and the Rust core.
// Keep it in sync with src-tauri/src/commands.rs: one entry per #[tauri::command].
import { type InvokeArgs, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type AppInfo = { name: string; version: string };

/** What the thumbnail window draws, newest first. `menu` is the thumbnail whose right-click menu is open. */
export type ThumbsState = { thumbs: { id: number; rev: number }[]; hidden: boolean; menu: number | null };

/** Actions on one thumbnail; they need its `id`. */
export type ThumbAction =
  | "copy"
  | "save"
  | "save_as"
  | "close"
  | "delete"
  | "rotate"
  | "flip"
  | "reveal"
  | "menu";
/** Actions on the whole stack the UI sends; the core also binds others to global shortcuts. `hide` hides it or shows it again. */
export type StackAction = "hide" | "close_all";

type Commands = {
  app_info: () => AppInfo;
  quit: () => void;
  preferences_open: () => void;
  /** Starts an area selection: dims every screen. */
  selection_start: () => void;
  /** Ends the selection and captures this rectangle of the calling overlay's screen, in physical pixels. */
  selection_capture: (area: { x: number; y: number; width: number; height: number }) => void;
  /** The overlay page has loaded and listens: the core may warm its window up. */
  overlay_ready: () => void;
  /** Ends the selection on every screen. */
  overlay_dismiss: () => void;
  /** Hides the calling overlay, once its page has painted its empty state. */
  overlay_hide: () => void;
  /** BMP shot of the screen behind the calling window, at a quarter of its size. */
  glass_backdrop: () => ArrayBuffer;
  thumbs_state: () => ThumbsState;
  /** PNG of a thumbnail's image, at the size its box shows. */
  thumb_image: (thumb: { id: number }) => ArrayBuffer;
  thumb_do: (request: { action: ThumbAction; id: number } | { action: StackAction }) => void;
  /** The pointer entered thumbnail `id`, or left the one it was on (`null`). */
  thumb_hover: (thumb: { id: number | null }) => void;
  /** Drags the file of a thumbnail out of KeenShot; resolves once the mouse button is released. */
  thumb_drag: (thumb: { id: number }) => void;
};

export const call = <K extends keyof Commands>(name: K, ...args: Parameters<Commands[K]>) =>
  invoke<ReturnType<Commands[K]>>(name, (args as unknown[])[0] as InvokeArgs | undefined);

/** Events the core emits to the UI. */
type Events = {
  "overlay:show": null;
  "overlay:reset": null;
  "thumbs:state": ThumbsState;
  /** An action succeeded on a thumbnail, which confirms it. */
  "thumbs:done": { id: number; what: "copied" | "saved" };
};

export const on = <K extends keyof Events>(name: K, handler: (payload: Events[K]) => void) =>
  listen<Events[K]>(name, (event) => handler(event.payload));
