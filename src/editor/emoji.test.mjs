// The emoji search and its keywords: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { test } from "node:test";

import en from "../i18n/emoji.en.json" with { type: "json" };
import fr from "../i18n/emoji.fr.json" with { type: "json" };
import { SETS, search } from "./emoji.ts";

const emojis = SETS.flatMap((set) => set.emojis);

test("every emoji offered has its keywords in English and in French, and no other emoji has any", () => {
  for (const [name, keywords] of [["en", en], ["fr", fr]]) {
    assert.deepEqual(Object.keys(keywords).sort(), [...emojis].sort(), name);
    for (const emoji of emojis) assert.ok(keywords[emoji].length && keywords[emoji].every((word) => word.trim()), `${name} ${emoji}`);
  }
});

test("a word finds the emojis one of whose keywords starts with it, in the order of the sets", () => {
  assert.deepEqual(search("rocket", en), ["🚀"]);
  assert.deepEqual(search("fusée", fr), ["🚀"]);
  assert.deepEqual(search("brok hear", en), ["💔"]);
  assert.deepEqual(search("thumbs", en), ["👍", "👎"]);
});

test("case, accents and œ do not matter, nor do apostrophes", () => {
  assert.deepEqual(search("COEUR BRISE", fr), ["💔"]);
  assert.deepEqual(search("cœur brisé", fr), ["💔"]);
  assert.deepEqual(search("oeil", fr), ["😉"]);
});

test("nothing typed finds nothing, and an unknown word finds nothing", () => {
  assert.deepEqual(search("  ", en), []);
  assert.deepEqual(search("zebra", en), []);
});
