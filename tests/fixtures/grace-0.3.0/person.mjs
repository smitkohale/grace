// Someone who used Grace 0.3.0 for a while, in two made-up projects: rules,
// decisions, checks, blocks, a note for new sessions, tasks, a fixed problem and
// an open one. All of it is made through Grace herself.
//
// `make.mjs` makes the tests' fixture with this person, and `scripts/try-app/`
// gives one to the real app.
import { execFileSync, spawn } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const samples = resolve(import.meta.dirname, "../claude_code");
const PORT = 4389;

/** Where the person's two projects are. */
export const projects = (home) => ({
  maple: join(home, "Projects", "Maple & Moss"),
  tea: join(home, "Projects", "Tea Shop"),
});

/** Runs `work` with Grace's local API, as her window has it, and ends her. */
export async function serve({ exe, env }, work) {
  const server = spawn(exe, ["serve", "--port", PORT, "--token", "t"], { env, stdio: "ignore" });
  const ended = new Promise((done) => server.on("exit", done));
  const call = async (method, path, body) => {
    const response = await fetch(`http://127.0.0.1:${PORT}${path}`, {
      method,
      headers: { authorization: "Bearer t", "content-type": "application/json" },
      body: body && JSON.stringify(body),
    });
    const text = await response.text();
    if (!response.ok) throw new Error(`${method} ${path}: ${response.status} ${text}`);
    return text ? JSON.parse(text) : null;
  };
  const get = (path) => call("GET", path);
  const scan = async () => {
    await call("POST", "/api/scan");
    while ((await get("/api/scan")).running) await sleep(50);
  };
  try {
    for (let n = 0; ; n++) {
      try {
        await get("/api/health");
        break;
      } catch (err) {
        if (n > 50) throw err;
        await sleep(100);
      }
    }
    return await work({ call, get, scan });
  } finally {
    server.kill("SIGINT");
    await ended;
  }
}

/** What Grace says about everything the person has. */
export async function everything(get) {
  const said = {};
  for (const path of ["/api/config", "/api/projects", "/api/sessions", "/api/changes", "/api/change-groups", "/api/incidents"])
    said[path] = await get(path);
  for (const one of said["/api/incidents"]) said[`/api/incidents/${one.id}`] = await get(`/api/incidents/${one.id}`);
  for (const one of said["/api/sessions"]) said[`/api/sessions/${one.id}`] = await get(`/api/sessions/${one.id}`);
  const ids = Object.fromEntries(said["/api/projects"].map((one) => [one.name, one.id]));
  for (const id of [ids["Maple & Moss"], ids["Tea Shop"]])
    for (const part of ["rules", "tasks", "brief"]) said[`/api/projects/${id}/${part}`] = await get(`/api/projects/${id}/${part}`);
  return said;
}

/** Makes the person's files in `home`, and uses Grace there. */
export async function live({ exe, env, home }) {
  const { maple, tea } = projects(home);
  const sessions = join(home, ".claude", "projects");
  const write = (path, text) => {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, text);
  };
  write(join(maple, ".git", "HEAD"), "ref: refs/heads/main\n");
  write(
    join(maple, "AGENTS.md"),
    "# Agents\n\n- [R1] Use pnpm, never npm.\n- [R2] Never edit files in migrations/.\n",
  );
  write(join(maple, "CLAUDE.md"), "# Notes\n- Prefer small commits.\n");
  write(join(tea, "AGENTS.md"), "# Tea Shop\n\n- [R1] Write tests first.\n");
  const cli = (...args) => execFileSync(exe, args, { env, encoding: "utf8" });

  /** One of the repo's sample sessions, for this project, ending at `end`. */
  function session(sample, project, folder, id, oldId, end = Date.now()) {
    const text = readFileSync(join(samples, sample), "utf8");
    const stamp = /"timestamp":"([^"]+)"/g;
    const last = Math.max(...[...text.matchAll(stamp)].map(([, at]) => Date.parse(at)));
    const shift = end - last;
    const moved = text
      .replace(stamp, (_, at) => `"timestamp":"${new Date(Date.parse(at) + shift).toISOString()}"`)
      .replaceAll(JSON.stringify(String.raw`C:\Users\Test User\Projects\Maple & Moss`), JSON.stringify(project))
      .replaceAll(oldId, id);
    const path = join(sessions, folder, `${id}.jsonl`);
    write(path, moved);
    return path;
  }
  const line = (path, cwd, id, n, more) =>
    appendFileSync(
      path,
      `${JSON.stringify({ cwd, sessionId: id, uuid: `00000000-0000-4000-8000-${String(n).padStart(12, "0")}`, timestamp: new Date().toISOString(), version: "2.1.330", isSidechain: false, ...more })}\n`,
    );

  const MAPLE = "-Maple-Moss";
  const TEA = "-Tea-Shop";
  const A = "11111111-1111-4111-8111-111111111111";
  const B = "33333333-3333-4333-8333-333333333333";
  const C = "66666666-6666-4666-8666-666666666601";
  const T = "77777777-7777-4777-8777-777777777777";
  session("basic.jsonl", maple, MAPLE, A, A);
  session("delivery.jsonl", maple, MAPLE, B, B);
  const teaChat = join(sessions, TEA, `${T}.jsonl`);
  write(teaChat, "");
  line(teaChat, tea, T, 1, { type: "user", message: { role: "user", content: "Price the teas" }, origin: { kind: "human" } });
  const assistant = (content) => ({ type: "assistant", message: { role: "assistant", model: "claude-opus-5-5", content } });
  const answered = (id, text) => ({ type: "user", message: { role: "user", content: [{ type: "tool_result", tool_use_id: id, content: text, is_error: false }] } });
  line(teaChat, tea, T, 2, assistant([{ type: "tool_use", id: "toolu_t1", name: "TodoWrite", input: { todos: [
    { content: "Read the menu", status: "completed" },
    { content: "Price the teas", status: "in_progress" },
    { content: "Price the cakes", status: "pending" },
  ] } }]));
  line(teaChat, tea, T, 3, answered("toolu_t1", "ok"));
  line(teaChat, tea, T, 4, assistant([{ type: "tool_use", id: "toolu_t2", name: "Edit", input: { file_path: join(tea, "menu.md"), old_string: "a", new_string: "b" } }]));
  line(teaChat, tea, T, 5, answered("toolu_t2", "ok"));

  await serve({ exe, env }, async ({ call, get, scan }) => {
    await call("PUT", "/api/config", { onboarding_done: true, tools: { claude_code: { enabled: true } } });
    await scan();
    const ids = Object.fromEntries((await get("/api/projects")).map((one) => [one.name, one.id]));
    const m = `/api/projects/${ids["Maple & Moss"]}`;
    const s = `/api/projects/${ids["Tea Shop"]}`;

    // Setup, as the window does it.
    await call("POST", `${m}/rules/setup`, { rules: [
      { id: "R1", text: "Use pnpm, never npm.", pinned: true },
      { id: "R2", text: "Never edit files in migrations/.", pinned: true },
    ] });
    await call("POST", `${m}/connect`, { files: ["AGENTS.md", "CLAUDE.md"] });
    await call("POST", `${s}/rules/setup`, { rules: [{ id: "R1", text: "Write tests first." }] });
    await call("POST", `${s}/connect`, { files: ["AGENTS.md"] });
    cli("decide", "--project", maple, "Use PostgreSQL, not MySQL.");
    cli("keep", "sync", "--project", maple, "--yes");

    // Checks, blocks and the brief, in Claude Code's settings.
    await call("PUT", `${m}/rules/R1/check`, { check: { type: "bash_forbid", pattern: "\\bnpm install\\b" } });
    await call("POST", `${m}/rules/R2/block`, { on: true, files: [".gitignore"] });
    await call("POST", `${m}/brief`, { on: true });
    await call("POST", `${s}/rules`, { text: "Never edit files in old/." });
    await call("POST", `${s}/rules/R2/block`, { on: true });
    const off = await call("POST", `${s}/brief`, { on: true });
    await call("POST", `/api/change-groups/${off.group_id}/undo`);

    // Tasks of the person's own: one open, one done and one deleted.
    const task = async (text) => (await call("POST", `${m}/tasks`, { text })).id;
    await task("Call the printer");
    await call("PATCH", `${m}/tasks/${await task("Order labels")}`, { done: true });
    await call("DELETE", `${m}/tasks/${await task("Buy stamps")}`);

    // A rule breaks, gets its fix, and the person flags another turn.
    // Only calls from after the check was turned on are judged.
    session("verdict_ignored.jsonl", maple, MAPLE, C, C, Date.now() + 10_000);
    await scan();
    const broken = (await get("/api/incidents")).find((one) => one.rule_id === "R1");
    await call("POST", `/api/incidents/${broken.id}/fix`, {});
    const last = (await get("/api/sessions")).find((one) => one.session_id === B);
    await call("POST", `/api/sessions/${last.id}/flags`, { turn: 1, rule_id: "R2", note: "It edited the wrong file" });
    // Two files that the person went on with.
    appendFileSync(join(maple, "CLAUDE.md"), "- My own line.\n");
    const settings = join(tea, ".claude", "settings.local.json");
    const mine = JSON.parse(readFileSync(settings, "utf8"));
    mine.permissions = { allow: ["Bash(pnpm test)"] };
    writeFileSync(settings, `${JSON.stringify(mine, null, 2)}\n`);
    await scan();
  });
}
