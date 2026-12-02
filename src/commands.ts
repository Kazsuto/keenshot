// The typed contract between the UI and the Rust core.
// Keep it in sync with src-tauri/src/commands.rs: one entry per #[tauri::command].
import { type InvokeArgs, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type AppInfo = { name: string; version: string };

/** What the thumbnail window draws, newest first. `menu` is the thumbnail whose right-click menu is open. */
export type ThumbsState = { thumbs: { id: number; rev: number }[]; hidden: boolean; menu: number | null };

export type Format = "png" | "jpeg" | "webp" | "avif";

/** The user's settings, as `settings.rs` keeps them. */
export type Settings = {
  /** `null` is the Pictures\KeenShot folder. Changed through `folder_pick` only. */
  folder: string | null;
  /** File name template: text and `{token}`s. */
  template: string;
  /** The next value of `{counter}`. */
  counter: number;
  format: Format;
  /** 1 to 100, for JPEG, WebP and AVIF. */
  quality: number;
  downscale: boolean;
  border: boolean;
  /** What follows an image capture. */
  after: { thumbnail: boolean; copy: boolean; save: boolean };
};

/** The captures folder, and whether KeenShot can write to it. */
export type Folder = { path: string; usable: boolean };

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
  settings_get: () => Settings;
  /** Writes the settings, the folder and the counter aside; returns what is now in force. */
  settings_set: (request: { settings: Settings }) => Settings;
  /** The file name the template would give a capture taken now. */
  name_preview: (request: { template: string }) => string;
  folder_info: () => Folder;
  /** Asks for a new captures folder; an unusable one comes back refused. `null` when cancelled. */
  folder_pick: () => Folder | null;
};

export const call = <K extends keyof Commands>(name: K, ...args: Parameters<Commands[K]>) =>
  invoke<ReturnType<Commands[K]>>(name, (args as unknown[])[0] as InvokeArgs | undefined);

/** Events the core emits to the UI. */
type Events = {
  "overlay:show": null;
  "overlay:reset": null;
  "thumbs:state": ThumbsState;
  /** An action succeeded on a thumbnail, which confirms it, or the captures folder refused its file. */
  "thumbs:done": { id: number; what: "copied" | "saved" | "unusable" };
};

export const on = <K extends keyof Events>(name: K, handler: (payload: Events[K]) => void) =>
  listen<Events[K]>(name, (event) => handler(event.payload));
