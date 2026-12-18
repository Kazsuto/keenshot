// The emojis the editor offers, by category, and the search through their keywords.
import type { Key } from "../i18n";

/** A short set of emojis by category, drawn by the system's emoji font. */
export const SETS: { label: Key; emojis: string[] }[] = [
  {
    label: "emoji.faces",
    emojis: [..."😀😃😄😁😆😅😂🙂😉😊😍🤩😘😎🤓🧐🤔🤨😐😶🙄😏😬😮😲😳🥺😢😭😤😡🤯😱🥳😴🤢🤒🤗🤫😇"],
  },
  {
    label: "emoji.hands",
    emojis: [..."👍👎👌✌🤞🤟🤘👈👉👆👇☝✋🤚🖐👋🤙💪🙏👏🙌🤝✍👀🧠"],
  },
  {
    label: "emoji.symbols",
    emojis: [..."✅❌⚠❗❓💡🔥⭐✨💯🎯📌📍🔴🟠🟡🟢🔵🟣⚫⚪❤💔➡⬅⬆⬇↩🔁🔒🔓🚫⛔🆕🆗🆘"],
  },
  {
    label: "emoji.objects",
    emojis: [..."💻🖥⌨🖱📱📷🔍🔎📎✂📝📄📁📅⏰⏳🔔📣💬💭🔗🔑🛠⚙🧩🐛🚀🎉🎁☕🏆💰📈📉🗑"],
  },
];

/** Lower case, without accents, `œ` and `æ` spelt out, cut into words: "Cœur brisé" and "coeur brise" read alike. */
const wordsOf = (text: string) =>
  text
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .replace(/œ/g, "oe")
    .replace(/æ/g, "ae")
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);

/** The emojis whose keywords hold every word of `query`, each as the start of one of them, in the order of the sets. */
export function search(query: string, keywords: Record<string, string[]>): string[] {
  const asked = wordsOf(query);
  if (!asked.length) return [];
  return SETS.flatMap((set) => set.emojis).filter((emoji) => {
    const known = wordsOf((keywords[emoji] ?? []).join(" "));
    return asked.every((word) => known.some((other) => other.startsWith(word)));
  });
}
