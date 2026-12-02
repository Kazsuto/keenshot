import type { ComponentType } from "react";
import { createRoot } from "react-dom/client";
import "./style/tokens.css";
import { Overlay } from "./surfaces/Overlay";
import { Preferences } from "./surfaces/Preferences";

// One route per surface: the core opens index.html?surface=<name> in each window.
const surfaces: Record<string, ComponentType> = {
  overlay: Overlay,
  preferences: Preferences,
};

const name = new URLSearchParams(location.search).get("surface") ?? "";
const Surface = surfaces[name];
if (!Surface) throw new Error(`Unknown surface: "${name}"`);

createRoot(document.getElementById("root")!).render(<Surface />);
