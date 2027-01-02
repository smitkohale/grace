// Makes this folder's fixture with the real Grace 0.3.0: the data of someone
// who used her for a while, in two made-up projects (`person.mjs`). Only needed
// again if the fixture should hold something else; the tests read what's here.
//
//   git worktree add ../grace-0.3.0 v0.3.0
//   cargo build -p grace-cli   (in there)
//   node tests/fixtures/grace-0.3.0/make.mjs ../grace-0.3.0/target/debug/grace
//
// - grace.db: the database as 0.3.0 left it.
// - files.json: every other file by its path, Claude Code's sessions, Grace's
//   own folder and the two projects included.
// - said.json: what 0.3.0 answered about it all, to compare with.
// `ROOT` is the folder they were made in. The tests put theirs in its place, one
// as long: the database remembers where things are in the session files.
import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { join, relative, resolve } from "node:path";
import { everything, live, projects, serve } from "./person.mjs";

const ROOT = `/tmp/grace-0.3.0-fixture/${"x".repeat(95)}`;
const exe = resolve(process.argv[2]);
const here = import.meta.dirname;
const home = join(ROOT, "Test User");
const grace = join(home, ".grace");

rmSync(ROOT, { recursive: true, force: true });
const { maple, tea } = projects(home);
for (const folder of [join(maple, ".git"), tea, join(ROOT, "empty"), join(ROOT, "program")])
  mkdirSync(folder, { recursive: true });

const env = {
  PATH: process.env.PATH,
  GRACE_HOME: grace,
  GRACE_DISCOVERY_HOME: home,
  CLAUDE_CONFIG_DIR: join(home, ".claude"),
  LOCALAPPDATA: join(ROOT, "local"),
  GRACE_OLLAMA_ADDR: "127.0.0.1:9",
};
await live({ exe, env, home });
const said = await serve({ exe, env }, ({ get }) => everything(get));
writeFileSync(join(here, "said.json"), `${JSON.stringify(said, null, 1)}\n`);

const files = {};
const walk = (folder) => {
  for (const name of readdirSync(folder).sort()) {
    const path = join(folder, name);
    if (statSync(path).isDirectory()) walk(path);
    else if (!/grace\.db(-\w+)?$|\/bin\/grace$/.test(path))
      files[relative(ROOT, path)] = readFileSync(path, "utf8");
  }
};
walk(ROOT);
writeFileSync(join(here, "files.json"), `${JSON.stringify(files, null, 1)}\n`);
copyFileSync(join(grace, "grace.db"), join(here, "grace.db"));
console.log(execFileSync(exe, ["changes"], { env, encoding: "utf8" }));
