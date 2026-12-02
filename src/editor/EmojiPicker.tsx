import { useState } from "react";
import { type Key, t } from "../i18n";

/** A short set of emojis by category, drawn by the system's emoji font. */
const SETS: { label: Key; emojis: string[] }[] = [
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

type Props = { recent: string[]; onPick: (emoji: string) => void };

export function EmojiPicker({ recent, onPick }: Props) {
  const [set, setSet] = useState(0);
  const grid = (emojis: string[]) => (
    <div className="grid grid-cols-8 gap-0.5">
      {emojis.map((emoji) => (
        <button
          key={emoji}
          aria-label={emoji}
          onClick={() => onPick(emoji)}
          className="grid size-8 place-items-center rounded-lg text-[20px] leading-none hover:bg-gc-fill-h focus-visible:bg-gc-fill-h"
          style={{ fontFamily: '"Segoe UI Emoji", sans-serif' }}
        >
          {emoji}
        </button>
      ))}
    </div>
  );
  return (
    <div className="grid w-[284px] gap-2 p-2 text-gc-ink">
      {recent.length > 0 && (
        <>
          <span className="px-1 text-[12px] text-gc-muted">{t("editor.recentEmojis")}</span>
          {grid(recent)}
        </>
      )}
      <div role="tablist" className="flex gap-0.5 rounded-full bg-gc-fill p-[3px]">
        {SETS.map((entry, index) => (
          <button
            key={entry.label}
            role="tab"
            aria-selected={set === index}
            onClick={() => setSet(index)}
            className={`h-6 flex-1 rounded-full text-[12px] ${set === index ? "bg-gc-seg text-gc-seg-ink shadow-gc-seg" : "text-gc-ink-2 hover:text-gc-ink"}`}
          >
            {t(entry.label)}
          </button>
        ))}
      </div>
      <div className="max-h-[208px] overflow-y-auto">{grid(SETS[set].emojis)}</div>
    </div>
  );
}
