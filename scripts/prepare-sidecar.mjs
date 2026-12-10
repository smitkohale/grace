// Builds Grace's CLI and puts it where Tauri bundles it with the desktop app
// (`bundle.externalBin` in app/src-tauri/tauri.conf.json):
//   app/src-tauri/binaries/grace-<target triple>[.exe]
//
// Tauri runs this before `tauri dev` and `tauri build`, passing
// TAURI_ENV_TARGET_TRIPLE, and TAURI_ENV_DEBUG for debug builds. The app's own
// build step needs the file too, so run it by hand before
// `cargo clippy -p grace-app`:
//   node scripts/prepare-sidecar.mjs [--debug]
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync } from "node:fs";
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
  return join(folder, `grace${exe(target)}`);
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
