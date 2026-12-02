import { useEffect, useState } from "react";
import { call, on } from "../commands";

/** Full-screen selection overlay, one per monitor. Kept hidden and empty between captures. */
export function Overlay() {
  const [active, setActive] = useState(false);

  useEffect(() => {
    const listeners = Promise.all([
      on("overlay:show", () => setActive(true)),
      on("overlay:reset", () => {
        setActive(false);
        // A window shown again first displays its last painted frame:
        // let the empty state reach the screen before hiding.
        requestAnimationFrame(() => requestAnimationFrame(() => call("overlay_hide")));
      }),
    ]);
    listeners.then(() => call("overlay_ready"));

    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") call("overlay_dismiss");
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      listeners.then((offs) => offs.forEach((off) => off()));
    };
  }, []);

  return active ? <div className="fixed inset-0 cursor-crosshair bg-gc-veil" /> : null;
}
