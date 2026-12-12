// `pnpm licenses:check`: fails if an npm package shipped in the app (production dependencies) is not under a permissive
// licence. Build-only tools are exempt: they do not ship. The crates have the same list in `src-tauri/deny.toml`.
import { execSync } from "node:child_process";

const ALLOWED = new Set([
  "MIT",
  "Apache-2.0",
  "BSD-2-Clause",
  "BSD-3-Clause",
  "ISC",
  "0BSD",
  "Zlib",
  "Unicode-3.0",
  "CC0-1.0",
  "BSL-1.0",
  "MPL-2.0",
]);

/** Whether an SPDX expression allows a permissive use: one side of an OR, every side of an AND. */
const permissive = (expression) =>
  expression
    .replace(/[()]/g, " ")
    .trim()
    .split(/\s+OR\s+/)
    .some((choice) => choice.split(/\s+AND\s+/).every((id) => ALLOWED.has(id.trim())));

const output = execSync("pnpm licenses list --json --prod", { encoding: "utf8" });
const refused = Object.entries(JSON.parse(output))
  .filter(([licence]) => !permissive(licence))
  .flatMap(([licence, packages]) =>
    packages.map((pkg) => `${pkg.name}@${pkg.versions.join(",")}: ${licence}`),
  );
if (refused.length) {
  console.error(`Not a permissive licence:\n${refused.join("\n")}`);
  process.exit(1);
}
console.log("Every shipped npm package is under a permissive licence.");
