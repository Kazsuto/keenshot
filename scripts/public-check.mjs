// Checks what a set of commits would make public, each commit and not only the last: no file under `docs/`, no path
// of this machine (the home folder, the workspace root) and no private term in a file, a file name or a commit
// message, and authors and committers on GitHub `noreply` addresses only, except the commits listed in
// `public-check-exempt.txt` beside this script, already public and kept out of the identity check.
// Private terms (a name, a personal email) live one per line in `.git/info/private-terms`, which Git never pushes.
// Usage: `node scripts/public-check.mjs [revisions...]`, any `git rev-list` arguments (default HEAD, the whole
// history, as the CI runs it). The local pre-push hook passes `<sha> --not --remotes=<remote>`: the new commits only.
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const range = process.argv.length > 2 ? process.argv.slice(2) : ["HEAD"];
const rev = range.join(" ");
const git = (...args) => execFileSync("git", args, { encoding: "utf8", maxBuffer: 1 << 30 });
const problems = [];
const commits = git("rev-list", ...range).split("\n").filter(Boolean);

// The same path is written with `/`, `\`, an escaped `\\`, or `/c/...` in Git Bash, depending on the file.
const variants = (path) => {
  const slashed = path.replace(/\\/g, "/");
  const bash = slashed.replace(/^([A-Za-z]):/, (_, drive) => `/${drive.toLowerCase()}`);
  return [slashed, bash, slashed.replace(/\//g, "\\"), slashed.replace(/\//g, "\\\\")];
};
// GitHub Actions runs on a runner whose folders hold nothing private: no path is looked for there.
const ci = process.env.GITHUB_ACTIONS === "true";
const home = homedir().replace(/\\/g, "/");
// `D:/Projects` on Windows, the first two folders on Linux (the leading `/` gives an empty first part). Skipped when
// the home folder already covers it: `C:/Users` alone would flag the made-up paths of the tests.
const parts = resolve(git("rev-parse", "--show-toplevel").trim()).split(/[\\/]/);
const workspace = parts.slice(0, parts[0] ? 2 : 3).join("/");
const roots = ci ? [] : home.toLowerCase().startsWith(workspace.toLowerCase()) ? [home] : [home, workspace];
const termsFile = git("rev-parse", "--git-path", "info/private-terms").trim();
// Three characters or less would match too much: `hub` is in every noreply address.
const terms = existsSync(termsFile)
  ? readFileSync(termsFile, "utf8").split(/\r?\n/).map((t) => t.trim()).filter((t) => t.length > 3)
  : [];
const needles = [...new Set([...roots.flatMap(variants), ...terms])].filter((n) => n.length > 3);
const lowered = needles.map((n) => n.toLowerCase());
const leaks = (text) => lowered.some((n) => text.toLowerCase().includes(n));

// Only the place is printed, never the matched text: the output can end up in a log or a transcript.
// Every path each commit adds or changes, with `docs/` and private terms looked for in the names. `--cc` lists what
// a merge commit itself brings (a plain log shows no files for a merge); `-z` keeps names unquoted, split on NUL,
// which a name cannot hold. A commit's line is its full hash; its first name follows a `\n`.
const docs = new Set();
const all = new Set(commits);
let hash;
for (const token of git("log", "-z", "--cc", "--no-renames", "--diff-filter=d", "--name-only", "--format=%H", ...range).split("\0")) {
  if (all.has(token)) {
    hash = token.slice(0, 7);
    continue;
  }
  const path = token.replace(/^\n/, "");
  if (path.startsWith("docs/")) docs.add(path);
  if (leaks(path)) problems.push(`commit ${hash}: private path or term in a file name`);
}
if (docs.size) problems.push(`docs/ is tracked: ${docs.size} file(s)`);

// Every commit's tree, binary files included, a hundred at a time to stay under the Windows command line limit.
// A line still there in later commits is named once, at the newest commit that has it.
const places = new Map();
// Without a path or a term there is nothing to look for: `git grep` refuses no pattern.
for (let i = 0; needles.length && i < commits.length; i += 100) {
  const grep = ["grep", "-n", "-o", "-i", "-F", ...needles.flatMap((n) => ["-e", n]), ...commits.slice(i, i + 100), "--"];
  const found = spawnSync("git", grep, { encoding: "utf8", maxBuffer: 1 << 30 });
  if (found.status !== 0 && found.status !== 1) throw new Error(found.error?.message ?? found.stderr);
  for (const line of found.stdout.split("\n").filter(Boolean)) {
    // `<commit>:<file>:<line>:<match>`, or `Binary file <commit>:<file> matches`.
    const binary = line.match(/^Binary file ([0-9a-f]+):(.+) matches$/);
    const [hash, file, number] = binary ? [binary[1], binary[2]] : line.split(":");
    // A file whose name is private too is left unnamed: its commit is named instead.
    const place = leaks(file) ? "a file with a private name" : number ? `${file}:${number}` : `${file} (binary)`;
    if (!places.has(place)) places.set(place, hash.slice(0, 7));
  }
}
for (const [place, hash] of places) problems.push(`private path or term in ${place} at commit ${hash}`);

// One commit per NUL, which Git refuses in a message: the hash, then the message.
for (const block of git("log", "-z", "--format=%h%n%B", ...range).split("\0")) {
  const newline = block.indexOf("\n");
  if (newline > 0 && leaks(block.slice(newline))) problems.push(`commit ${block.slice(0, newline)}: private path or term in the message`);
}

// Full hashes, one per line, `#` for a comment.
const exempt = new Set(
  readFileSync(join(import.meta.dirname, "public-check-exempt.txt"), "utf8")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#")),
);
for (const line of git("log", "--format=%H%x09%an%x09%ae%x09%cn%x09%ce", ...range).split("\n").filter(Boolean)) {
  const [full, an, ae, cn, ce] = line.split("\t");
  if (exempt.has(full)) continue;
  const hash = full.slice(0, 7);
  for (const [name, email] of [[an, ae], [cn, ce]]) {
    const handle = email.match(/^\d+\+(.+)@users\.noreply\.github\.com$/)?.[1];
    const github = email === "noreply@github.com" && name === "GitHub";
    if ((handle !== name && !github) || terms.some((t) => `${name} ${email}`.toLowerCase().includes(t.toLowerCase())))
      problems.push(`commit ${hash}: author or committer is not a GitHub noreply handle`);
  }
}

const unique = [...new Set(problems)];
if (unique.length) {
  console.error(`Public check failed on ${rev}:\n- ${unique.join("\n- ")}`);
  process.exit(1);
}
const skipped = [ci && "GitHub Actions: paths not checked", !terms.length && "no .git/info/private-terms here: names not checked"];
const note = skipped.filter(Boolean).join("; ");
console.log(`Public check passed on ${rev}${note ? ` (${note})` : ""}.`);
