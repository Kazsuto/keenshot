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
// `GITHUB_ACTIONS` is dropped: the `test` job runs in GitHub Actions too, where the script looks for no home path.
const env = (dir) => {
  const { GITHUB_ACTIONS, ...rest } = process.env;
  return { ...rest, HOME: home, USERPROFILE: home, GIT_CONFIG_GLOBAL: join(dir, "no-config"), GIT_CONFIG_NOSYSTEM: "1" };
};
const git = (dir, args, extra = {}) => execFileSync("git", args, { cwd: dir, env: { ...env(dir), ...extra }, encoding: "utf8" });

const temp = (t) => {
  const dir = mkdtempSync(join(tmpdir(), "public-check-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
};

const commit = (dir, files, who = good, message = "test") => {
  for (const [name, text] of Object.entries(files).filter(([, text]) => text !== null)) {
    mkdirSync(dirname(join(dir, name)), { recursive: true });
    writeFileSync(join(dir, name), text);
  }
  for (const name of Object.keys(files).filter((name) => files[name] === null)) rmSync(join(dir, name));
  git(dir, ["add", "-A"]);
  git(dir, ["commit", "-q", "-m", message], as(who));
  return git(dir, ["rev-parse", "HEAD"]).trim();
};
const as = (who) => ({ GIT_AUTHOR_NAME: who.name, GIT_AUTHOR_EMAIL: who.email, GIT_COMMITTER_NAME: who.name, GIT_COMMITTER_EMAIL: who.email });

const repo = (t, files, { who, terms } = {}) => {
  const dir = temp(t);
  git(dir, ["init", "-q"]);
  commit(dir, files, who);
  if (terms !== undefined) writeFileSync(join(dir, ".git", "info", "private-terms"), terms);
  return dir;
};

const run = (dir, path = script, args = [], extra = {}) => {
  const { status, stdout, stderr } = spawnSync(process.execPath, [path, ...args], { cwd: dir, env: { ...env(dir), ...extra }, encoding: "utf8" });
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

// The output never repeats what it found: no part of the made-up home or of the private term.
const quiet = (out) => {
  assert.ok(!out.toLowerCase().includes("faketester"), `the output repeats the home folder:\n${out}`);
  assert.ok(!out.toLowerCase().includes(term.toLowerCase()), `the output repeats the private term:\n${out}`);
};
const slashed = home.replace(/\\/g, "/");

test("a leak added by one commit and removed by the next still fails: the history is public, not only the tip", (t) => {
  const dir = repo(t, { "notes.txt": `first line\n${slashed}/notes\n` });
  const leak = git(dir, ["rev-parse", "HEAD"]).trim();
  commit(dir, { "notes.txt": "first line\n" });
  const { code, out } = run(dir);
  assert.equal(code, 1, `a leak removed by a later commit passed the check:\n${out}`);
  assert.match(out, /notes\.txt:2/);
  assert.match(out, new RegExp(`commit ${leak.slice(0, 7)}`));
  quiet(out);
});

test("a docs/ file added then removed fails", (t) => {
  const dir = repo(t, { "readme.txt": "hello\n", "docs/notes.md": "private\n" });
  commit(dir, { "docs/notes.md": null });
  const { code, out } = run(dir);
  assert.equal(code, 1, `a docs/ file removed by a later commit passed the check:\n${out}`);
  assert.match(out, /docs\/ is tracked/);
});

test("a clean history of several commits passes", (t) => {
  const dir = repo(t, { "readme.txt": "hello\n" }, { terms: `${term}\n` });
  commit(dir, { "more.txt": "more\n" });
  commit(dir, { "readme.txt": null });
  const { code, out } = run(dir);
  assert.equal(code, 0, out);
});

test("the pre-push form checks only the commits the remote does not have", (t) => {
  // The first commit stands for history already public: its identity would fail, but it is on the remote.
  const dir = repo(t, { "readme.txt": "hello\n" }, { who: bad });
  git(dir, ["update-ref", "refs/remotes/origin/main", "HEAD"]);
  const prepush = ["HEAD", "--not", "--remotes=origin"];
  const fresh = commit(dir, { "more.txt": "more\n" });
  const passed = run(dir, script, prepush);
  assert.equal(passed.code, 0, `a new clean commit failed on the history the remote already has:\n${passed.out}`);
  assert.equal(run(dir).code, 1, "the whole history, as the CI checks it, should still fail on the first commit");

  commit(dir, { "notes.txt": `${slashed}/notes\n` });
  commit(dir, { "notes.txt": null });
  const failed = run(dir, script, prepush);
  assert.equal(failed.code, 1, `a leak in a new commit, removed before the push, passed the pre-push form:\n${failed.out}`);
  assert.match(failed.out, /notes\.txt:1/);
  assert.ok(!failed.out.includes(fresh.slice(0, 7)), failed.out);
  quiet(failed.out);
});

for (const [what, message] of [
  ["the home folder", `moved ${slashed}/notes`],
  ["a private term", `thanks ${term}`],
]) {
  test(`${what} in a commit message fails, naming the commit but not the match`, (t) => {
    const dir = repo(t, { "readme.txt": "hello\n" }, { terms: `${term}\n` });
    const hash = commit(dir, { "more.txt": "more\n" }, good, message);
    const { code, out } = run(dir);
    assert.equal(code, 1, `a commit message with ${what} passed the check:\n${out}`);
    assert.match(out, new RegExp(`commit ${hash.slice(0, 7)}: private path or term in the message`));
    quiet(out);
  });
}

test("a private term of three characters or less is ignored in identities too", (t) => {
  // "hub" is part of every users.noreply.github.com address.
  const { code, out } = run(repo(t, { "readme.txt": "hello\n" }, { terms: `hub\n${term}\n` }));
  assert.equal(code, 0, `a three-character term failed a valid noreply identity:\n${out}`);
});

test("a private path in a binary file fails, naming the file only", (t) => {
  const { code, out } = run(repo(t, { "img.bin": `${slashed}/x\0bin` }));
  assert.equal(code, 1, `a binary file with a private path passed the check:\n${out}`);
  assert.match(out, /img\.bin/);
  quiet(out);
});

// A plain `git log` shows no files for a merge commit: what the merge itself adds must still be read.
const merged = (t, files) => {
  const dir = repo(t, { "readme.txt": "hello\n" }, { terms: `${term}\n` });
  git(dir, ["checkout", "-q", "-b", "side"]);
  commit(dir, { "side.txt": "side\n" });
  git(dir, ["checkout", "-q", "-"]);
  commit(dir, { "main.txt": "main\n" });
  git(dir, ["merge", "-q", "--no-commit", "side"], as(good));
  const hash = commit(dir, files, good, "merge");
  assert.equal(git(dir, ["rev-list", "--parents", "-n", "1", hash]).trim().split(" ").length, 3, "not a merge commit");
  return { dir, hash };
};

test("a docs/ file and a private file name added by a merge commit itself fail", (t) => {
  const { dir, hash } = merged(t, { "docs/secret.md": "private\n", [`${term}-notes.txt`]: "hello\n" });
  const { code, out } = run(dir);
  assert.equal(code, 1, `files added by the merge commit itself passed the check:\n${out}`);
  assert.match(out, /docs\/ is tracked: 1 file/);
  assert.match(out, new RegExp(`commit ${hash.slice(0, 7)}: private path or term in a file name`));
  quiet(out);
});

test("a clean merge passes", (t) => {
  const { code, out } = run(merged(t, {}).dir);
  assert.equal(code, 0, out);
});

test("a private term after a \\x01 byte in a commit message still fails", (t) => {
  const dir = repo(t, { "readme.txt": "hello\n" }, { terms: `${term}\n` });
  const hash = commit(dir, { "more.txt": "more\n" }, good, `fix\x01 thanks ${term}`);
  const { code, out } = run(dir);
  assert.equal(code, 1, `the message after a \\x01 byte was not read:\n${out}`);
  assert.match(out, new RegExp(`commit ${hash.slice(0, 7)}: private path or term in the message`));
  quiet(out);
});

test("a docs/ file whose name Git would quote (a tab) fails", (t) => {
  // NTFS refuses the name, so it goes straight into the index, as a commit made on another system would bring it.
  const dir = repo(t, { "readme.txt": "hello\n" });
  const blob = git(dir, ["hash-object", "-w", "readme.txt"]).trim();
  git(dir, ["-c", "core.protectNTFS=false", "update-index", "--add", "--cacheinfo", `100644,${blob},docs/a\tb.md`]);
  git(dir, ["-c", "core.protectNTFS=false", "commit", "-q", "-m", "tab"], as(good));
  const { code, out } = run(dir);
  assert.equal(code, 1, `a quoted docs/ name passed the check:\n${out}`);
  assert.match(out, /docs\/ is tracked: 1 file/);
});

test("a private path in a file whose name holds a private term names the commit, not the file", (t) => {
  const { code, out } = run(repo(t, { [`${term}-notes.txt`]: `${slashed}/x\n` }, { terms: `${term}\n` }));
  assert.equal(code, 1, out);
  quiet(out);
});

test("a private term in a tracked file name fails, naming the commit only", (t) => {
  const dir = repo(t, { "readme.txt": "hello\n" }, { terms: `${term}\n` });
  const hash = commit(dir, { [`${term}-notes.txt`]: "hello\n" });
  const { code, out } = run(dir);
  assert.equal(code, 1, `a file name with a private term passed the check:\n${out}`);
  assert.match(out, new RegExp(`commit ${hash.slice(0, 7)}: private path or term in a file name`));
  quiet(out);
});

// The CI reads the whole public history, where this script's own comments may name a runner's home folder.
const runner = { HOME: "/home/runner", USERPROFILE: "/home/runner" };
const ci = { ...runner, GITHUB_ACTIONS: "true" };

test("in GitHub Actions the runner's home folder in a file passes, and the same repository fails elsewhere", (t) => {
  const dir = repo(t, { "notes.txt": "/home/runner/x\n" });
  const inCi = run(dir, script, [], ci);
  assert.equal(inCi.code, 0, `in GitHub Actions, the runner's home folder was taken for a private path:\n${inCi.out}`);
  assert.match(inCi.out, /paths not checked/);
  const onPc = run(dir, script, [], runner);
  assert.equal(onPc.code, 1, `outside GitHub Actions, the home folder in a file passed:\n${onPc.out}`);
  assert.match(onPc.out, /notes\.txt:1/);
});

test("in GitHub Actions a docs/ file and a non-noreply author still fail", (t) => {
  const { code, out } = run(repo(t, { "docs/notes.md": "private\n" }, { who: bad }), script, [], ci);
  assert.equal(code, 1, out);
  assert.match(out, /docs\/ is tracked/);
  assert.match(out, /not a GitHub noreply handle/);
});
