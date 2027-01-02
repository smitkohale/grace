// A made-up person for the real app, on a computer that's thrown away afterwards
// (windows.ps1, mac.sh and linux.sh beside this). It writes in the home folder of
// whoever runs it, where Grace and the AIs look, so it needs to be told twice.
//
//   node made-up.mjs make GRACE     Two projects with rules, chats, blocks and
//                                   more, made with this Grace's CLI
//   node made-up.mjs remember GRACE What she says about it all, and every file
//   node made-up.mjs same GRACE     Is all of that still so, with this one?
//   node made-up.mjs refuses        Do the blocks refuse, through the hooks as
//                                   they're written, in the AIs' own shells?
//   node made-up.mjs more GRACE     Codex, Safe stop and asking Grace as well,
//                                   beside hooks that other people wrote
//   node made-up.mjs gone           Is Grace out of every AI's settings, with
//                                   theirs and her data as they were?
//
// Codex comes later, with `more`: Grace 0.3.0 doesn't know it yet.
import { execFileSync, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import { pathToFileURL } from "node:url";
import { everything, live, projects, serve } from "../../tests/fixtures/grace-0.3.0/person.mjs";

const windows = process.platform === "win32";
const fixtures = join(import.meta.dirname, "..", "..", "tests", "fixtures");
const home = homedir();
const { maple, tea } = projects(home);
const both = [maple, tea];
const graceHome = join(home, ".grace");
const codexHome = join(home, ".codex");
const codexHooks = join(codexHome, "hooks.json");
const servers = { claude: join(home, ".claude.json"), codex: join(codexHome, "config.toml") };
const claudeHooks = (project) => join(project, ".claude", "settings.local.json");
const notes = join(tmpdir(), "grace-try-app.json");

const read = (path) => (existsSync(path) ? readFileSync(path, "utf8") : null);
const json = (path) => JSON.parse(read(path) ?? "{}");
const write = (path, text) => {
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
};
const writeJson = (path, value) => write(path, `${JSON.stringify(value, null, 2)}\n`);

let wrong = 0;
function check(what, ok, more = "") {
  console.log(`${ok ? "ok   " : "WRONG"} ${what}${ok || !more ? "" : `\n${more}`}`);
  if (!ok) wrong += 1;
}

/** Every file in `folder`, by its path in there. */
export function files(folder) {
  const found = {};
  const walk = (at) => {
    for (const name of existsSync(at) ? readdirSync(at).sort() : []) {
      const path = join(at, name);
      if (statSync(path).isDirectory()) walk(path);
      else found[relative(folder, path)] = readFileSync(path, "base64");
    }
  };
  walk(folder);
  return found;
}

/**
 * Where `now` no longer has what was `said` before. New fields and new records
 * are fine. Records are told by their ID: two chats of the same moment can
 * change places.
 */
export function lost(said, now, at = "") {
  if (Array.isArray(said) && Array.isArray(now)) {
    const known = said.every((one) => one?.id !== undefined);
    if (!known && said.length !== now.length) return [`${at}: ${said.length} became ${now.length}`];
    return said.flatMap((one, n) =>
      known
        ? lost(one, now.find((other) => other?.id === one.id), `${at}[id ${one.id}]`)
        : lost(one, now[n], `${at}[${n}]`),
    );
  }
  if (said && now && typeof said === "object" && typeof now === "object") {
    return Object.keys(said).flatMap((key) => lost(said[key], now[key], `${at}.${key}`));
  }
  // The note's first line says when it was written.
  const rest = (text) => String(text).split("\n").slice(1).join("\n");
  const same = at.endsWith("/brief.text") ? rest(said) === rest(now) : said === now;
  return same ? [] : [`${at}: ${JSON.stringify(said)} became ${JSON.stringify(now)}`];
}

/** Whether a command in an AI's settings is one of Grace's hooks. */
const isGraces = (command = "") => / (hook|safe-stop-for) (claude-code|codex) /.test(command);

/** Every hook in a settings file: where it stands, its tools and the hook. */
export function hooksIn(text) {
  const found = [];
  for (const [event, groups] of Object.entries(JSON.parse(text ?? "{}").hooks ?? {}))
    for (const [place, group] of groups.entries())
      for (const hook of group.hooks ?? [])
        found.push({ event, place, matcher: group.matcher, hook, graces: isGraces(hook.command) });
  return found;
}

// ---- What a hook does, in the shell that the AI would use ----

const bash = ["Git Bash", "C:\\Program Files\\Git\\bin\\bash.exe", (line) => ["-c", line]];
const sh = ["sh", "/bin/sh", (line) => ["-c", line]];
const powershell = ["PowerShell", "powershell.exe", (line) => ["-NoProfile", "-Command", line]];
const prompt = ["Command Prompt", "cmd.exe", (line) => ["/d", "/s", "/c", `"${line}"`]];
const shells = {
  claude: [windows ? bash : sh],
  codex: windows ? [powershell, prompt] : [sh],
};

/** Runs a hook's own command line, and returns what Grace answers. */
function ask(shell, line, project, tool_name, tool_input) {
  const [, program, args] = shell;
  const input = { session_id: "try", cwd: project, hook_event_name: "PreToolUse", tool_name, tool_input, tool_use_id: "t1" };
  const done = spawnSync(program, args(line), {
    cwd: project,
    input: JSON.stringify(input),
    encoding: "utf8",
    timeout: 20_000,
    windowsVerbatimArguments: shell === prompt,
  });
  if (done.status !== 0) return { failed: `exit ${done.status}: ${done.stderr} ${done.error ?? ""}` };
  const answer = done.stdout.trim() && JSON.parse(done.stdout).hookSpecificOutput;
  return { denied: answer?.permissionDecision === "deny", why: answer?.permissionDecisionReason ?? "" };
}

const npm = ["Bash", { command: "npm install left-pad" }];
const edit = (...path) => ["Edit", { file_path: join(...path), old_string: "a", new_string: "b" }];
const fine = ["Bash", { command: "pnpm test" }];

function refuses(ai, settings, project, calls) {
  const own = hooksIn(read(settings)).filter((one) => one.graces && one.event === "PreToolUse");
  const line = own.find((one) => / pre-tool-use$/.test(one.hook.command))?.hook.command;
  check(`${ai} has Grace's block hook for ${relative(home, project)}`, line, read(settings) ?? "no file");
  if (!line) return;
  for (const shell of shells[ai === "Codex" ? "codex" : "claude"])
    for (const [[tool, input], rule] of calls) {
      const { denied, why, failed } = ask(shell, line, project, tool, input);
      const said = failed ?? (denied ? `refused: ${why}` : "let through");
      const what = `${ai}, ${shell[0]}: ${input.command ?? relative(project, input.file_path)}`;
      check(`${what} -> ${said}`, !failed && denied === Boolean(rule) && why.includes(rule ?? ""));
    }
}

// ---- The steps ----

const steps = {
  async make(exe) {
    for (const folder of [graceHome, join(home, ".claude"), codexHome, join(home, "Projects")])
      if (existsSync(folder)) throw new Error(`${folder} is there already, so this isn't a fresh computer.`);
    await live({ exe, env: process.env, home });
    console.log(`Made ${both.map((one) => relative(home, one)).join(" and ")} in ${home}`);
  },

  async remember(exe) {
    const said = await serve({ exe, env: process.env }, ({ get }) => everything(get));
    writeJson(notes, { said, projects: files(join(home, "Projects")) });
    const count = (path) => said[path].length;
    console.log(
      `Grace has ${count("/api/projects")} projects, ${count("/api/sessions")} chats, ${count("/api/changes")} changes and ${count("/api/incidents")} problems.`,
    );
  },

  async same(exe) {
    const before = json(notes);
    await serve({ exe, env: process.env }, async ({ get, scan }) => {
      for (const when of ["right after", "after reading every chat again"]) {
        const gone = lost(before.said, await everything(get));
        check(`nothing that Grace said is lost, ${when}`, gone.length === 0, gone.join("\n"));
        await scan();
      }
    });
    const now = files(join(home, "Projects"));
    const changed = Object.keys({ ...before.projects, ...now }).filter((name) => before.projects[name] !== now[name]);
    check("no file in a project has changed", changed.length === 0, changed.join("\n"));
  },

  async refuses() {
    refuses("Claude Code", claudeHooks(maple), maple, [
      [npm, "Use pnpm, never npm."],
      [edit(maple, "migrations", "001.sql"), "Never edit files in migrations/."],
      [fine],
    ]);
    refuses("Claude Code", claudeHooks(tea), tea, [
      [edit(tea, "old", "menu.md"), "Never edit files in old/."],
      [edit(tea, "menu.md")],
    ]);
    if (!existsSync(codexHooks)) return;
    refuses("Codex", codexHooks, maple, [[npm, "Use pnpm, never npm."], [fine]]);
  },

  async more(exe) {
    // A chat in Codex, so that Grace finds it.
    const sample = readFileSync(join(fixtures, "codex", "direct.jsonl"), "utf8");
    const folder = JSON.stringify(String.raw`c:\Users\Test User\Projects\Maple & Moss`);
    const chat = "rollout-2026-12-20T09-00-00-01a2c000-0000-7000-8000-000000000002.jsonl";
    write(join(codexHome, "sessions", "2026", "12", "20", chat), sample.replaceAll(folder, JSON.stringify(maple)));

    // What other people have there already, and what comes after Grace.
    const theirs = (words) => ({ type: "command", command: `echo ${words}`, timeout: 7 });
    const add = (path, event, group, first) => {
      const settings = json(path);
      settings.hooks ??= {};
      settings.hooks[event] ??= [];
      settings.hooks[event][first ? "unshift" : "push"](group);
      writeJson(path, settings);
    };
    for (const project of both) {
      add(claudeHooks(project), "PreToolUse", { matcher: "Bash", hooks: [theirs("first")] }, true);
      add(claudeHooks(project), "Stop", { hooks: [theirs("stop")] });
    }
    add(codexHooks, "PreToolUse", { matcher: "Bash", hooks: [theirs("first")] });
    writeJson(servers.claude, { numStartups: 3, mcpServers: { tea: { command: "tea", args: ["--hot"] } } });
    write(servers.codex, '# Mine\nmodel = "gpt-5.2-codex"\n\n[mcp_servers.tea]\ncommand = "tea"\n');

    // Safe stop needs a real repository.
    for (const project of both) execFileSync("git", ["init", "--quiet"], { cwd: project });
    await serve({ exe, env: process.env }, async ({ call, get, scan }) => {
      const on = { on: true };
      await call("PUT", "/api/config", { tools: { codex: { enabled: true } } });
      await scan();
      const ids = Object.fromEntries((await get("/api/projects")).map((one) => [one.name, one.id]));
      const m = `/api/projects/${ids["Maple & Moss"]}`;
      await call("POST", `${m}/rules/R1/block`, { on: false });
      await call("POST", `${m}/rules/R1/block`, on);
      for (const id of Object.values(ids)) await call("POST", `/api/projects/${id}/safe-stop`, on);
      for (const tool of ["claude_code", "codex"]) await call("POST", `/api/ask/${tool}`, on);
    });
    for (const project of both) add(claudeHooks(project), "PreToolUse", { matcher: "Edit", hooks: [theirs("last")] });
    for (const event of ["PreToolUse", "SessionStart"]) add(codexHooks, event, { hooks: [theirs("last")] });

    const settings = [...both.map(claudeHooks), codexHooks];
    for (const path of settings) {
      const hooks = hooksIn(read(path));
      const graces = hooks.filter((one) => one.graces).length;
      check(`${relative(home, path)} has ${graces} hooks of Grace's and ${hooks.length - graces} of others`, graces > 3 && hooks.length - graces > 1);
    }
    for (const path of Object.values(servers)) check(`${relative(home, path)} lets the AI ask Grace`, /grace/.test(read(path)));
    writeJson(notes, {
      ...json(notes),
      theirs: Object.fromEntries(settings.map((path) => [path, hooksIn(read(path)).filter((one) => !one.graces)])),
      data: Object.keys(files(graceHome)),
      rules: both.map((project) => read(join(project, ".grace", "keep.toml"))),
    });
  },

  async gone() {
    const before = json(notes);
    for (const [path, theirs] of Object.entries(before.theirs)) {
      const name = relative(home, path);
      const hooks = hooksIn(read(path));
      const graces = hooks.filter((one) => one.graces).map((one) => one.hook.command);
      check(`Grace's hooks are out of ${name}`, graces.length === 0 && !/grace/i.test(read(path) ?? ""), read(path));
      // Codex remembers by its place which hook the person trusts. Claude Code
      // only runs them in their order.
      const codex = path === codexHooks;
      const told = (all) => JSON.stringify(all.map(({ place, ...one }) => (codex ? { place, ...one } : one)));
      const same = told(hooks.filter((one) => !one.graces)) === told(theirs);
      check(`the others' hooks in ${name} are as they were, ${codex ? "in their places" : "in their order"}`, same, read(path));
    }
    const allowed = json(claudeHooks(tea)).permissions?.allow;
    check("the person's own permissions are still there", allowed?.[0] === "Bash(pnpm test)");
    const claude = json(servers.claude);
    check("Claude Code can't ask Grace, and keeps its other server", !claude.mcpServers?.grace && claude.mcpServers?.tea?.args?.[0] === "--hot" && claude.numStartups === 3, read(servers.claude));
    const codex = read(servers.codex) ?? "";
    check("Codex can't ask Grace, and keeps its other server", !/grace/i.test(codex) && codex.includes("# Mine") && codex.includes("[mcp_servers.tea]"), codex);

    const now = files(graceHome);
    // Copies of a program that was still running are cleared away on their own.
    const kept = before.data.filter((name) => !/window-theme|grace\.(new|old)-|\.db-(wal|shm)$/.test(name));
    const missing = kept.filter((name) => !(name in now));
    check(`Grace's data stays in ~/.grace (${Object.keys(now).length} files)`, missing.length === 0 && "grace.db" in now, missing.join("\n"));
    const rules = both.map((project) => read(join(project, ".grace", "keep.toml")));
    check("the rules stay in the projects", rules.every((text, n) => text && text === before.rules[n]));
  },
};

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
  const [step, exe] = process.argv.slice(2);
  if (!steps[step] || (["make", "remember", "same", "more"].includes(step) && !exe)) {
    console.error("usage: made-up.mjs make|remember|same|more GRACE, or refuses|gone");
    process.exit(2);
  }
  if (!process.env.GITHUB_ACTIONS && process.env.GRACE_THROWAWAY !== "yes") {
    console.error(`This writes in ${home}. Only on a computer you throw away: set GRACE_THROWAWAY=yes.`);
    process.exit(2);
  }
  await steps[step](exe);
  process.exit(wrong ? 1 : 0);
}
