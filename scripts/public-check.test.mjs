// `public-check.mjs` run on throwaway repositories, under a made-up home folder and identities: `node --test`, run by `pnpm check`.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";

const script = join(import.meta.dirname, "public-check.mjs");
const home = "C:\\Users\\FakeTester";
const term = "Quillfeather";
const good = { name: "Tester", email: "1+Tester@users.noreply.github.com" };
const bad = { name: "Someone", email: "someone@example.com" };

// No global or system Git configuration (signing, hooks, identity), and the made-up home on Windows and Linux alike.
const env = (dir) => ({ ...process.env, HOME: home, USERPROFILE: home, GIT_CONFIG_GLOBAL: join(dir, "no-config"), GIT_CONFIG_NOSYSTEM: "1" });
const git = (dir, args, extra = {}) => execFileSync("git", args, { cwd: dir, env: { ...env(dir), ...extra }, encoding: "utf8" });

const temp = (t) => {
  const dir = mkdtempSync(join(tmpdir(), "public-check-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
};

const commit = (dir, files, who = good) => {
  for (const [name, text] of Object.entries(files)) {
    mkdirSync(dirname(join(dir, name)), { recursive: true });
    writeFileSync(join(dir, name), text);
  }
  git(dir, ["add", "-A"]);
  const id = { GIT_AUTHOR_NAME: who.name, GIT_AUTHOR_EMAIL: who.email, GIT_COMMITTER_NAME: who.name, GIT_COMMITTER_EMAIL: who.email };
  git(dir, ["commit", "-q", "-m", "test"], id);
  return git(dir, ["rev-parse", "HEAD"]).trim();
};

const repo = (t, files, { who, terms } = {}) => {
  const dir = temp(t);
  git(dir, ["init", "-q"]);
  commit(dir, files, who);
  if (terms !== undefined) writeFileSync(join(dir, ".git", "info", "private-terms"), terms);
  return dir;
};

const run = (dir, path = script) => {
  const { status, stdout, stderr } = spawnSync(process.execPath, [path], { cwd: dir, env: env(dir), encoding: "utf8" });
  return { code: status, out: stdout + stderr };
};

// A copy of the script beside its own exemption list, since the script reads the list from its folder.
const withExempt = (t, hashes) => {
  const dir = temp(t);
  copyFileSync(script, join(dir, "public-check.mjs"));
  writeFileSync(join(dir, "public-check-exempt.txt"), `# made up\n${hashes.join("\n")}\n`);
  return join(dir, "public-check.mjs");
};

test("a clean repository with noreply identities passes, and says names are not checked without private terms", (t) => {
  const { code, out } = run(repo(t, { "readme.txt": "hello\n" }));
  assert.equal(code, 0, out);
  assert.match(out, /Public check passed/);
  assert.match(out, /no \.git\/info\/private-terms here/);
});

test("a private term of three characters or less is ignored", (t) => {
  const { code, out } = run(repo(t, { "readme.txt": "xyz\n" }, { terms: `xyz\n${term}\n` }));
  assert.equal(code, 0, out);
  assert.doesNotMatch(out, /no \.git\/info\/private-terms/);
});

test("a tracked file under docs/ fails", (t) => {
  const { code, out } = run(repo(t, { "readme.txt": "hello\n", "docs/notes.md": "private\n" }));
  assert.equal(code, 1, out);
  assert.match(out, /docs\/ is tracked/);
});

const leaks = [
  ["the home folder written with /", home.replace(/\\/g, "/") + "/notes"],
  ["the home folder written with \\", home + "\\notes"],
  ["a private term", `signed ${term}`],
];
for (const [what, text] of leaks) {
  test(`${what} in a tracked file fails, naming the file and line but not the match`, (t) => {
    const { code, out } = run(repo(t, { "notes.txt": `first line\n${text}\n` }, { terms: `${term}\n` }));
    assert.equal(code, 1, out);
    assert.match(out, /notes\.txt:2/);
    assert.ok(!out.toLowerCase().includes("faketester"), out);
    assert.ok(!out.toLowerCase().includes(term.toLowerCase()), out);
  });
}

test("an author without a noreply address fails, naming the commit but not the identity", (t) => {
  const dir = repo(t, { "readme.txt": "hello\n" }, { who: bad });
  const { code, out } = run(dir);
  assert.equal(code, 1, out);
  assert.match(out, new RegExp(`commit ${git(dir, ["rev-parse", "--short=7", "HEAD"]).trim()}`));
  assert.ok(!out.toLowerCase().includes("someone"), out);
});

test("a commit whose full hash is exempt passes, and another non-noreply commit still fails", (t) => {
  const dir = repo(t, { "readme.txt": "hello\n" }, { who: bad });
  const first = git(dir, ["rev-parse", "HEAD"]).trim();
  const copy = withExempt(t, [first]);
  const passed = run(dir, copy);
  assert.equal(passed.code, 0, passed.out);

  const second = commit(dir, { "more.txt": "more\n" }, bad);
  const failed = run(dir, copy);
  assert.equal(failed.code, 1, failed.out);
  assert.match(failed.out, new RegExp(`commit ${second.slice(0, 7)}`));
  assert.ok(!failed.out.includes(first.slice(0, 7)), failed.out);
});

test("a short hash exempts nothing", (t) => {
  const dir = repo(t, { "readme.txt": "hello\n" }, { who: bad });
  const { code, out } = run(dir, withExempt(t, [git(dir, ["rev-parse", "--short=7", "HEAD"]).trim()]));
  assert.equal(code, 1, out);
});
