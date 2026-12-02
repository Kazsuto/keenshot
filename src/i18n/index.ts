import en from "./en.json";
import fr from "./fr.json";

export type Key = keyof typeof fr;
export type Language = "system" | "fr" | "en";

// Typing `en` against the French keys makes a missing translation a compile error.
const languages: Record<"fr" | "en", Record<Key, string>> = { fr, en };
/** The language of Windows, as the web view reports it. */
const system = navigator.language.startsWith("fr") ? "fr" : "en";

export let locale: "fr" | "en" = system;
let current = languages[locale];

/** Follows the language the settings choose; the surfaces render again to show it. */
export function setLanguage(language: Language) {
  locale = language === "system" ? system : language;
  current = languages[locale];
  document.documentElement.lang = locale;
}

export const t = (key: Key): string => current[key];
