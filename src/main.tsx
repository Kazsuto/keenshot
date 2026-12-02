import type { ComponentType } from "react";
import { createRoot } from "react-dom/client";
import "./style/tokens.css";
import { Countdown } from "./surfaces/Countdown";
import { Editor } from "./surfaces/Editor";
import { History } from "./surfaces/History";
import { Library } from "./surfaces/Library";
import { Menu } from "./surfaces/Menu";
import { Overlay } from "./surfaces/Overlay";
import { Pin } from "./surfaces/Pin";
import { Preferences } from "./surfaces/Preferences";
import { Thumbs } from "./surfaces/Thumbs";
import { Toast } from "./surfaces/Toast";
import { Windows } from "./surfaces/Windows";

// One route per surface: the core opens index.html?surface=<name> in each window.
const surfaces: Record<string, ComponentType> = {
  countdown: Countdown,
  editor: Editor,
  history: History,
  library: Library,
  menu: Menu,
  overlay: Overlay,
  pin: Pin,
  preferences: Preferences,
  thumbs: Thumbs,
  toast: Toast,
  windows: Windows,
};

const name = new URLSearchParams(location.search).get("surface") ?? "";
const Surface = surfaces[name];
if (!Surface) throw new Error(`Unknown surface: "${name}"`);

// The web view's own right-click menu (back, reload, print) has no place on a surface.
window.addEventListener("contextmenu", (event) => event.preventDefault());

createRoot(document.getElementById("root")!).render(<Surface />);
