// Starts `grace serve` for end-to-end tests, against a throwaway home folder
// (with a space in its name) holding two synthetic Claude Code sessions for a
// real project folder, Maple & Moss: "Fix the sprite sheet", and "Wire up the
// build", where rule R2 is lost at a compaction. The project has an AGENTS.md
// with R1 and R2 and a CLAUDE.md, so setup steps 3–4 have something to show.
// Needs `cargo build -p grace-cli` and `pnpm build` first.
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const port = process.argv[2] ?? "4329";
const repo = resolve(import.meta.dirname, "../..");
const root = mkdtempSync(join(tmpdir(), "grace e2e "));
const home = join(root, "Test User");
const project = join(home, "Projects", "Maple & Moss");
const sessions = join(home, ".claude", "projects", "C--Users-Test-User-Projects-Maple---Moss");
for (const folder of [project, sessions, join(root, "empty")])
  mkdirSync(folder, { recursive: true });

writeFileSync(
  join(project, "AGENTS.md"),
  "# Agents\n\n- [R1] Use pnpm, never npm.\n- [R2] Never edit files in migrations/.\n",
);
writeFileSync(join(project, "CLAUDE.md"), "# Notes\n- Prefer small commits.\n");

// The fixtures name a Windows project folder; point them at the real one.
const fixtureCwd = JSON.stringify(String.raw`C:\Users\Test User\Projects\Maple & Moss`);
// How long ago each session was last active: Home shows only recent projects,
// and says what needs a look today.
const DAY_MS = 86_400_000;
const sessionFiles = [
  ["basic.jsonl", "11111111-1111-4111-8111-111111111111.jsonl", DAY_MS],
  ["delivery.jsonl", "33333333-3333-4333-8333-333333333333.jsonl", 0],
];
for (const [fixture, name, ago] of sessionFiles) {
  const text = readFileSync(join(repo, "tests", "fixtures", "claude_code", fixture), "utf8");
  writeFileSync(
    join(sessions, name),
    lastActive(text, Date.now() - ago).replaceAll(fixtureCwd, JSON.stringify(project)),
  );
}

/** Moves a transcript's times, as one block, so that its last line is at `end`. */
function lastActive(text, end) {
  const stamp = /"timestamp":"([^"]+)"/g;
  const last = Math.max(...[...text.matchAll(stamp)].map(([, at]) => Date.parse(at)));
  return text.replace(
    stamp,
    (_, at) => `"timestamp":"${new Date(Date.parse(at) + end - last).toISOString()}"`,
  );
}

const exe = join(repo, "target", "debug", process.platform === "win32" ? "grace.exe" : "grace");
const child = spawn(exe, ["serve", "--port", port, "--token", "e2e-token"], {
  stdio: "inherit",
  env: {
    ...process.env,
    PATH: join(root, "empty"),
    GRACE_HOME: join(root, "grace"),
    GRACE_DISCOVERY_HOME: home,
    CLAUDE_CONFIG_DIR: join(home, ".claude"),
    CODEX_HOME: join(home, ".codex"),
    LOCALAPPDATA: join(root, "local"),
    // Nothing listens here until ask.spec.ts starts its stand-in.
    GRACE_OLLAMA_ADDR: "127.0.0.1:4330",
  },
});

for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => {
    child.kill();
    process.exit(0);
  });
}
child.on("exit", (code) => process.exit(code ?? 0));
