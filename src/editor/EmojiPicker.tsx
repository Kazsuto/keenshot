import { useEffect, useRef, useState } from "react";
import { locale, t } from "../i18n";
import en from "../i18n/emoji.en.json";
import fr from "../i18n/emoji.fr.json";
import { SETS, search } from "./emoji";

/** The keywords of each emoji, in each language of the app. */
const KEYWORDS: Record<"en" | "fr", Record<string, string[]>> = { en, fr };

type Props = { recent: string[]; onPick: (emoji: string) => void };

export function EmojiPicker({ recent, onPick }: Props) {
  const [set, setSet] = useState(0);
  const [query, setQuery] = useState("");
  const field = useRef<HTMLInputElement>(null);
  // The search takes the keyboard when the picker opens, and starts empty the next time.
  useEffect(() => {
    const menu = field.current?.closest("[popover]");
    const onToggle = (event: Event) => ((event as ToggleEvent).newState === "open" ? field.current?.focus() : setQuery(""));
    menu?.addEventListener("toggle", onToggle);
    return () => menu?.removeEventListener("toggle", onToggle);
  }, []);
  const found = query.trim() ? search(query, KEYWORDS[locale]) : null;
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
      <input
        ref={field}
        type="search"
        value={query}
        spellCheck={false}
        placeholder={t("editor.emojiSearch")}
        aria-label={t("editor.emojiSearch")}
        onChange={(event) => setQuery(event.target.value)}
        // Enter places the first emoji found.
        onKeyDown={(event) => event.key === "Enter" && found?.[0] && onPick(found[0])}
        className="h-7 min-w-0 rounded-lg bg-transparent px-2.5 text-[13px] shadow-[inset_0_0_0_1px_var(--gc-line-2)] outline-none focus-visible:shadow-[inset_0_0_0_1.5px_var(--gc-primary)]"
      />
      {found ? (
        <div className="max-h-[236px] overflow-y-auto">
          {found.length ? grid(found) : <p className="px-1 py-2 text-[12.5px] text-gc-muted">{t("editor.emojiNone")}</p>}
        </div>
      ) : (
        <>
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
        </>
      )}
    </div>
  );
}
