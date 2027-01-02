// The newest public Grace, which the trials beside this update from. After a
// release, its number and its installers' checksums change here.
//
//   node released.mjs get FOLDER   Downloads its installer for this computer,
//                                  and prints the path
//   node released.mjs pass         Gives this checkout a higher number, if it
//                                  still has the same one: an installer takes
//                                  its own version for a repair, not an update
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const version = "0.3.0";
const installers = {
  win32: [`Grace_${version}_x64-setup.exe`, "04990478223129c8766a5a9b4a29b94d1a2956a77340525b1bbbba3154b64e6b"],
  darwin: [`Grace_${version}_universal.dmg`, "fc32b0c07c8084ce47c6f3bde2695c77bd26f4dba569b66dc8f466ca01da5641"],
  linux: [`Grace_${version}_amd64.deb`, "068dbd731686cdcda239c9438d0d4ecd8eabe497069f92a3eee64d79c1f0317b"],
};
const from = `https://github.com/smitkohale/grace/releases/download/v${version}`;

async function get(folder) {
  const [name, sum] = installers[process.platform];
  const path = join(folder, name);
  if (!existsSync(path)) {
    const answer = await fetch(`${from}/${name}`);
    if (!answer.ok) throw new Error(`${from}/${name}: ${answer.status}`);
    mkdirSync(folder, { recursive: true });
    writeFileSync(path, Buffer.from(await answer.arrayBuffer()));
  }
  const found = createHash("sha256").update(readFileSync(path)).digest("hex");
  if (found !== sum) throw new Error(`${path} isn't the public one: its SHA-256 is ${found}`);
  console.log(path);
}

function pass() {
  const next = version.replace(/\d+$/, (last) => Number(last) + 1);
  // Where this repo says which version it is.
  const places = {
    "Cargo.toml": /^(version = ")([^"]+)/m,
    "Cargo.lock": /^(name = "grace-\w+"\r?\nversion = ")([^"]+)/gm,
    "app/src-tauri/tauri.conf.json": /^( {2}"version": ")([^"]+)/m,
  };
  for (const [name, place] of Object.entries(places)) {
    const path = join(import.meta.dirname, "..", "..", name);
    const text = readFileSync(path, "utf8");
    if (text.search(place) < 0) throw new Error(`${name} has no version where it was`);
    const raised = text.replace(place, (all, before, now) => (now === version ? before + next : all));
    if (raised !== text) writeFileSync(path, raised);
    console.log(`${name}: ${raised === text ? "already has another number" : `${version} -> ${next}, for this trial only`}`);
  }
}

const [step, folder] = process.argv.slice(2);
if (step === "get" && folder) await get(folder);
else if (step === "pass") pass();
else {
  console.error("usage: released.mjs get FOLDER, or pass");
  process.exitCode = 2;
}
