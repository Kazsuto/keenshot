import { type Settings, call, on } from "./commands";
import { setLanguage } from "./i18n";

let current: Settings;

/** The settings in force, which every surface reads while it renders. */
export const appSettings = () => current;

/** Language, theme and glass of the settings, on this page. */
function apply(settings: Settings) {
  current = settings;
  setLanguage(settings.language);
  const root = document.documentElement;
  // Picks the light or dark value of every token (tokens.css); without it, Windows decides.
  if (settings.theme === "system") delete root.dataset.theme;
  else root.dataset.theme = settings.theme;
  root.toggleAttribute("data-solid", settings.solid);
}

/** Reads the settings before the first render, then follows each change, which `render` shows. */
export async function followSettings(render: () => void) {
  apply(await call("settings_get"));
  on("settings:changed", (settings) => {
    apply(settings);
    render();
  });
}
