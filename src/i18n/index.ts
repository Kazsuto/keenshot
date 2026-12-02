import en from "./en.json";
import fr from "./fr.json";

export type Key = keyof typeof fr;

// Typing `en` against the French keys makes a missing translation a compile error.
const languages: Record<"fr" | "en", Record<Key, string>> = { fr, en };

// Follows the system language. A user setting will override it once preferences exist.
export const locale = navigator.language.startsWith("fr") ? "fr" : "en";
const current = languages[locale];

export const t = (key: Key): string => current[key];
