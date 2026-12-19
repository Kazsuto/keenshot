import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import test from "node:test";

const guides = ["README.md", "USAGE.md", "AUTOMATION.md", "FORMAT.md"];
const read = file => readFileSync(file, "utf8").replaceAll("\r\n", "\n");
const words = text => text.match(/\S+/g)?.length ?? 0;
const visible = text => text.replace(/<details>\s*<summary>(.*?)<\/summary>[^]*?<\/details>/gi, "$1");
const prose = text => text.replace(/^```[^]*?^```[ \t]*$/gm, "").replace(/`[^`\n]*`/g, "");

// The guides use plain ATX headings, inline links and HTML images.
function checkStructure(file, source) {
  const text = prose(source);
  const stack = [];
  for (const [tag, close, name] of text.matchAll(/<(\/?)(details|summary)\b[^>]*>/gi)) {
    if (close) {
      assert.equal(stack.pop(), name, `${file}: unexpected ${tag}`);
    } else {
      assert.equal(stack.at(), name === "summary" ? "details" : undefined, `${file}: misplaced ${tag}`);
      stack.push(name);
    }
  }
  assert.equal(stack.length, 0, `${file}: unclosed ${stack.at(-1)}`);
  assert.doesNotMatch(text, /<details\b[^>]*>(?!\s*<summary>\s*[^<\s])/i, `${file}: missing summary`);

  for (const [, target] of text.matchAll(/(?:\]\(|(?:src|href)=["'])([^)"'\s]+)/g)) {
    if (/^(?:[a-z]+:|\/\/)/i.test(target)) continue;
    const [path, anchor] = decodeURIComponent(target).split("#");
    const dest = path || file;
    assert.ok(existsSync(dest), `${file}: missing ${target}`);
    if (!anchor) continue;
    const headings = read(dest).matchAll(/^#{1,6} (.+)$/gm);
    const ids = Array.from(headings, ([, title]) =>
      title.toLowerCase().replace(/[^\p{L}\p{N} _-]/gu, "").replaceAll(" ", "-"));
    assert.ok(ids.includes(anchor), `${file}: broken link ${target}`);
  }
}

function warnings(text, previous) {
  const notes = [];
  const count = words(visible(text));
  if (count > 3000) notes.push(`${count} visible words (target 3000)`);
  if (previous && words(text) > words(previous) * 1.1) notes.push("Guide grew by more than 10%");
  for (const section of text.split(/(?=^#{1,6} )/m)) {
    const title = section.startsWith("#") ? section.split("\n", 1)[0] : "Introduction";
    if (words(visible(section)) > 400) notes.push(`${title}: over 400 visible words`);
  }
  for (const paragraph of text.split(/\n\s*\n/)) {
    if (/^(?:[|#<]|```)/.test(paragraph)) continue;
    for (const part of paragraph.split(/\n(?= *(?:-|\d+\.) )/)) {
      if (words(part) > 80) notes.push(`Over 80 words: ${part.slice(0, 60)}…`);
    }
  }
  return notes;
}

test("Public guides have working local links, images and disclosures", () => {
  for (const file of guides) checkStructure(file, read(file));
});

test("Review guide length", t => {
  const text = read("USAGE.md");
  // Compare local edits to HEAD, or a committed guide to its previous revision.
  const base = spawnSync("git", ["log", "-2", "--format=%H", "--", "USAGE.md"], { encoding: "utf8" });
  let baseline;
  for (const revision of base.stdout?.trim().split("\n") ?? []) {
    if (!revision) continue;
    const previous = spawnSync("git", ["show", revision + ":USAGE.md"], { encoding: "utf8" });
    if (previous.status !== 0 || previous.stdout.replaceAll("\r\n", "\n") === text) continue;
    baseline = previous.stdout;
    break;
  }
  if (!baseline) t.diagnostic("Growth unknown: no earlier guide in this checkout");
  for (const note of warnings(text, baseline)) t.diagnostic("Review USAGE.md: " + note);
});

test("Broken references and disclosures fail, prose limits only warn", () => {
  for (const defect of ["[x](#missing)", '<img src="missing.png">', "<details><summary>x</summary>", "<details></details>"]) {
    assert.throws(() => checkStructure("USAGE.md", defect), assert.AssertionError);
  }
  assert.deepEqual(warnings("word ".repeat(3001), "short").map(note => note.split(" ")[0]),
    ["3001", "Guide", "Introduction:", "Over"]);
  assert.deepEqual(warnings("<details><summary>More</summary>\n\n" + "| data ".repeat(3200) + "\n\n</details>"), []);
  assert.deepEqual(warnings("word ".repeat(80)), []);
});
