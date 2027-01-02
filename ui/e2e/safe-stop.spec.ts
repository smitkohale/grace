import { type ChildProcess, execFileSync, spawn, spawnSync } from "node:child_process";
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { type APIRequestContext, expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// Save points, end to end, in a throwaway repository: an AI's risky command
// through the real hook, going back and undoing it in the app, an AI's request
// through the real MCP server, and a restore that was cut off. It has a server
// of its own, since the others' has no git on its path.

const port = 4331;
const auth = { Authorization: "Bearer e2e-token" };
const repo = resolve(import.meta.dirname, "../..");
const exe = join(repo, "target", "debug", process.platform === "win32" ? "grace.exe" : "grace");
const root = mkdtempSync(join(tmpdir(), "grace safe stop "));
const home = join(root, "Test User");
const project = join(home, "Projects", "Maple & Moss");
const env = {
  ...process.env,
  GRACE_HOME: join(root, "grace"),
  GRACE_DISCOVERY_HOME: home,
  CLAUDE_CONFIG_DIR: join(home, ".claude"),
  CLAUDE_PROJECT_DIR: project,
  CODEX_HOME: join(home, ".codex"),
  LOCALAPPDATA: join(root, "local"),
  GRACE_OLLAMA_ADDR: "127.0.0.1:9",
};
const shots = process.env.SAFE_STOP_SHOTS;

const write = (name: string, text: string) => writeFileSync(join(project, name), text);
const read = (name: string) => readFileSync(join(project, name), "utf8");
const has = (name: string) => existsSync(join(project, name));
const git = (...args: string[]) =>
  execFileSync(
    "git",
    ["-c", "user.name=Sam", "-c", "user.email=sam@example.com", "-C", project, ...args],
    { encoding: "utf8" },
  );

let server: ChildProcess;
let id = 0;
const tab = () => `#/projects/${id}/safe-stop`;

test.use({ baseURL: `http://127.0.0.1:${port}` });
test.describe.configure({ mode: "serial" });

/** What Claude Code does before it runs a command, with Grace's own hook. */
function beforeCommand(command: string) {
  const input = {
    session_id: "s1",
    cwd: project,
    hook_event_name: "PreToolUse",
    tool_name: "Bash",
    tool_input: { command },
    tool_use_id: "t1",
  };
  const ran = spawnSync(exe, ["safe-stop-for", "claude-code", "pre-tool-use"], {
    env,
    input: JSON.stringify(input),
    encoding: "utf8",
  });
  expect([ran.status, ran.stdout]).toEqual([0, ""]);
}

/** The AI calls Grace's tool, as it does over MCP. */
function askForSafeStop(why: string) {
  const call = {
    jsonrpc: "2.0",
    id: 1,
    method: "tools/call",
    params: { name: "safe_stop", arguments: { what_happened: why } },
  };
  const ran = spawnSync(exe, ["mcp", "claude-code"], {
    env,
    input: `${JSON.stringify(call)}\n`,
    encoding: "utf8",
  });
  expect(ran.stdout).toContain("only the person can go back");
}

async function shot(page: Page, name: string) {
  if (shots) await page.screenshot({ path: join(shots, `${name}.png`), fullPage: true });
}

/** The same checks as accessibility.spec.ts has for the other screens. */
async function looksRight(page: Page, name: string) {
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    expect(await page.evaluate(contrastProblems), `${name}, ${colorScheme}`).toEqual([]);
    await shot(page, `${name}-${colorScheme}`);
  }
  await page.emulateMedia({ colorScheme: "light" });
  const size = page.viewportSize();
  for (const width of [480, 320]) {
    await page.setViewportSize({ width, height: 640 });
    const over = () =>
      page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
    await expect.poll(over, `${name} at ${width} px scrolls sideways`).toBeLessThanOrEqual(0);
    await shot(page, `${name}-${width}`);
  }
  if (size) await page.setViewportSize(size);
}

const post = async (request: APIRequestContext, path: string, data: unknown) => {
  const response = await request.post(`/api/projects/${id}${path}`, { headers: auth, data });
  expect(response.ok(), await response.text()).toBe(true);
};

test.beforeAll(async ({ playwright }) => {
  const chats = join(home, ".claude", "projects", "maple");
  for (const folder of [project, chats, join(home, ".codex")])
    mkdirSync(folder, { recursive: true });
  git("init", "-q", "-b", "main");
  write("menu.txt", "tea\n");
  write("prices.txt", "3\n");
  write(".gitignore", ".env\n");
  write("AGENTS.md", "# Agents\n");
  git("add", "-A");
  git("commit", "-q", "-m", "Start");
  write(".env", "stays\n");
  const line = {
    type: "user",
    sessionId: "s1",
    cwd: project,
    uuid: "u1",
    timestamp: new Date().toISOString(),
    message: { role: "user", content: "Make the tea menu printable" },
  };
  writeFileSync(join(chats, "s1.jsonl"), `${JSON.stringify(line)}\n`);
  server = spawn(exe, ["serve", "--port", String(port), "--token", "e2e-token"], {
    env,
    stdio: "ignore",
  });
  const request = await playwright.request.newContext({ baseURL: `http://127.0.0.1:${port}` });
  const get = async (path: string) => {
    const response = await request.get(path, { headers: auth }).catch(() => null);
    return response?.ok() ? await response.json() : null;
  };
  await expect.poll(() => get("/api/health"), { timeout: 30_000 }).not.toBeNull();
  await request.post("/api/scan", { headers: auth });
  const projects = async () => ((await get("/api/projects")) ?? []) as { id: number }[];
  await expect.poll(async () => (await projects()).length, { timeout: 30_000 }).toBe(1);
  id = (await projects())[0]?.id ?? 0;
  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  await request.dispose();
});

test.afterAll(async () => {
  const ended = new Promise((done) => server.once("exit", done));
  server.kill();
  await ended;
  rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
});

test("the switch shows its change first, works by keyboard, and has Undo", async ({ page }) => {
  await open(page, `#/projects/${id}`);
  const tabs = page.getByRole("navigation", { name: "Project" });
  await tabs.getByRole("link", { name: "Save points" }).click();
  await expect(page).toHaveTitle("Maple & Moss: Save points · Grace");
  const on = page.getByRole("switch", { name: "Keep a way back, with save points" });
  await expect(on).not.toBeChecked();
  await looksRight(page, "off");
  await on.focus();
  await page.keyboard.press("Space");
  await expect(page.getByText(/^Let Grace make save points in Claude Code/)).toBeVisible();
  expect(has(".claude/settings.local.json")).toBe(false);
  await looksRight(page, "switch-preview");

  await page.getByRole("button", { name: "Turn on" }).focus();
  await page.keyboard.press("Enter");
  await expect(page.getByText("Done. I made the first save point.")).toBeVisible();
  expect(read(".claude/settings.local.json")).toContain("safe-stop-for");
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(on).not.toBeChecked();
  expect(has(".claude/settings.local.json")).toBe(false);

  await on.click();
  await page.getByRole("button", { name: "Turn on" }).click();
  await expect(page.getByText("Done. I made the first save point.")).toBeVisible();
});

test("going back brings the files back, and Undo takes that back", async ({ page }) => {
  // The person's own work, never committed, then the AI's command.
  write("menu.txt", "tea\nonly copy\n");
  write("notes.txt", "only copy too\n");
  beforeCommand("rm -rf notes.txt prices.txt");
  for (const name of ["notes.txt", "prices.txt"]) rmSync(join(project, name));
  write("menu.txt", "broken\n");
  write("extra.txt", "the AI's\n");

  await open(page, tab());
  await page.getByRole("link", { name: /^See what would change: Before a risky command/ }).click();
  await expect(page).toHaveTitle("Go back: Maple & Moss · Grace");
  await expect(page.getByText("4 files would change.")).toBeVisible();
  await expect(page.getByText("2 files come back")).toBeVisible();
  await looksRight(page, "back");

  // An edit in between: nothing happens until the person saw it too.
  write("extra.txt", "the AI's, and more\n");
  write("late.txt", "new\n");
  await page.getByRole("button", { name: "Go back" }).click();
  await expect(page.getByRole("alert")).toContainText("so I changed nothing");
  await expect(page.getByText("5 files would change.")).toBeVisible();
  expect(read("menu.txt")).toBe("broken\n");

  await page.getByRole("button", { name: "Go back" }).focus();
  await page.keyboard.press("Enter");
  const done = page.getByRole("heading", { name: "Done. Your files are as they were then." });
  await expect(done).toBeFocused();
  expect(read("menu.txt")).toBe("tea\nonly copy\n");
  expect(read("notes.txt")).toBe("only copy too\n");
  expect(read("prices.txt")).toBe("3\n");
  expect([has("extra.txt"), has("late.txt"), read(".env")]).toEqual([false, false, "stays\n"]);
  await looksRight(page, "done");

  await page.getByRole("link", { name: "Undo" }).click();
  await expect(page.getByRole("heading", { name: "Undo going back?" })).toBeVisible();
  await page.getByRole("button", { name: "Undo going back" }).click();
  await expect(page.getByRole("heading", { name: /^Undone\./ })).toBeVisible();
  expect(read("menu.txt")).toBe("broken\n");
  expect(read("late.txt")).toBe("new\n");
  expect([has("notes.txt"), has("prices.txt")]).toEqual([false, false]);
});

test("rules that going back took out of AGENTS.md can be written again", async ({
  page,
  request,
}) => {
  await open(page, tab());
  await page.getByRole("button", { name: "Make a save point now" }).click();
  await expect(page.getByText(/^(Done\. Your files are kept|Your files haven't)/)).toBeVisible();
  const rule = { id: "R1", text: "Use pnpm, never npm.", pinned: false };
  await post(request, "/rules/setup", { rules: [rule] });
  await post(request, "/connect", { files: ["AGENTS.md"] });
  expect(read("AGENTS.md")).toContain("Use pnpm");

  await page.reload();
  await page
    .getByRole("link", { name: /^See what would change/ })
    .first()
    .click();
  await page.getByRole("button", { name: "Go back" }).click();
  await expect(
    page.getByText(
      "Your AIs' instructions file (AGENTS.md) doesn't have your latest rules any more",
    ),
  ).toBeVisible();
  expect(read("AGENTS.md")).toBe("# Agents\n");
  await looksRight(page, "agents");
  await page.getByRole("button", { name: "Write them again" }).click();
  await expect(page.getByText("Done. Your AIs get your latest rules again.")).toBeVisible();
  expect(read("AGENTS.md")).toContain("Use pnpm");
});

test("an AI's request shows on Home until the person looks at it", async ({ page }) => {
  askForSafeStop("The tests fail since my change, and I can't find out why.");
  await open(page, "#/home");
  await page
    .getByRole("link", { name: "In Maple & Moss, Claude Code asks you to step in." })
    .click();
  await expect(page.getByText(/^Claude Code says: “The tests fail since my change/)).toBeVisible();
  await expect(
    page.getByRole("link", { name: "Look at the save point from before" }),
  ).toBeVisible();
  await looksRight(page, "asked");
  await page.getByRole("button", { name: "I don't need it" }).click();
  await expect(page.getByText("Claude Code asks you to step in")).toHaveCount(0);
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Home" }).click();
  await expect(page.getByText("Where you left off")).toBeVisible();
  await expect(page.getByRole("link", { name: /asks you to step in/ })).toHaveCount(0);
});

test("files from a restore that was cut off come back", async ({ page }) => {
  // What a power cut leaves: the file is only in Grace's folder.
  write("menu.txt", "mine\n");
  const refs = () =>
    git("for-each-ref", "--format=%(refname)", "refs/grace/checkpoints").trim().split("\n");
  await open(page, tab());
  await page.getByRole("button", { name: "Make a save point now" }).click();
  await expect(page.getByText(/^Done\. Your files are kept/)).toBeVisible();
  const newest = refs()
    .map((ref) => ref.split("/").pop() ?? "")
    .sort()
    .pop();
  const work = join(project, ".git", "grace", "going-back");
  mkdirSync(join(work, "before"), { recursive: true });
  writeFileSync(join(work, "undo"), newest ?? "");
  renameSync(join(project, "menu.txt"), join(work, "before", "0"));

  await page.reload();
  await expect(page.getByRole("heading", { name: "Going back stopped partway" })).toBeVisible();
  await looksRight(page, "cut-off");
  await page.getByRole("link", { name: "Bring them back" }).click();
  await expect(page.getByText("1 file comes back")).toBeVisible();
  await page.getByRole("button", { name: "Go back" }).click();
  await expect(page.getByRole("heading", { name: /^Done\./ })).toBeVisible();
  expect(read("menu.txt")).toBe("mine\n");
  await page.getByRole("link", { name: "To your save points" }).click();
  await expect(page.getByRole("heading", { name: "Your save points", exact: true })).toBeVisible();
  await expect(page.getByText("Going back stopped partway")).toHaveCount(0);
});

test("a command that got no save point is named, and a folder without git too", async ({
  page,
}) => {
  const hidden = join(root, "hidden git");
  renameSync(join(project, ".git"), hidden);
  beforeCommand("rm menu.txt");
  await open(page, tab());
  await expect(page.getByText("I can't make save points in this folder")).toBeVisible();
  await looksRight(page, "no-git");
  renameSync(hidden, join(project, ".git"));
  await page.reload();
  await page.getByText("When and why").click();
  await expect(page.getByText("Before a command in Claude Code")).toBeVisible();
  await looksRight(page, "missed");
  // What was run isn't written down anywhere.
  for (const name of readdirSync(join(root, "grace", "safe-stop")))
    expect(readFileSync(join(root, "grace", "safe-stop", name), "utf8")).not.toContain("rm menu");
});
