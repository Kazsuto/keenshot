// `pnpm pack:msix`: builds the release exes (keenshot.exe and keenshot-cli.exe, without the installer) and packs
// them into the Microsoft Store package, `src-tauri/target/msix/KeenShot_<version>_x64.msix`, unsigned: the Store
// signs it. Needs the Windows SDK (makeappx, makepri); the images come from `src-tauri/icons/icon.svg` through the
// Tauri CLI. It empties `src-tauri/target/msix` before anything else, so after any failure no older package is left
// there to pass for a new one.
import { execFileSync } from "node:child_process";
import { copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const root = join(import.meta.dirname, "..", "src-tauri");
const release = join(root, "target", "release");
const out = join(root, "target", "msix");
const layout = join(out, "layout");
rmSync(out, { recursive: true, force: true });

const fail = (message) => {
  console.error(`pack:msix: ${message}`);
  process.exit(1);
};

const version = readFileSync(join(root, "Cargo.toml"), "utf8").match(/^version = "(\d+\.\d+\.\d+)"/m)?.[1];
if (!version) fail("no x.y.z version in src-tauri/Cargo.toml");
const manifest = readFileSync(join(root, "msix", "AppxManifest.xml"), "utf8").replace(/(<Identity [^>]*Version=")[^"]*"/, `$1${version}.0"`);

// The SDK's tools, from its latest version.
const kits = join(process.env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)", "Windows Kits", "10", "bin");
const sdk = existsSync(kits) && readdirSync(kits).filter((name) => existsSync(join(kits, name, "x64", "makeappx.exe"))).sort().at(-1);
if (!sdk) fail(`no Windows SDK with makeappx.exe in ${kits}`);
const tool = (name, args) => execFileSync(join(kits, sdk, "x64", name), args, { stdio: ["ignore", "ignore", "inherit"] });

// Built here, so the exes packed are this version's, with the UI embedded: an older build, or a bare `cargo build`
// that loads its UI from the dev server, would reach Store users as an update. No bundle: an installer already
// built, whose SHA-256 the release publishes, stays as it is.
const tauri = join(root, "..", "node_modules", "@tauri-apps", "cli", "tauri.js");
execFileSync(process.execPath, [tauri, "build", "--no-bundle"], { cwd: join(root, ".."), stdio: "inherit" });

mkdirSync(join(layout, "Assets"), { recursive: true });
writeFileSync(join(layout, "AppxManifest.xml"), manifest);
for (const exe of ["keenshot.exe", "keenshot-cli.exe"]) copyFileSync(join(release, exe), join(layout, exe));

// The images Windows and the Store ask for (learn.microsoft.com/windows/apps/design/iconography/app-icon-construction):
// each base image of the manifest at 100 to 400 % scale, and the app icon at each target size, also for the dark
// (`unplated`) and light (`lightunplated`) themes. The icon has its own dark plate: one image serves all three.
const scales = { 100: 1, 125: 1.25, 150: 1.5, 200: 2, 400: 4 };
const images = {};
for (const [base, size] of [["Square44x44Logo", 44], ["Square150x150Logo", 150], ["StoreLogo", 50]])
  for (const [scale, factor] of Object.entries(scales)) images[`${base}.scale-${scale}.png`] = Math.round(size * factor);
for (const size of [16, 20, 24, 30, 32, 36, 40, 48, 60, 64, 72, 80, 96, 256])
  for (const theme of ["", "_altform-unplated", "_altform-lightunplated"]) images[`Square44x44Logo.targetsize-${size}${theme}.png`] = size;
const icons = join(out, "icons");
const sizes = [...new Set(Object.values(images))].join(",");
execFileSync(process.execPath, [tauri, "icon", join(root, "icons", "icon.svg"), "-o", icons, "--png", sizes], { stdio: "ignore" });
for (const [name, size] of Object.entries(images)) copyFileSync(join(icons, `${size}x${size}.png`), join(layout, "Assets", name));

// The resource index that lets Windows pick each image by scale, size and theme, and each text of the manifest by
// language (`src-tauri/msix/Strings`, which the index holds whole: the package ships without them): one index,
// without the split into resource packages that the default configuration asks for (for bundles; a single package
// would miss them).
const config = join(out, "priconfig.xml");
const strings = join(layout, "Strings");
cpSync(join(root, "msix", "Strings"), strings, { recursive: true });
tool("makepri.exe", ["createconfig", "/cf", config, "/dq", "en-US_fr-FR", "/pv", "10.0.0", "/o"]);
writeFileSync(config, readFileSync(config, "utf8").replace(/<packaging>[\s\S]*?<\/packaging>/, ""));
tool("makepri.exe", ["new", "/pr", layout, "/cf", config, "/mn", join(layout, "AppxManifest.xml"), "/of", join(layout, "resources.pri"), "/o"]);
rmSync(strings, { recursive: true });

const msix = join(out, `KeenShot_${version}_x64.msix`);
tool("makeappx.exe", ["pack", "/o", "/d", layout, "/p", msix]);
console.log(msix);
