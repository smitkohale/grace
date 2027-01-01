// Builds Grace's CLI and puts it where Tauri bundles it with the desktop app
// (`bundle.externalBin` in app/src-tauri/tauri.conf.json):
//   app/src-tauri/binaries/grace-<target triple>[.exe]
//
// Tauri runs this before `tauri dev` and `tauri build`, passing
// TAURI_ENV_TARGET_TRIPLE, and TAURI_ENV_DEBUG for debug builds. The app's own
// build step needs the file too, so run it by hand before
// `cargo clippy -p grace-app`:
//   node scripts/prepare-sidecar.mjs [--debug]
//
// A release build carries Grace's pages for `grace serve`, so they have to be
// built first (`pnpm -C ui build`). Without them it stops: 0.3.0 went out with a
// CLI that had none. A debug build reads them from ui/dist-packed instead.
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";

const root = join(import.meta.dirname, "..");
const binaries = join(root, "app", "src-tauri", "binaries");
const UNIVERSAL = "universal-apple-darwin";

function run(command, args) {
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit" });
  if (result.error) {
    console.error(`Couldn't run ${command}: ${result.error.message}`);
    process.exit(1);
  }
  if (result.status !== 0) process.exit(result.status ?? 1);
}

function hostTriple() {
  const result = spawnSync("rustc", ["-vV"], { encoding: "utf8" });
  const host = result.stdout?.match(/^host: (\S+)$/m)?.[1];
  if (!host) {
    console.error("Couldn't tell this computer's Rust target from `rustc -vV`.");
    process.exit(1);
  }
  return host;
}

const envDebug = process.env.TAURI_ENV_DEBUG ?? "";
const debug = process.argv.includes("--debug") || !["", "false", "0"].includes(envDebug);
const profile = debug ? "debug" : "release";
const host = hostTriple();
const triple = process.env.TAURI_ENV_TARGET_TRIPLE || host;
const exe = (target) => (target.includes("windows") ? ".exe" : "");

/** The page's own script, whose name changes with what's in it. */
function pageScript() {
  const assets = join(root, "ui", "dist-packed", "assets");
  const script = existsSync(assets) && readdirSync(assets).find((name) => /^index-.*\.js$/.test(name));
  if (!script) {
    console.error("Grace's pages aren't built yet. Run `pnpm -C ui build` first.");
    process.exit(1);
  }
  return script;
}
const script = debug ? null : pageScript();

/**
 * Builds the CLI for `target` and returns the built file. A build for this
 * computer goes to target/<profile>, like the app's own build, so the two
 * share their compiled dependencies; Tauri builds the app with `--target`
 * for any other target, and for each half of a universal Mac app.
 */
function build(target, explicit) {
  const args = ["build", "-p", "grace-cli"];
  if (!debug) args.push("--release");
  if (explicit) args.push("--target", target);
  run("cargo", args);
  const folder = explicit ? join(root, "target", target, profile) : join(root, "target", profile);
  const file = join(folder, `grace${exe(target)}`);
  if (script && !readFileSync(file).includes(script)) {
    console.error(`${relative(root, file)} doesn't carry Grace's pages (${script}).`);
    console.error("Run `cargo clean -p grace-cli`, then try again.");
    process.exit(1);
  }
  return file;
}

/** Copies `file` into place for `target`, leaving an identical copy alone. */
function place(file, target) {
  const placed = join(binaries, `grace-${target}${exe(target)}`);
  const same = existsSync(placed) && readFileSync(placed).equals(readFileSync(file));
  // An untouched file keeps Tauri's build step from running again for nothing.
  if (!same) copyFileSync(file, placed);
  return placed;
}

mkdirSync(binaries, { recursive: true });
let ready;
if (triple === UNIVERSAL) {
  // Tauri builds a universal Mac app once per architecture, and each build
  // needs that architecture's copy; the app bundle gets both, joined by lipo.
  const halves = ["aarch64-apple-darwin", "x86_64-apple-darwin"].map((target) =>
    place(build(target, true), target),
  );
  ready = join(binaries, `grace-${UNIVERSAL}`);
  run("lipo", ["-create", "-output", ready, ...halves]);
} else {
  ready = place(build(triple, triple !== host), triple);
}
console.log(`Grace's CLI (${profile}) is ready for the app: ${relative(root, ready)}`);
