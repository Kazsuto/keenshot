// The typed contract between the UI and the Rust core.
// Keep it in sync with src-tauri/src/commands.rs: one entry per #[tauri::command].
import type { Pen } from "./editor/board";
import { type Channel, type InvokeArgs, convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Language } from "./i18n";

/** What the thumbnail window draws, newest first. `menu` is the thumbnail whose right-click menu is open. */
/** `editing` while an editor has it open: it does not close itself. `saved` and `copied`: its hover no longer offers them. */
export type ThumbsState = {
  thumbs: { id: number; rev: number; editing: boolean; saved: boolean; copied: boolean; recording: RecordingInfo | null }[];
  hidden: boolean;
  menu: number | null;
};
/** What a recording's thumbnail says: its length, its weight, whether it is a GIF, and whether the retouch opens it
 * (an MP4, or a GIF whose MP4 is kept). */
export type RecordingInfo = { durationMs: number; bytes: number; gif: boolean; editable: boolean };
/** What the recording's control bar shows. `converting`: stopped, its file being made. */
export type RecordState = { recording: boolean; paused: boolean; elapsedMs: number; gif: boolean; converting: boolean; project?: ProjectStatus };
/** `apps`: with `system`, these applications alone; `null`, the whole PC. */
export type ProjectInputs = { mic: boolean; system: boolean; device: string | null; apps: string[] | null };
/** A source without a level is not open. `choices`: those that can be chosen, `related` ones never together. */
export type ProjectLevels = {
  folder?: string; mic: number | null; system: number | null;
  /** `contains`: the other programs open now whose sound comes with it, the last ones first; `stale`: there may be
   *  more. `closed`: it has no level because it ended. */
  apps: { name: string; level: number | null; contains: string[]; stale: boolean; closed: boolean }[];
  choices?: { id: string; name: string; level: number; related: string[]; contains: string[]; stale: boolean }[];
  /** Among the applications asked about, those that ended. */
  closed?: string[];
  /** The film an isolated window would give now. */
  window?: ProjectFraming;
};
export type ProjectFraming = { source: [number, number]; encoded: [number, number] };
/** What the film gets. `obtained`: the new pictures of the last second. */
export type ProjectPicture = {
  requested: number; obtained: number | null; source: [number, number]; encoded: [number, number]; encoder: "card" | "processor" | null;
};
export type ProjectStatus = {
  gestures: boolean; erased: boolean; eraseFailed: boolean; rebuilt: boolean; interrupted: "session" | "picture" | "hidden" | "back" | "closed" | "gestures" | "space" | "restart" | "failed" | null;
  picture: ProjectPicture | null; isolated: boolean; cropped: boolean;
  mic: boolean; system: boolean; levels: ProjectLevels; countdown: number;
  layout: Demo["bar"]; marks: number; board: ProjectBoard;
  /** KeenShot's own shortcuts that work now, for the bar to recall. */
  aids: [Action, string][];
};
/** What the bar asks of the drawings on screen. */
export type DrawOrder = "undo" | "redo" | "delete" | "clear" | "paste";
/** What an order of the bar can act on now. */
export type DrawHeld = { undo: boolean; redo: boolean; picked: boolean; any: boolean };
/** The drawing tools of a take. `active`: the pointer draws instead of going to the application. `round` changes when
 * the take starts again; `film` is its size in pixels; `full`: no other drawing fits. */
export type ProjectBoard = { open: boolean; active: boolean; pen: Pen; held: DrawHeld; round: number; film: [number, number]; full: boolean };
/** What becomes of the mouse pointer: in the pictures, out of them and drawn again from the gestures, or nowhere. */
export type ProjectCursor = "filmed" | "rebuilt" | "hidden";
export type ProjectPlan = { x: number; y: number; width: number; height: number; delay: number; gestures: boolean; cursor: ProjectCursor; inputs: ProjectInputs; window: number | null };
export const studio = new URLSearchParams(location.search).get("studio") === "1";
export type ProjectOrder = "ready" | "disable" | "erase" | "mark" | "tools" | "draw" | "release" | { pen: Pen } | { order: DrawOrder };
export type RecordAction = "stop" | "pause" | "restart" | "abandon";
/** What the scrolling capture shows: the image so far in pixels, the automatic scroll (down, or `sideways`),
 * `long` past the length most applications take whole, `full` at the limit, where nothing more is added. */
export type ScrollState = { running: boolean; width: number; height: number; auto: boolean; sideways: boolean; long: boolean; full: boolean; previewed: number };
/** `auto` starts or stops the automatic scroll down, `auto_sideways` to the right. */
export type ScrollOrder = "done" | "cancel" | "auto" | "auto_sideways";
export type Microphone = { id: string; name: string; muted: boolean };
export type Mics = { list: Microphone[]; default: string | null };
export type VideoMax = "origin" | "p1080" | "p720";
export type KeysPosition = "center" | "left" | "right";
/** What follows a capture or a recording; `retouch`, for a recording only, opens the retouch on it. */
export type After = { thumbnail: boolean; copy: boolean; save: boolean; reveal: boolean; retouch: boolean; editor: boolean; pin: boolean };

/** What the retouch shows of its video. `thumb`: it came from a thumbnail, where the result goes back. */
export type RetouchInfo = { path: string; name: string; bytes: number; width: number; height: number; fps: number; durationMs: number; sound: boolean; thumb: boolean };
export type VideoQuality = "high" | "medium" | "low";
export type VideoSound = "keep" | "mono" | "off";
/** The retouch's settings: the part kept, the share of the size (at most 1), the quality, the sound and its volume (1 keeps it), MP4 or GIF. */
export type RetouchRequest = { startMs: number; endMs: number; scale: number; quality: VideoQuality; sound: VideoSound; volume: number; gif: boolean;
  /** Whether the window closes after a copy; null while the user has not chosen, which closes it. */
  close?: boolean | null };

export type Format = "png" | "jpeg" | "webp" | "avif";
export type Crosshair = "off" | "always" | "alt";
export type Method = "auto" | "fast" | "compatible";
/** A kind of sensitive value (`sensitive.rs`). */
export type SensitiveKind = "email" | "card" | "key" | "iban" | "ip" | "phone";
/** Capture modes the tray menu starts; `icons` shows or hides the desktop icons. */
export type Mode = "fullscreen" | "previous" | "window" | "timer" | "icons";

/** The user's settings, as `settings.rs` keeps them. */
export type Settings = {
  /** `null` is the Pictures\KeenShot folder. Changed through `folder_pick` only. */
  folder: string | null;
  projectFolder: string | null;
  exportFolder: string | null;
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
  after: After;
  /** Area selection: a crosshair never, always, or while Alt is held, with a loupe if `loupe`. */
  crosshair: Crosshair;
  loupe: boolean;
  /** The screen stands still while the area is traced. */
  freeze: boolean;
  /** The pointer shows in full-screen and timer captures. */
  cursor: boolean;
  /** Seconds of the timer. */
  timer: number;
  /** A window capture on the wallpaper, `windowMargin` notches of 16 px (1 to 7), or on transparency. */
  windowWallpaper: boolean;
  windowMargin: number;
  windowShadow: boolean;
  /** The desktop icons hide while a capture is taken. */
  hideIcons: boolean;
  method: Method;
  /** The OCR language of text captures (`fr-FR`); `null` reads in the languages of the user's profile. */
  textLanguage: string | null;
  /** Text captures keep their line breaks; Shift held at the capture does the other. */
  textLines: boolean;
  /** The preset (its id in `keenshot.styles`) that dresses every capture; Shift held leaves a capture plain. */
  stylePreset: string | null;
  /** With that preset, each capture gets the next background instead of the preset's own. */
  styleShuffle: boolean;
  /** Days the history keeps each capture, 0 (off) to 30. */
  historyDays: number;
  language: Language;
  theme: "system" | "light" | "dark";
  /** A solid fill instead of the glass. */
  solid: boolean;
  trayClick: TrayClick;
  /** Without the tray icon, KeenShot answers its shortcuts only; a second launch opens the preferences. */
  trayIcon: boolean;
  /** The first-launch steps were gone through. */
  onboarded: boolean;
  /** Starts at sign-in. Changed through `autostart_set` only. */
  autostart: boolean;
  /** `keenshot://` links may start captures and open surfaces. */
  links: boolean;
  /** AI agents and `keenshot-cli` may use KeenShot through its channel. */
  agents: boolean;
  /** Longest side of a capture shown to an agent's model over MCP, 512 to 2576 px. */
  agentImageMax: number;
  /** What an agent gets over MCP has the values of `redactKinds` hidden; the agent cannot ask otherwise. */
  redactAgents: boolean;
  /** The kinds of sensitive value found, for the agents and for the editor's button. */
  redactKinds: SensitiveKind[];
  /** Once a day, ask GitHub whether a newer version is published. */
  updates: boolean;
  /** Changed through `shortcut_set` only. */
  shortcuts: Record<Action, Binding>;
  shortcutsUpgraded: boolean;
  /** The letter of each editor tool, by its name in `Editor.tsx`; changed only through `editor_key_set`. */
  editorKeys: Record<string, string>;
  thumbCorner: Corner;
  /** 1 (smallest) to 5, 3 being the factory size. */
  thumbSize: number;
  thumbAutoClose: boolean;
  /** Seconds before a thumbnail left alone closes. */
  thumbDelay: number;
  /** A thumbnail dropped into another application closes; Ctrl held at the drop keeps it. */
  thumbDropClose: boolean;
  pinRound: boolean;
  pinBorder: boolean;
  /** An editor goes down to the taskbar once its image is copied. */
  editorHideAfterCopy: boolean;
  /** The last action that succeeded on an image and on a video, only offered again, and whether its window then
   * closes. `videoClose` is null until the user chooses: the retouch closes and a project stays open. */
  imageAction: ImageAction;
  imageClose: boolean;
  videoAction: "mp4" | "gif";
  videoClose: boolean | null;
  /** What follows a recording. */
  afterRecording: After;
  editProject: boolean;
  demo: Demo;
  projectLook: ProjectLook;
  /** Recording: control bar, countdown and its seconds, dimmed screens (or only the recorded one), pointer shown. */
  recBar: boolean;
  recCountdown: boolean;
  recCountdownSeconds: number;
  recDim: boolean;
  recDimOnly: boolean;
  recCursor: boolean;
  /** The sound and format switches of the capture bar's Video mode, kept for the next recording and the shortcuts. */
  recMic: boolean;
  recSystem: boolean;
  recGif: boolean;
  /** `null`: the microphone Windows uses by default. */
  recMicDevice: string | null;
  /** Clicks show in the video as rings: `#rrggbb`, size 0 to 100 (50 is medium), filled or an outline, animated or still. */
  recClicks: boolean;
  clickColor: string;
  clickSize: number;
  clickFill: boolean;
  clickAnimate: boolean;
  /** The keys typed show at the bottom of the video: every key or the combinations only, where, size 0 to 100, dark or light. */
  recKeys: boolean;
  keysAll: boolean;
  keysPosition: KeysPosition;
  keysSize: number;
  keysLight: boolean;
  /** 30 or 60. */
  videoFps: number;
  videoMax: VideoMax;
  videoDownscale: boolean;
  audioMono: boolean;
  /** The microphone and the PC's sound on two tracks instead of one. */
  audioSeparate: boolean;
  gifFps: number;
  /** 0 keeps the recorded width. */
  gifWidth: number;
  gifOptimize: boolean;
  /** 1 to 100. */
  gifQuality: number;
  /** The MP4 a GIF is made from is saved next to it. */
  gifKeepMp4: boolean;
};

export type ImageAction = "copy" | "save";
export type TrayClick = "editor" | "area" | "menu" | "nothing";
/** What a selection is for. */
export type Start = "area" | "bar" | "editor" | "record" | "scroll";
/** What a capture does instead of what the settings want. */
export type Then = "copy" | "save" | "annotate" | "pin" | "text";
/** The Demonstration profile of the video projects: what a take prepares and shows around the film while it is `on`. */
export type Demo = {
  on: boolean; seconds: number;
  /** `16:9`, empty for free proportions. */
  ratio: string;
  hideIcons: boolean; bar: "full" | "compact" | "vertical"; aids: boolean; prompter: boolean;
  prompterSize: number;
  /** Lines a minute. */
  prompterSpeed: number;
  prompterOpacity: number;
};
/** The control bar and the frame of the video projects. Opacity and dimming in percent. */
export type ProjectLook = {
  barPlace: "area" | "top" | "bottom" | "left" | "right"; barOpacity: number;
  frameColor: string; frameWidth: number; frameDim: number;
};
export type Corner = "bottom_right" | "bottom_left" | "top_right" | "top_left";
/** Every action a global shortcut can start, in the order of the preferences (`shortcuts.rs`). */
export type Action =
  | "bar"
  | "history"
  | "reopen"
  | "icons"
  | "area"
  | "areaEditor"
  | "areaText"
  | "areaCopy"
  | "areaSave"
  | "areaPin"
  | "previous"
  | "fullscreen"
  | "window"
  | "timer"
  | "scrolling"
  | "recordScreen"
  | "recordArea"
  | "recordPause"
  | "recordMark"
  | "recordTools"
  | "recordDraw"
  | "closeAll"
  | "pinsHide";
/** Keys as the core reads them (`Ctrl+Shift+Digit1`, `PrintScreen`), empty for none; `on` false gives them back. */
export type Binding = { keys: string; on: boolean };
/** Each action's shortcut; `refused` when Windows or another application holds its keys, `holder` the
 *  action of KeenShot that has them. */
export type ShortcutsView = {
  rows: (Binding & { action: Action; refused: boolean; holder: Action | null })[];
  /** Windows opens its own capture tool on Print Screen. */
  printScreenReserved: boolean;
};

export type Kind = "image" | "video" | "gif";
/** A capture the history keeps: `id` is when it was taken (ms since 1970) and names its copy, `<id>.png`. */
export type HistoryEntry = { id: number; name: string; kind: Kind; bytes: number; durationMs?: number | null; agent?: boolean; app?: string; videoProject?: string };
/** An entry the history search found: the line read in it where the first word is, and that word's place in the line,
 * in characters ([start, end)). Both are left out (empty line, no bold) when only the program was asked for. */
export type HistoryHit = { id: number; line: string; bold?: [number, number] | null };
/** The history, newest first. `enabled` is false when the settings keep none. */
export type HistoryView = { enabled: boolean; entries: HistoryEntry[] };
export type HistoryAction = "restore" | "annotate" | "pin" | "copy" | "copy_path" | "preview" | "delete" | "menu";
/** A file at the top of the captures folder; `created` in ms since 1970. */
export type LibraryFile = { name: string; kind: Kind; bytes: number; created: number };
export type Listing = { folder: string; files: LibraryFile[] };
/** Actions on a file of the captures folder; `drag` resolves once the mouse button is released. */
export type LibraryAction = "annotate" | "pin" | "reveal" | "trash" | "drag";

/** What a page loads file `name` of `folder` from: the core lets the pages read the captures folder. */
export const fileUrl = (folder: string, name: string) => convertFileSrc(`${folder}\\${name}`);

/** A tile's small picture, made by the core: file `key` of the captures folder, or the history entry of id `key`. */
export const tileUrl = (from: "library" | "history", key: string | number) =>
  `${convertFileSrc("", "tile")}?${from}=${encodeURIComponent(key)}`;

/** A window the picker offers; `id` is its handle. */
export type Listed = { id: number; title: string };

/** The captures folder, and whether KeenShot can write to it. */
export type Folder = { path: string; usable: boolean };
export type Destination = "projects" | "exports";
/** An AI agent KeenShot can connect itself to: found on this PC or not, whether its command can say if it is connected
 *  (`checkable`), and connected or not (`null`: it cannot say, or was not asked). */
export type AgentClient = { id: "claude" | "codex" | "opencode"; found: boolean; checkable: boolean; connected: boolean | null; add: string; remove: string | null };
/** What an agent's own command printed. */
export type Ran = { ok: boolean; output: string };

/** Actions on one thumbnail; they need its `id`. */
export type ThumbAction =
  | "copy"
  | "copy_text"
  | "copy_path"
  | "save"
  | "save_as"
  | "close"
  | "delete"
  | "rotate"
  | "flip"
  | "reveal"
  | "annotate"
  | "pin"
  | "menu";
/** Actions on the whole stack the UI sends; the core also binds others to global shortcuts. `hide` hides it or shows it again. */
export type StackAction = "hide" | "close_all";
/** Actions on pin `id`; `close_all` closes every pin. */
export type PinAction = "copy" | "copy_text" | "save" | "annotate" | "lock" | "unlock" | "close" | "close_all" | "menu";

/** The version running and the newer one found since launch, if any, with the first items of its notes in English
 * and in French (empty when the release has none). `store`: the Microsoft Store updates this copy, which offers no
 * update check and no PATH option. */
export type UpdateState = { current: string; available: { version: string; notes: string[]; french: string[] } | null; store: boolean };

export type ProjectEntry = { id: string; folder: string; bytes: number | null; interrupted: boolean };
export type ProjectOpen = "pick" | { library: string } | { history: number } | { draft: string } | { recent: string } | { locate: string } | { forget: string } | { delete: string };
export type Span = { start: number; end: number };
export type AudioTrack = { stream: number; role: "microphone" | "system" | "mixed" | "unlabeled"; percent: number; shiftMs: number; clean?: Clean };
/**
 * What `measureVoice` heard in a voice, and what the film does with it. `noise` is empty when there is none to `reduce`.
 * With `level`, the voice plays at `percent`, on top of its own setting.
 */
export type Clean = { noise: number[]; reduce: boolean; percent: number; level: boolean };
export type ProjectChange = "undo" | "redo" | { split: number } | { remove: Span }
  | { restore: { index: number; left: boolean; ticks: number } }
  | { level: { stream: number; percent: number } } | { shift: { stream: number; ms: number } }
  | { clean: { stream: number; clean: Clean | null } }
  // Spans are on the edited clock. An index replaces that item, null adds one.
  | { zoom: Zoom & { index: number | null } } | { zoomFactor: number } | { removeZoom: number }
  // One suggestion, or all of them with null.
  | "acceptZooms" | { refuseZoom: number | null } | "suggestAgain"
  | { mask: { index: number | null; span: Span; rect: Rect } } | { removeMask: number }
  | { silence: { index: number | null; span: Span } } | { removeSilence: number }
  | { speed: Required<Speed> & { index: number | null } } | { removeSpeed: number }
  // One wait, or all of them with null.
  | { waits: Span[] } | "acceptWaits" | { refuseWait: number | null }
  // The same for the silences, which leave the film.
  | { pauses: Span[] } | { acceptPauses: number | null } | { refusePause: number | null }
  | { removeMark: number }
  // `picture` is the name `projectDrawing` gave.
  | { drawing: Drawn & { index: number | null } } | { removeDrawing: number } | { hideDrawings: boolean }
  // `clip` starts at `at`. Its sound is the one `addSound` or `keepVoice` gave, or that of another clip.
  | { sound: { index: number | null; at: number; clip: Clip } } | { removeSound: number }
  | { dip: Dip & { index: number | null } } | { removeDip: number }
  | { pointer: PointerLook } | { reframe: Reframe } | { backdrop: Backdrop | null }
  // The look of a profile, in one edit. `pointer` is null when the film has none to draw.
  // Without `movie` or `gif`, the film keeps its own.
  | { profile: { id: string; backdrop: Backdrop | null; pointer: PointerLook | null; movie?: Movie; gif?: Gif } }
  // The whole guide, null for none. The film and `preview` stay as they are.
  | { guide: Guide | null }
  // How the film is exported: no step for "undo", and `preview` stays good.
  | { movie: Movie } | { gif: Gif };
/**
 * How an MP4 is made. `lines` is its shorter side in pixels, 720, 1080 or 2160, and `percent` 25, 50 or 75: never more
 * than the film. `kbps`, from 100 to 100,000, is for the picture alone. `fps` is null for that of the film.
 */
export type Movie = { size: "source" | { lines: number } | { percent: number }; rate: { quality: VideoQuality } | { kbps: number }; fps: number | null };
/** How a GIF is made. A `width` of 0 is that of the film. */
export type Gif = { fps: number; width: number; optimize: boolean; quality: number };
/**
 * How the pointer drawn again shows. Size, smoothing and blur in percent; `steady` is one speed between two clicks or
 * rests; `color` is the red, green and blue of the halo and the wave; `duration` of a wave in milliseconds, slowing
 * down when `eased`; `click` is a sound.
 */
export type PointerLook = {
  light: boolean; size: number; steady: boolean; smoothing: number; hide: boolean; press: boolean; halo: boolean; wave: boolean;
  color: [number, number, number]; duration: number; eased: boolean; blur: number; click: boolean;
};
/**
 * Magnifies the part of the film around `center`, in source pixels. `enter` and `exit` are the ramps, in ticks. With
 * `follow`, in percent, it starts there, moved towards the pointer as `sensitivity` asks, and goes with it. With `whole`,
 * what surrounds the film grows too.
 */
export type Zoom = {
  span: Span; center: [number, number]; factor: number; enter: number; exit: number; smooth: boolean;
  follow?: { sensitivity: number; softness: number }; whole?: boolean;
};
/**
 * `span` plays at `percent` of its speed, voices at their own pitch, or without its sound when `muted`. `enter` and
 * `exit`: how much of the source it takes to reach that speed and to come back, in ticks.
 */
export type Speed = { span: Span; percent: number; muted?: boolean; enter?: number; exit?: number };
/** What the film keeps of the picture, null for all of it, then left and right exchanged, then its quarter turns, clockwise. */
export type Reframe = { crop?: Rect | null; mirror: boolean; turns: number };
/**
 * What surrounds the film, all along. Lengths are in pixels of a film whose shorter side is 1080. With `cover` the film
 * fills its room and loses what goes past it, else it shows whole; `align`, 0 to 8, is its place or the part it keeps.
 * `picture`: the background, by the name `projectDrawing` gave, painted as `paint` says; without one it is the film
 * itself, blurred by `blur`, 1 to 10.
 */
export type Backdrop = {
  format: "auto" | "16:9" | "1:1" | "9:16"; cover: boolean; align: number; padding: number; inset: number; insetColor: [number, number, number];
  radius: number; shadow: "none" | "spread" | "hug"; opacity: number; picture?: string; blur: number;
  paint?: { fill: unknown; effect: unknown; strength: unknown; size: [number, number]; wallpaper?: string };
};
/** A drawing of the film, by the name of its record. `enter` and `exit`: how long it takes to appear and to go away, in ticks. */
export type Drawn = { span: Span; picture: string; enter?: number; exit?: number };
/**
 * Music or a voice added to the film, by the name of its record. `total`: how long the whole sound is; `start` and `length`:
 * the part that plays, from the moment `at` of the source. `enter` and `exit` are its fades. All in ticks. `under`: what is
 * left of the music while this voice speaks, in percent; music has none.
 */
export type Clip = { at: number; sound: string; total: number; start: number; length: number; percent: number; enter?: number; exit?: number; under?: number | null; clean?: Clean };
/** A passage where only `percent` of the music is left. */
export type Dip = { span: Span; percent: number };
/**
 * A step by step guide made from the film: each step has its moment in the source, its words, up to 1,000 characters,
 * and the part of the picture it shows. Without `frame`, that is around the click. Up to 200, in order.
 */
export type Guide = { title: string; steps: GuideStep[] };
export type GuideStep = { at: number; text: string; frame?: Rect | null };
/**
 * What the user gives by hand: up to 2,000 characters, 6 pictures and a passage of 30 s, on the clock of the film. `area` is
 * the only part of a picture that leaves, in the pixels of the film.
 */
export type Note = { words: string; pictures: { at: number; area: Rect | null }[]; clip: { span: Span; sound: boolean } | null };
/** Left, top, right, bottom in source pixels. */
export type Rect = [number, number, number, number];
/** What an export would give, and the settings it follows. */
export type Outcome<T> = { set: T; size: [number, number]; bytes: number };
export type ProjectView = {
  /** Zooms, masks, silences, speeds, drawings, sounds and dips come with where they show, null once their whole passage is removed. */
  edit: {
    /** `parts`: each part of the source, then where it shows. A cut or a change of speed starts another, many in a ramp. */
    duration: number; parts: [Span, Span][]; cuts: [number, Span][]; splits: number[]; audio: AudioTrack[];
    /** `follows`: a zoom can follow the pointer, whose gestures were kept. */
    zooms: [Span | null, Zoom][]; follows: boolean; masks: [Span | null, Rect][]; silence: (Span | null)[]; speeds: [Span | null, Speed][]; marks: (number | null)[];
    /** Zooms over the marks and double clicks, with the time of the first one, out of the film until accepted. `settled`: "suggestAgain" would bring some back. */
    suggestions: [Span, Zoom, number][]; settled: boolean;
    /** The waits `findWaits` found: where each one shows, the speed proposed, and how much shorter it makes the film. */
    waits: [Span, Speed, number][];
    /** Where each silence `findPauses` found shows. */
    pauses: Span[];
    /** From the back to the front. `drawingsHidden`: the film leaves them all aside. */
    drawings: [Span | null, Drawn][]; drawingsHidden: boolean;
    /** With how much later in the source each one starts, when the moment it started with is removed. */
    sounds: [Span | null, Clip, number][]; dips: [Span | null, Dip][];
    /** `kept`: the part of the picture that shows, once its surroundings hide some. `film`: the size it gives with them. */
    reframe: Reframe; backdrop: Backdrop | null; kept: Rect; film: [number, number];
    /** The profile its look came from, which may be gone or have changed since. */
    profile: string | null;
    /** Null when the film has the pointer it was recorded with, or none. */
    pointer: PointerLook | null;
    /** What can be a step: `at` in the source, `shown` in the film. `hidden`: the film shows neither the click nor its place. */
    clicks: { at: number; shown: number; kind: "mark" | "left" | "double" | "right" | "middle"; hidden: boolean }[];
    /** With where each step shows, null once its moment is removed, and what its picture shows of the source. */
    guide: { title: string; steps: (GuideStep & { shown: number | null; area: Rect })[] } | null;
    undo: boolean; redo: boolean;
  };
  name: string;
  size: [number, number];
  tracks: number;
  recovered: boolean;
  /** It opened without some of its drawings or added sounds: they were gone. */
  lost: boolean;
  /** Its last edits could not be read: an older version opened. */
  older: boolean;
  /** The poster leaves the drawings aside: they take too long to lay. The film has them. */
  undrawn: boolean;
  readOnly: boolean;
  preview: string | null;
  destination: string | null;
  saved: string | null;
  mp4: Outcome<Movie>;
  gif: Outcome<Gif>;
  /** Frames per second of the film, before an export leaves any out. */
  fps: number;
  /** Rate of the picture of the MP4: the one typed, or the one its quality takes. */
  kbps: number;
  /** `checkExport` has answered for the MP4 as it is set. Before, its rate and its weight are the most they can be. */
  checked: boolean;
  /** Its rate and its weight come from passages of the film, not from the most its settings allow. */
  advised: boolean;
  /** This PC doesn't write that MP4, but these, if any. */
  instead: Movie[] | null;
  /** The last file exported from this window. */
  exported: string | null;
  /** The project changed while that file was made. Only in the answer to "export". */
  outdated: boolean;
  /** What `findWaits` or `findPauses` found in the take, for a "waits" or "pauses" edit. Null when the project already has it. */
  found: Span[] | null;
  /** What `measureVoice` heard. */
  measured: Clean | null;
  /** The record of a sound that has just come in, and how long it is, for a "sound" edit. */
  added: [string, number] | null;
  /** What `packNote` made: its words, then each file with its weight in bytes. The page reads one by its place, from 0. */
  packed: { token: string; words: string; files: [string, number][] } | null;
};
export type ProjectAction = "info" | "save" | "saveAs" | "keep" | "discard" | "reconnect" | "cancelExport" | "cancelSearch" | "reveal"
  // Asks for a file of sound and answers with `added`, or without when the user cancels.
  | "addSound"
  // Listens to the microphone while the page plays the film, and tells how loud it is: `project:voice`, from 0 to 1, or
  // -1 when it stopped by itself. `keepVoice` answers like `addSound`, with what was said since the film started, at
  // `from` on the clock of `project_player` in units of 100 ns. Refused for another reason than "no voice", it can be
  // asked again.
  | { recordVoice: { preview: string; at: number } } | { keepVoice: { from: number } } | "dropVoice"
  // Whether this PC writes the MP4 as it is set, and at what weight. "cancelSearch" or an edit ends it.
  // The next two answer with `found`, for a "waits" edit. They end in the same way.
  | { checkExport: { preview: string } }
  | { findWaits: { preview: string } } | { findPauses: { preview: string } }
  // Answers with `measured`, for a "clean" or a "sound" edit, or fails with "no voice". It ends in the same way.
  | { measureVoice: { preview: string; voice: { track: number } | { sound: number } } }
  // The picture of the film at this time, on the clipboard.
  | { copy: { preview: string; at: number } }
  // Answers once the file is there, with the film as it was asked for: the edits go on meanwhile. Fails with
  // "cancelled", or with "protection added" when one of them hides something that file would have shown.
  | { export: { gif: boolean; close: boolean | null } }
  // The guide, as one PDF or as a folder with its words in Markdown and its pictures. It ends like "export", and fails
  // with "guide changed" at any edit of the film or of the guide.
  | { exportGuide: { preview: string; pdf: boolean } }
  // Makes the files of a note and answers with `packed`, without writing anything. "cancelSearch" or an edit ends it, and
  // an edit made later drops them. Then writes these very files in a new folder: it ends like "exportGuide".
  | { packNote: { preview: string; note: Note } } | { exportNote: { token: string } } | { edit: { preview: string; change: ProjectChange } };
/** What is heard for a while, one track alone or the voices as recorded: the film stays the same. */
export type Listen = { solo?: number; raw: boolean };
export type PlayerOrder = "clock" | "stop" | { start: number }
  | { arm: { rect: number[]; listen: Listen; running: boolean } }
  | { clip: Span & { repeat: boolean; last: boolean } };
export type PlayerEvent = `ready:${number}` | "buffered" | "failed" | "ended";

type Commands = {
  quit: () => void;
  toast_act: (request: { key: string }) => void;
  /** Fails when GitHub does not answer. */
  updates_check: () => UpdateState;
  updates_state: () => UpdateState;
  /** Downloads the installer of the newer version in the browser. */
  updates_get: () => void;
  preferences_open: () => void;
  /** Starts an area selection: dims every screen. For the bar, it shows on the pointer's screen;
   * for the editor, the area opens in an editor instead of a thumbnail. */
  selection_start: (request: { start: Start; then?: Then }) => void;
  /** The bar's Text switch: its capture copies the text it reads. */
  overlay_text: (request: { on: boolean }) => void;
  /** Keeps the annotations an editor copies (JSON), in memory, for Ctrl+V in any editor. */
  annotations_copy: (request: { items: string }) => void;
  /** The annotations copied last, or null once something else was copied or KeenShot quit. */
  annotations_paste: () => string | null;
  /** The OCR languages installed in Windows, as tags (`fr-FR`). */
  ocr_languages: () => string[];
  /** Starts recording this rectangle of the calling overlay's screen, in physical pixels. */
  /** `delay`: seconds counted down first, instead of the settings' countdown. */
  record_start: (request: { x: number; y: number; width: number; height: number; gif: boolean; mic: boolean; system: boolean; delay?: number }) => void;
  project_probe: (request: { probe: "inspect" | "levels" | "close" | { apps: string[] } | { test: ProjectInputs } | { window: number } }) => ProjectLevels;
  project_start: (request: { plan: ProjectPlan }) => void;
  project_control: (request: { action: ProjectOrder }) => void;
  /** From the page over the film: the names of the drawings on screen, from the back, or the keyboard for a text. */
  project_draw: (request: { change: { show: { round: number; shown: string[]; past: string[]; state: DrawHeld } } | { keyboard: boolean } }) => void;
  /** The text of the prompter, after `text` took its place when there is one. In memory alone. */
  project_prompter: (request: { text: string | null }) => string;
  project_list: () => ProjectEntry[];
  project_open: (args: { request: ProjectOpen }) => void;
  project_document: (args: { action: ProjectAction }) => ProjectView | null;
  project_player: (args: { preview: string; id: number; order: PlayerOrder; events?: Channel<PlayerEvent> }) => [number, number];
  /** Records the whole screen under the pointer at once. */
  record_screen: () => void;
  record_do: (request: { action: RecordAction }) => void;
  record_state: () => RecordState;
  /** Starts a scrolling capture of this rectangle of the calling overlay's screen, in physical pixels. */
  scroll_start: (area: { x: number; y: number; width: number; height: number }) => void;
  scroll_do: (request: { order: ScrollOrder }) => void;
  scroll_state: () => ScrollState;
  /** The image so far, fit to the preview: width and height as little-endian u32, then RGBA pixels. */
  scroll_preview: () => ArrayBuffer;
  /** The microphones plugged in, and the id of Windows' default one. */
  record_microphones: () => Mics;
  /** Listens to a microphone (`null`: the default one) for the panel's level, or stops. */
  record_meter: (request: { on: boolean; device: string | null }) => void;
  /** The loudest sound heard since the last call, 0 to 1. */
  record_level: () => number;
  /** Recovers the recordings a crash interrupted (`keep`), or puts them in the recycle bin. */
  record_recover: (request: { keep: boolean }) => void;
  /** The windows of the calling overlay's screen, front to back: handle, then x, y, width, height in physical pixels. */
  overlay_windows: () => [number, number, number, number, number][];
  /** Opens the editor on an image file the user picks, on the clipboard's image, or empty, to drop a file on. */
  editor_open: (request: { from: "file" | "clipboard" | "empty" }) => void;
  /** The calling empty editor opens the file the user picks, or the clipboard's image, in an editor of its own and
   * closes; it stays when the user cancels or the clipboard holds no image (a message says so). */
  editor_fill: (request: { from: "file" | "clipboard" }) => void;
  /** Whether the calling editor's image comes as a file to decode, and from a thumbnail; the look it opens
   * with: a preset's, by its id, or one the capture already wore (a `Style` as JSON); the scale of the
   * capture's screen, which sizes that look. `empty`: no image yet, a file dropped on it opens in its place. */
  editor_info: () => { file: boolean; project: boolean; thumb: boolean; empty: boolean; preset: string | null; style: string | null; scale: number | null };
  /** The calling editor's image: width and height as little-endian u32 then RGBA pixels, or the bytes of its file. */
  editor_image: () => ArrayBuffer;
  /** Hides the calling editor and starts a selection; its capture comes back with the `editor:capture` event. */
  editor_capture: () => void;
  /** The capture the calling editor asked for: width and height as little-endian u32 then RGBA pixels. */
  editor_added: () => ArrayBuffer;
  /** What the agent and the user changed in the notes of a feedback since it was sent, `null` once it is no longer
   * kept; the calling editor then hears of the next replies (`feedback:changed`). */
  editor_feedback_state: (request: { feedback: number }) => NoteChange[] | null;
  /** The user marked note `note` (its id) done or open again: the feedback's files follow. */
  editor_feedback_mark: (request: { feedback: number; note: number; state: NoteState }) => void;
  /** How many agents wait for feedback: the editor sends to them instead of copying. */
  agents_waiting: () => number;
  /** Ends the selection and captures this rectangle of the calling overlay's screen, in physical pixels.
   * `copy`: Ctrl was held at the release, the shot is only copied; `plain`: Shift was, no preset dresses it. */
  retouch_info: () => RetouchInfo;
  /** The weight the result would have, in bytes: an MP4's follows its bit rates, a GIF's is a guess. */
  retouch_estimate: (args: { request: RetouchRequest }) => number;
  /** Makes the result, puts it in place of the video or next to it, shows its thumbnail and closes the window. */
  retouch_output: (args: { request: RetouchRequest; place: "replace" | "beside" }) => string;
  /** `delay`: seconds counted down first (the bar's option); the screen is then shot as it is, even frozen. */
  selection_capture: (area: { x: number; y: number; width: number; height: number; copy: boolean; plain: boolean; delay?: number }) => void;
  /** Ends the selection and captures the calling overlay's whole screen; `copy` and `plain` as for `selection_capture`. */
  screen_capture: (request: { copy: boolean; plain: boolean; delay?: number }) => void;
  /** What the overlay shows behind the selection: width and height as little-endian u32, then RGBA pixels. */
  overlay_shot: () => ArrayBuffer;
  /** Moves the pointer by physical pixels. */
  cursor_nudge: (by: { dx: number; dy: number }) => void;
  /** `plain`: Shift was held, no preset dresses the capture. `bar`: the selection bar's own switch to another mode. */
  capture_mode: (request: { mode: Mode; plain: boolean; bar?: boolean }) => void;
  timer_cancel: () => void;
  windows_list: () => Listed[];
  /** PNG of a window, for the picker's grid. */
  window_image: (window: { id: number }) => ArrayBuffer;
  /** Captures a window; keys held at the click: Shift transparent, Alt no shadow, Ctrl copy only. */
  window_capture: (window: { id: number; held: { ctrl: boolean; shift: boolean; alt: boolean }; delay?: number }) => void;
  /** The overlay page has loaded and listens: the core may warm its window up. */
  overlay_ready: () => void;
  /** Relays the bar's mode and delay to the overlays of the other screens. */
  overlay_mode: (request: { mode: string; delay: number }) => void;
  /** Ends the selection on every screen. */
  overlay_dismiss: () => void;
  /** Hides the calling overlay, once its page has painted its empty state. */
  overlay_hide: () => void;
  /** BMP shot of the screen behind the calling window, at a quarter of its size. */
  glass_backdrop: () => ArrayBuffer;
  /** Pins an image file the user picks. */
  pin_open: () => void;
  /** The calling pin's image: width and height as little-endian u32 then RGBA pixels, or the bytes of its file. */
  pin_image: () => ArrayBuffer;
  /** Grows (positive) or shrinks the calling pin by tenths of its image's own size, around its centre. */
  pin_zoom: (by: { steps: number }) => void;
  /** Starts (`begin`) or follows the drag of a corner of the calling pin; the core reads the pointer and keeps
   * the image's proportions, the opposite corner fixed. */
  pin_resize: (drag: { corner: "nw" | "ne" | "se" | "sw"; begin: boolean }) => void;
  /** Moves the calling pin by physical pixels. */
  pin_move: (by: { dx: number; dy: number }) => void;
  pin_do: (request: { action: PinAction; id: number }) => void;
  /** Opens the history band at the top of the screen, or brings it forward. */
  history_open: () => void;
  history_list: () => HistoryView;
  /** The entries, newest first, of `program` (`chrome`) when given, whose text holds every word of `query`. */
  history_search: (request: { query: string; program: string | null }) => HistoryHit[];
  history_do: (request: { action: HistoryAction; id: number }) => void;
  /** Empties the history; the files saved in the captures folder stay. Rejects when a copy would not go: it stays
   * listed, and clearing again tries it again. */
  history_clear: () => void;
  library_open: () => void;
  library_list: () => Listing;
  library_do: (request: { action: LibraryAction; name: string }) => void;
  thumbs_state: () => ThumbsState;
  /** PNG of a thumbnail's image, at the size its box shows. */
  thumb_image: (thumb: { id: number }) => ArrayBuffer;
  /** PNG of the capture an agent joined to a note of feedback `feedback`, after its fix. */
  editor_feedback_image: (request: { feedback: number; after: number }) => ArrayBuffer;
  thumb_do: (request: { action: ThumbAction; id: number } | { action: StackAction }) => void;
  /** The pointer entered thumbnail `id`, or left the one it was on (`null`). */
  thumb_hover: (thumb: { id: number | null }) => void;
  /** Drags the file of a thumbnail out of KeenShot; resolves once the mouse button is released. */
  thumb_drag: (thumb: { id: number }) => void;
  settings_get: () => Settings;
  shortcuts_get: () => ShortcutsView;
  /** Keys another action has are refused with `conflict:<action>`. */
  shortcut_set: (request: { action: Action } & Binding) => ShortcutsView;
  /** Puts editor tool `tool` on letter `key`; a letter another tool has fails with `conflict:<tool>`. */
  editor_key_set: (request: { tool: string; key: string }) => Settings;
  /** Gives every shortcut back while a field listens for keys (`on`), then takes them again. */
  shortcuts_suspend: (request: { on: boolean }) => void;
  /** KeenShot starts when the user signs in to Windows. */
  autostart_get: () => boolean;
  autostart_set: (request: { on: boolean }) => boolean;
  /** Allows AI agents or not, from the tray menu. */
  agents_set: (request: { on: boolean }) => void;
  /** Whether `keenshot-cli`'s folder is in the user's PATH; `path_set` adds it or takes it out, and says which. */
  path_get: () => boolean;
  path_set: (request: { on: boolean }) => boolean;
  /** The agents KeenShot knows, and `keenshot-cli.exe` for any other MCP client. Runs each agent's `mcp get`: slow. */
  /** `check` runs each agent's program to ask whether it is connected: on the user's request only. `channel`: why
   *  the agents' channel is not open, if it is not. */
  agent_clients: (request: { check: boolean }) => { cli: string; clients: AgentClient[]; channel: string | null };
  /** Connects an agent with its own `mcp add` command, or disconnects it with `mcp remove`. */
  agent_connect: (request: { id: AgentClient["id"]; on: boolean }) => Ran;
  /** Opens Windows' keyboard settings, where Print Screen is given back to other applications. */
  keyboard_settings_open: () => void;
  /** The first-launch steps are over. */
  welcome_done: () => void;
  /** Writes the settings, the folder and the counter aside; returns what is now in force. */
  settings_set: (request: { settings: Settings }) => Settings;
  /** The file name the template would give a capture taken now. */
  name_preview: (request: { template: string }) => string;
  folder_info: (args?: { destination?: Destination }) => Folder | null;
  /** Asks for a new captures folder; an unusable one comes back refused. `null` when cancelled. */
  folder_pick: (args?: { destination?: Destination }) => Folder | null;
  /** The capture the core asks to dress: width and height as little-endian u32, then RGBA pixels. */
  style_source: (job: { id: number }) => ArrayBuffer;
  /** The desktop's wallpaper: width and height as little-endian u32, then RGBA pixels. */
  wallpaper_image: () => ArrayBuffer;
  /** Changes when the wallpaper does. */
  wallpaper_stamp: () => string;
};

export const call = <K extends keyof Commands>(name: K, ...args: Parameters<Commands[K]>) =>
  invoke<ReturnType<Commands[K]>>(name, (args as unknown[])[0] as InvokeArgs | undefined);

/** Where the editor sends its flat image. `done` puts it back into its thumbnail, or makes it a new capture,
 * and closes the editor; `drag` drags it out as a file until the mouse button is released. */
export type EditorOutput = "copy" | "save" | "save_as" | "done" | "drag";

/** Sends the editor's flat image, raw RGBA, where `action` says, followed by its `project` (FORMAT.md), which the
 * history keeps with the image `done` makes; resolves to the file written, if any. `close`: the page closes after a
 * copy or a save, a choice kept once it succeeded. */
export const editorOutput = (action: EditorOutput, image: ImageData, close: boolean, project = new Uint8Array()) => {
  // Without a project the pixels go as they are, never copied: Copy, Save and Drag send a 4K image often.
  let body = new Uint8Array(image.data.buffer);
  if (project.length) {
    body = new Uint8Array(image.data.length + project.length);
    body.set(image.data);
    body.set(project, image.data.length);
  }
  return invoke<string | null>("editor_output", body, {
    headers: { action, width: String(image.width), project: String(project.length), close: String(close) },
  });
};

/** The words of the editor's image, line by line, as the OCR reads them: the box of each, `[x, y, width, height]`,
 * and its text. */
export const editorWords = (image: ImageData) =>
  invoke<[[number, number, number, number][][], string[][]]>("editor_words", new Uint8Array(image.data.buffer), {
    headers: { width: String(image.width) },
  }).then(([words, texts]) => ({ words, texts }));

/** The box to mask over each sensitive value of the editor's image, of the kinds the settings check. */
export const editorSensitive = (image: ImageData) =>
  invoke<[number, number, number, number][]>("editor_sensitive", new Uint8Array(image.data.buffer), {
    headers: { width: String(image.width) },
  });

/** Saves the calling editor's project (the bytes of its file, FORMAT.md) where the user chooses; resolves to the
 * file written, or `null` when the dialog was cancelled. */
export const editorProject = (bytes: Uint8Array) => invoke<string | null>("editor_project", bytes);

/** Keeps a drawing of the calling take or project (its record, FORMAT.md); resolves to its name. */
export const projectDrawing = (record: Uint8Array) => invoke<string>("project_drawing", record);

/** The picture on the clipboard, read when the user asks to lay it over a film. The project keeps it, once and no larger
 * than its film: the name of its record, and its PNG. */
export const projectPaste = async () => {
  const bytes = await invoke<ArrayBuffer>("project_paste");
  return { name: new TextDecoder().decode(new Uint8Array(bytes, 0, 64)), png: new Uint8Array(bytes, 64) };
};

/** What the core answers when a project has no room for another drawing or sound. */
export const DRAW_FULL = "no room for this drawing";

/** A note as the feedback for an agent lists it, in pixels of the image: an area, or a point when `width` and `height` are 0. */
export type NoteState = "open" | "done";
/** Where a fix shows in the capture an agent took after it, in that capture's pixels. */
export type AfterArea = { x: number; y: number; width: number; height: number };
export type FeedbackNote = { id: number; x: number; y: number; width: number; height: number; text: string; state: NoteState; reply: string; after: number; after_area: AfterArea | null };
/** What an agent's reply, or the user's mark, changed in a note, by its id. */
export type NoteChange = { id: number; state: NoteState; reply: string; after: number; after_area: AfterArea | null };

/** Sends the calling editor's notes to an agent: the annotated image and the masked original (same size), the notes and
 * the project; `feedback` is the folder of an earlier sending, 0 for a new one; `clicked` is when Send to the agent was
 * clicked (`Date.now()`), 0 when the button said Copy. The core writes the feedback folder and hands it to the agents
 * that were waiting at that moment, or copies the text to paste; resolves to the feedback, its sending number, whether an agent got it (`sent`) and how many (`agents`). */
export const editorFeedback = (annotated: ImageData, original: ImageData, notes: FeedbackNote[], project: Uint8Array, feedback: number, clicked: number) => {
  const listed = new TextEncoder().encode(JSON.stringify(notes));
  const body = new Uint8Array(2 * annotated.data.length + listed.length + project.length);
  [annotated.data, original.data, listed, project].reduce((at, part) => (body.set(part, at), at + part.length), 0);
  return invoke<{ feedback: number; rev: number; sent: boolean; agents: number }>("editor_feedback", body, {
    headers: {
      width: String(annotated.width),
      height: String(annotated.height),
      notes: String(listed.length),
      feedback: String(feedback),
      clicked: String(clicked),
    },
  });
};

/** The calling pin shows its image; `decoded` holds the pixels it decoded from a file. The core then sizes and shows its window. */
export const pinReady = (width: number, height: number, decoded?: ImageData) =>
  invoke<void>("pin_ready", decoded ? new Uint8Array(decoded.data.buffer) : new Uint8Array(), {
    headers: { width: String(width), height: String(height) },
  });

/** The pixels of library file `name`, decoded by the page, are copied with the file, or written next to it in
 * `format`; a conversion resolves to the new file's name. */
export const libraryImage = (action: "copy" | "convert", name: string, image: ImageData, format?: Format) =>
  invoke<string | null>("library_image", new Uint8Array(image.data.buffer), {
    headers: { action, name: encodeURIComponent(name), width: String(image.width), ...(format && { format }) },
  });

/** The dressed capture of job `id`, with the look it wears, or nothing when it could not be dressed. */
export const styleResult = (id: number, dressed?: { image: ImageData; style: string }) =>
  invoke<void>("style_result", dressed ? new Uint8Array(dressed.image.data.buffer) : new Uint8Array(), {
    headers: { id: String(id), ...(dressed && { width: String(dressed.image.width), style: dressed.style }) },
  });

/** A capture the core asks the thumbnails' window to dress with a preset. */
export type StyleJob = { id: number; preset: string; scale: number; window: boolean; shuffle: boolean };

/** Events the core emits to the UI. */
export type Events = {
  /** A selection starts; `host` is the overlay under the pointer (or of the screen a link named), which shows the
   * bar (in Video mode for `record`), opening with `area` (x, y, width, height in physical pixels) when a link gave one. */
  "overlay:show": { start: Start; host: string | null; area: [number, number, number, number] | null; link: boolean };
  /** A recording runs: `host` dims around `area` (x, y, width, height in physical pixels), or only frames it. */
  "overlay:record": { host: string | null; area: [number, number, number, number]; dim: boolean; only: boolean; project: boolean };
  "record:state": RecordState;
  /** To the drawings of a take, from its bar. */
  "draw:order": DrawOrder;
  /** A scrolling capture runs: `host` dims around `area` (x, y, width, height in physical pixels) and shows the preview. */
  "overlay:scroll": { host: string | null; area: [number, number, number, number]; dim: boolean; only: boolean };
  "scroll:state": ScrollState;
  /** Sent to one project: how far its export is, 0 to 100, and whether it does the film a second time, too heavy at first. */
  "project:export": [number, boolean];
  "overlay:reset": null;
  /** The bar's mode and delay, for the overlays of the other screens. */
  "overlay:mode": { mode: string; delay: number };
  "thumbs:state": ThumbsState;
  /** An action succeeded on a thumbnail, which confirms it, or the captures folder refused its file. */
  "thumbs:done": { id: number; what: "copied" | "saved" | "unusable" };
  /** Seconds left on the timer's countdown. */
  "countdown:tick": number;
  "style:job": StyleJob;
  /** Sent to one pin: an action on it succeeded, or the captures folder refused its file. */
  "pin:done": "copied" | "saved" | "unusable";
  /** Sent to one pin: it was locked or unlocked. */
  "pin:state": { locked: boolean };
  /** An entry entered or left the history. */
  "history:changed": null;
  "history:drop": boolean;
  "editor:hover": boolean;
  /** A link asks the open preferences for one of their pages. */
  "preferences:page": string;
  /** The settings changed; every surface follows. */
  "settings:changed": Settings;
  /** A newer version was found. */
  "updates:changed": null;
  /** Sent to the editors open on a feedback: an agent answered one of its notes. */
  "feedback:changed": { feedback: number; notes: NoteChange[] };
  /** How many agents now wait for feedback. */
  "agents:waiting": number;
};

export const on = <K extends keyof Events>(name: K, handler: (payload: Events[K]) => void) =>
  listen<Events[K]>(name, (event) => handler(event.payload));
