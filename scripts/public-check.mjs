// Checks what a commit would make public: no file under `docs/`, no path of this machine (the home folder, the
// workspace root), no private term, and authors and committers on GitHub `noreply` addresses only, except the
// commits listed in `public-check-exempt.txt` beside this script, already public and kept out of the identity check.
// Private terms (a name, a personal email) live one per line in `.git/info/private-terms`, which Git never pushes.
// Usage: `node scripts/public-check.mjs [revision]` (default HEAD). Run by the CI and by the local pre-push hook.
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";

const rev = process.argv[2] ?? "HEAD";
const git = (...args) => execFileSync("git", args, { encoding: "utf8" });
const problems = [];

const docs = git("ls-tree", "-r", "--name-only", rev, "--", "docs").trim();
if (docs) problems.push(`docs/ is tracked: ${docs.split("\n").length} file(s)`);

// The same path is written with `/`, `\`, an escaped `\\`, or `/c/...` in Git Bash, depending on the file.
const variants = (path) => {
  const slashed = path.replace(/\\/g, "/");
  const bash = slashed.replace(/^([A-Za-z]):/, (_, drive) => `/${drive.toLowerCase()}`);
  return [slashed, bash, slashed.replace(/\//g, "\\"), slashed.replace(/\//g, "\\\\")];
};
const home = homedir().replace(/\\/g, "/");
// `D:/Projects` on Windows, `/home/runner` on Linux (the leading `/` gives an empty first part). Skipped when the
// home folder already covers it: `C:/Users` alone would flag the made-up paths of the tests.
const parts = resolve(git("rev-parse", "--show-toplevel").trim()).split(/[\\/]/);
const workspace = parts.slice(0, parts[0] ? 2 : 3).join("/");
const roots = home.toLowerCase().startsWith(workspace.toLowerCase()) ? [home] : [home, workspace];
const termsFile = git("rev-parse", "--git-path", "info/private-terms").trim();
const terms = existsSync(termsFile) ? readFileSync(termsFile, "utf8").split(/\r?\n/).map((t) => t.trim()).filter(Boolean) : [];
const needles = [...new Set([...roots.flatMap(variants), ...terms])].filter((n) => n.length > 3);

const found = spawnSync("git", ["grep", "-I", "-n", "-i", "-F", ...needles.flatMap((n) => ["-e", n]), rev, "--"], { encoding: "utf8" });
if (found.status > 1) throw new Error(found.stderr);
// Only the place is printed, never the matched text: the output can end up in a log or a transcript.
for (const line of found.stdout.split("\n").filter(Boolean)) {
  const [, file, number] = line.split(":");
  problems.push(`private path or term in ${file}:${number}`);
}

const lowered = terms.map((t) => t.toLowerCase());
// Full hashes, one per line, `#` for a comment.
const exempt = new Set(
  readFileSync(join(import.meta.dirname, "public-check-exempt.txt"), "utf8")
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line && !line.startsWith("#")),
);
for (const line of git("log", "--format=%H%x09%an%x09%ae%x09%cn%x09%ce", rev).split("\n").filter(Boolean)) {
  const [full, an, ae, cn, ce] = line.split("\t");
  if (exempt.has(full)) continue;
  const hash = full.slice(0, 7);
  for (const [name, email] of [[an, ae], [cn, ce]]) {
    const handle = email.match(/^\d+\+(.+)@users\.noreply\.github\.com$/)?.[1];
    const github = email === "noreply@github.com" && name === "GitHub";
    if ((handle !== name && !github) || lowered.some((t) => `${name} ${email}`.toLowerCase().includes(t)))
      problems.push(`commit ${hash}: author or committer is not a GitHub noreply handle`);
  }
}

const unique = [...new Set(problems)];
if (unique.length) {
  console.error(`Public check failed on ${rev}:\n- ${unique.join("\n- ")}`);
  process.exit(1);
}
console.log(`Public check passed on ${rev}${terms.length ? "" : " (no .git/info/private-terms here: names not checked)"}.`);
