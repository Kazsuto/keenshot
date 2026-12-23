import type { ComponentType } from "react";
import { createRoot } from "react-dom/client";
import { followSettings } from "./settings";
import "./style/tokens.css";
import { Countdown } from "./surfaces/Countdown";
import { Draw } from "./surfaces/Draw";
import { Editor } from "./surfaces/Editor";
import { History } from "./surfaces/History";
import { Library } from "./surfaces/Library";
import { Menu } from "./surfaces/Menu";
import { Overlay } from "./surfaces/Overlay";
import { Pin } from "./surfaces/Pin";
import { Preferences } from "./surfaces/Preferences";
import { Prompter } from "./surfaces/Prompter";
import { RecordBar } from "./surfaces/RecordBar";
import { Retouch } from "./surfaces/Retouch";
import { ScrollBar } from "./surfaces/ScrollBar";
import { Thumbs } from "./surfaces/Thumbs";
import { Toast } from "./surfaces/Toast";
import { Update } from "./surfaces/Update";
import { Welcome } from "./surfaces/Welcome";
import { Windows } from "./surfaces/Windows";

// One route per surface: the core opens index.html?surface=<name> in each window.
const surfaces: Record<string, ComponentType> = {
  countdown: Countdown,
  draw: Draw,
  editor: Editor,
  history: History,
  library: Library,
  menu: Menu,
  overlay: Overlay,
  pin: Pin,
  preferences: Preferences,
  prompter: Prompter,
  recbar: RecordBar,
  retouch: Retouch,
  scrollbar: ScrollBar,
  thumbs: Thumbs,
  toast: Toast,
  update: Update,
  welcome: Welcome,
  windows: Windows,
};

const name = new URLSearchParams(location.search).get("surface") ?? "";
const Surface = surfaces[name];
if (!Surface) throw new Error(`Unknown surface: "${name}"`);

// The web view's own right-click menu (back, reload, print) has no place on a surface.
window.addEventListener("contextmenu", (event) => event.preventDefault());

// Rendered again when a setting changes, so a new language or size shows at once, state kept.
const root = createRoot(document.getElementById("root")!);
const render = () => root.render(<Surface />);
followSettings(render).then(render);
