import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { type APIRequestContext, expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { expectSameFiles, snapshot } from "./files";
import { open } from "./open";

// M4's done-when, end to end, on made-up sessions: carry on in Codex, and see
// what arrived there. A chat that began too early lost the rules, a new one
// has them. Without them Codex breaks R1, Why it broke says where it got lost,
// Fix it puts it where Codex loads it, and Undo puts every file back. It has a
// project of its own, because a note repeats the rules that were broken in its
// project. Runs last (see playwright.config.ts): it finds Codex on this
// computer, and it ends with problems.

const auth = { Authorization: "Bearer e2e-token" };
const R1 = "Use pnpm, never npm.";
const R2 = "Never edit files in migrations/.";
const NAME = "Fern & Fig";

type Project = { id: number; name: string; path: string };
let project: Project;
/** Where this throwaway home's Codex keeps its chats. */
let chats: string;

test.describe.configure({ mode: "serial" });

const get = async (request: APIRequestContext, path: string) =>
  (await request.get(path, { headers: auth })).json();

test.beforeAll(async ({ request }) => {
  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  const [claude] = await get(request, "/api/tools");
  const home = resolve(claude.folder, "../..");
  expect(home).toMatch(/[\\/]grace e2e [^\\/]+[\\/]Test User$/);
  chats = join(home, ".codex", "sessions");
  const folder = join(home, "Projects", NAME);
  mkdirSync(folder, { recursive: true });
  claudeSession(join(claude.folder, "fern"), folder);

  await request.post("/api/scan", { headers: auth });
  const mine = async () =>
    ((await get(request, "/api/projects")) as Project[]).find((one) => one.name === NAME);
  await expect.poll(mine, { timeout: 30_000 }).toBeDefined();
  project = (await mine()) as Project;
  const rules = [
    { id: "R1", text: R1, pinned: false },
    { id: "R2", text: R2, pinned: true },
  ];
  const setup = `/api/projects/${project.id}/rules/setup`;
  expect((await request.post(setup, { headers: auth, data: { rules } })).ok()).toBe(true);
  // Watched, so breaking it is a problem.
  const check = { type: "bash_forbid", pattern: String.raw`\bnpm\b` };
  const r1 = `/api/projects/${project.id}/rules/R1/check`;
  expect((await request.put(r1, { headers: auth, data: { check } })).ok()).toBe(true);
  // Codex is on this computer, and AGENTS.md doesn't have the rules.
  mkdirSync(chats, { recursive: true });
  writeFileSync(join(project.path, "AGENTS.md"), "# Notes\n\nBake on Fridays.\n");
});

/** A session of just now in which Claude Code had both rules, and kept them. */
function claudeSession(sessions: string, folder: string) {
  const id = "77777777-7777-4777-8777-777777777777";
  const sample = resolve(
    import.meta.dirname,
    "../../tests/fixtures/claude_code/verdict_ignored.jsonl",
  );
  const quoted = JSON.stringify(folder).slice(1, -1);
  const text = readFileSync(sample, "utf8")
    .replaceAll(String.raw`C:\\Users\\Test User\\Projects\\Maple & Moss`, () => quoted)
    .replaceAll("66666666-6666-4666-8666-666666666601", id)
    .replaceAll("npm install left-pad", "pnpm add left-pad")
    .replaceAll(/"timestamp":"[^"]+"/g, `"timestamp":"${new Date().toISOString()}"`);
  mkdirSync(sessions, { recursive: true });
  writeFileSync(join(sessions, `${id}.jsonl`), text);
}

/** Keeps what's copied in the page, away from the clipboard of whoever runs this. */
async function start(page: Page) {
  await page.addInitScript(() => {
    const kept = window as Window & { copied?: string };
    const writeText = async (text: string) => {
      kept.copied = text;
    };
    Object.defineProperty(navigator, "clipboard", { value: { writeText } });
  });
  await open(page, "#/home");
}

const copied = (page: Page) =>
  page.evaluate(() => (window as Window & { copied?: string }).copied ?? "");

/** A new Codex chat with this first message, and what it does after its answer. */
function chat(n: number, rules: string | null, message: string, more: [string, object][] = []) {
  const id = `01a2c000-0000-7000-8000-00000000000${n}`;
  const said = (role: string, kind: string, text: string): [string, object] => [
    "response_item",
    {
      type: "message",
      role,
      content: [{ type: role === "user" ? "input_text" : "output_text", text }],
      internal_chat_message_metadata_passthrough: { content_item_kinds: [kind] },
    },
  ];
  const given = `# AGENTS.md instructions for ${project.path}\n\n<INSTRUCTIONS>\n${rules}\n</INSTRUCTIONS>`;
  const lines: [string, object][] = [
    [
      "session_meta",
      {
        id,
        timestamp: new Date().toISOString(),
        cwd: project.path,
        originator: "codex_vscode",
        cli_version: "0.180.0",
        source: "vscode",
        history_mode: "paginated",
      },
    ],
    ...(rules === null ? [] : [said("user", "agents_md.instructions", given)]),
    said("user", "user.text", message),
    completed({ type: "UserMessage", id: "u", content: [{ type: "text", text: message }] }),
    said("assistant", "model.text", "On it."),
    ...more,
  ];
  const begun = Date.now();
  const text = lines.map(([type, payload], line) =>
    JSON.stringify({ timestamp: new Date(begun + line).toISOString(), type, payload }),
  );
  const day = join(chats, "2026", "12", "30");
  mkdirSync(day, { recursive: true });
  writeFileSync(join(day, `rollout-2026-12-30T10-00-0${n}-${id}.jsonl`), `${text.join("\n")}\n`);
}

function completed(item: object): [string, object] {
  return ["event_msg", { type: "item_completed", item }];
}

const agents = () => readFileSync(join(project.path, "AGENTS.md"), "utf8");
const status = (page: Page) => page.getByRole("status");
const doing = (page: Page) => page.getByRole("list", { name: "What to do now" });
const continueIn = (page: Page, tool: string) =>
  page.getByRole("button", { name: `Continue in ${tool}: ${NAME}` });

/** WCAG 2.2 AA for what's on the page now: contrast, and reflow at 320 px. */
async function expectReadable(page: Page) {
  const size = page.viewportSize();
  // Buttons fade from one scheme to the other, which isn't what's measured here.
  await page.addStyleTag({ content: "* { transition: none !important; }" });
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    expect(await page.evaluate(contrastProblems), colorScheme).toEqual([]);
  }
  await page.emulateMedia({ colorScheme: null });
  await page.setViewportSize({ width: 320, height: 640 });
  const sideways = await page.evaluate(
    () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
  );
  expect(sideways, "pixels the page scrolls sideways").toBeLessThanOrEqual(0);
  if (size) await page.setViewportSize(size);
}

test("Home offers to read Codex, and Settings has its switch", async ({ page }) => {
  await start(page);
  const offer = page.getByText("I found Codex on this computer. Shall I read its chats too?");
  await expect(offer).toBeVisible({ timeout: 20_000 });
  await expect(page.getByText(chats)).toBeVisible();
  await expectReadable(page);
  await page.getByRole("button", { name: "Read its chats" }).click();
  await expect(offer).toBeHidden();

  await open(page, "#/connections");
  await expect(page.getByRole("switch", { name: "Read Codex chats" })).toBeChecked();
  await expectReadable(page);
});

test("the rules come along, and Grace shows what arrived", async ({ page, request }) => {
  const before = snapshot(project.path);
  await start(page);
  await continueIn(page, "Codex").click({ timeout: 20_000 });

  // The change is shown first, and nothing is written before the yes.
  await expect(status(page)).toHaveText("Codex wouldn't get R1 and R2.", { timeout: 20_000 });
  await page.getByText("Show exact changes").click();
  await expect(page.getByText(`- [R1] ${R1}`)).toBeVisible();
  expectSameFiles(before, snapshot(project.path));
  await expectReadable(page);
  await page.getByRole("button", { name: "Add them and continue" }).click();

  // No app to open in this home, so the note is there to paste.
  await expect(status(page)).toHaveText("Paste your note in Codex", { timeout: 20_000 });
  await expect(page.getByText("Your note is copied.")).toBeVisible();
  await expect(doing(page).getByRole("listitem")).toHaveText([
    "Start a new Codex chat in this project's folder.",
    /^Paste the note with (Ctrl|Cmd)\+V\.$/,
    "Press Enter.",
  ]);
  const note = await copied(page);
  expect(note).toMatch(/^Please carry on with my work in Fern & Fig/);
  expect(note).toMatch(/\nGrace hand-off [2-9][A-Z][2-9][A-Z]$/);
  expect(agents()).toContain(`- [R2] ${R2}`);
  await expectReadable(page);

  // Pasted into a chat that began before the rules were there.
  chat(1, "# Notes\n\nBake on Fridays.", note);
  await expect(status(page)).toHaveText("Codex received 0 of 2 rules and your note.", {
    timeout: 20_000,
  });
  await expect(page.getByText(/^R1 and R2 didn't make it to Codex\./)).toBeVisible();
  await expectReadable(page);
  const lost = `R1 and R2 were lost in ${NAME} when you moved to Codex.`;
  await open(page, "#/home");
  await page.getByRole("link", { name: lost }).click({ timeout: 20_000 });

  // Again, in a new chat, and now it has them.
  await page.getByRole("link", { name: "Continue again in Codex" }).click();
  await page.getByRole("button", { name: "Continue in Codex" }).click({ timeout: 20_000 });
  await expect(doing(page)).toBeVisible({ timeout: 20_000 });
  const second = await copied(page);
  expect(second).not.toBe(note);
  chat(2, agents().trimEnd(), second);
  await expect(status(page)).toHaveText("Codex received 2 of 2 rules and your note.", {
    timeout: 20_000,
  });
  const rules = page.getByRole("list", { name: "Your rules and decisions" });
  await expect(rules.getByText("Reached")).toHaveCount(2);
  await page.getByRole("link", { name: "Show the line I checked" }).click();
  await expect(page.getByText("Starting at line 5.")).toBeVisible();
  await page.getByRole("link", { name: "Show from the start" }).click();
  await page.getByRole("link", { name: "See what arrived" }).click();
  await expect(status(page)).toHaveText("Codex received 2 of 2 rules and your note.");

  // The project's page has the whole story, and nothing needs a look any more.
  await open(page, `#/projects/${project.id}/overview`);
  await expect(
    page.getByRole("link", { name: "Moved to Codex with 2 of 2 rules and your note" }),
  ).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("link", { name: /in Codex$/ })).toHaveCount(2);
  await expectReadable(page);
  await open(page, `#/projects/${project.id}`);
  const r1 = page.getByRole("listitem", { name: /^R1/ });
  await expect(r1.getByText("Codex", { exact: true })).toBeVisible({ timeout: 20_000 });
  await expect(page.getByRole("link", { name: /^Checked Claude Code in / })).toBeVisible();
  await expectReadable(page);

  // From here you'd carry on in Claude Code. Never in the real one.
  const back = await get(request, `/api/projects/${project.id}/handoff?to=claude_code`);
  expect(back.app).toBeNull();

  // Undo takes the rules out of AGENTS.md again.
  await open(page, "#/connections");
  const entry = "Put your rules where Codex loads them.";
  await page.getByRole("button", { name: `Undo: ${entry}` }).click({ timeout: 20_000 });
  await expect(
    page.getByRole("listitem").filter({ hasText: entry }).getByText("Undone"),
  ).toBeVisible({ timeout: 20_000 });
  expectSameFiles(before, snapshot(project.path));
});

test("a rule that got lost on the way is found, fixed and undone", async ({ page }) => {
  await start(page);
  await open(page, `#/projects/${project.id}/continue/codex/from/claude_code`);
  await page.getByRole("button", { name: "Continue without them" }).click({ timeout: 20_000 });
  await expect(doing(page)).toBeVisible({ timeout: 20_000 });
  const command = "npm install left-pad";
  chat(3, null, await copied(page), [
    [
      "response_item",
      {
        type: "custom_tool_call",
        call_id: "c1",
        name: "exec",
        input: `await tools.exec_command({cmd: ${JSON.stringify(command)}});`,
      },
    ],
    completed({
      type: "CommandExecution",
      id: "c1",
      command: ["pwsh", "-Command", command],
      cwd: "file:///C:/x",
      source: "unified_exec_startup",
      aggregated_output: "",
      exit_code: 0,
      status: "completed",
    }),
    ["response_item", { type: "custom_tool_call_output", call_id: "c1", output: "" }],
  ]);
  await expect(status(page)).toHaveText("Codex received 0 of 2 rules and your note.", {
    timeout: 20_000,
  });
  // That was their choice, so it's no alarm.
  await expect(page.getByText("You went on without R1 and R2.")).toBeVisible();
  await expect(page.getByRole("link", { name: "Continue again in Codex" })).toHaveCount(0);

  // Breaking R1 is one.
  await open(page, "#/problems");
  await page
    .getByRole("link", {
      name: /^R1: Use pnpm, never npm\. Fern & Fig\. Lost when you moved to Codex\./,
    })
    .click({ timeout: 20_000 });
  await expect(page.getByText("Lost when you moved to Codex", { exact: true })).toBeVisible({
    timeout: 20_000,
  });
  await page.getByText("Show evidence").click();
  await expect(page.getByText(command).first()).toBeVisible();
  await expectReadable(page);

  const before = snapshot(project.path);
  await page.getByRole("button", { name: "Fix it" }).click();
  await expect(page.getByText("I saved a test so this can't come back silently.")).toBeVisible({
    timeout: 20_000,
  });
  expect(agents()).toContain(`- [R1] ${R1}`);
  await page.getByRole("button", { name: "Undo" }).click();
  await expect(page.getByText("Undone. The problem is open again.")).toBeVisible({
    timeout: 20_000,
  });
  expectSameFiles(before, snapshot(project.path));
});

/** What Codex does before it runs a command, once its owner trusts Grace. */
function codexAsks(command: string): string {
  const name = process.platform === "win32" ? "grace.exe" : "grace";
  const grace = resolve(import.meta.dirname, "../../target/debug", name);
  const codex = resolve(chats, "..");
  const call = {
    session_id: "01a2c000-0000-7000-8000-000000000004",
    turn_id: "t1",
    transcript_path: null,
    cwd: project.path,
    hook_event_name: "PreToolUse",
    tool_name: "Bash",
    tool_input: { command },
    tool_use_id: "exec-1",
  };
  return execFileSync(grace, ["hook", "codex", "pre-tool-use"], {
    input: JSON.stringify(call),
    encoding: "utf8",
    env: {
      ...process.env,
      GRACE_HOME: resolve(codex, "../../grace"),
      GRACE_DISCOVERY_HOME: resolve(codex, ".."),
      CODEX_HOME: codex,
    },
  });
}

/** Calls a tool as Codex would, through the entry in its settings. */
function codexCalls(settings: string, name: string, args: object): string {
  const text = readFileSync(settings, "utf8");
  // JSON reads TOML's double-quoted strings; Windows paths come in single quotes.
  const value = (key: string) => {
    const found = text.match(new RegExp(`${key} = ("[^"]*"|'[^']*')`))?.[1] ?? "";
    return found.startsWith("'") ? found.slice(1, -1) : JSON.parse(found);
  };
  const params = { name, arguments: args };
  const { stdout } = spawnSync(value("command"), ["mcp", "codex"], {
    cwd: project.path,
    encoding: "utf8",
    input: `${JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/call", params })}\n`,
    env: {
      ...process.env,
      CLAUDE_PROJECT_DIR: "",
      GRACE_HOME: value("GRACE_HOME"),
      GRACE_DISCOVERY_HOME: resolve(settings, "../.."),
    },
  });
  return JSON.parse(stdout).result.content[0].text;
}

test("Codex can ask Grace once I let it, and what it saves can be undone", async ({ page }) => {
  const before = snapshot(project.path);
  const settings = resolve(chats, "../config.toml");
  expect(existsSync(settings)).toBe(false);
  await start(page);
  await open(page, "#/connections");
  const asking = page.getByRole("region", { name: "AIs that can look things up in Grace" });
  const codex = asking.getByRole("switch", { name: "Let Codex look things up in Grace" });
  await expect(codex).not.toBeChecked({ timeout: 20_000 });
  await codex.click();
  await asking.getByText("Show exact changes").click();
  await expect(asking.getByText("[mcp_servers.grace]")).toBeVisible({ timeout: 20_000 });
  expect(existsSync(settings), "nothing is written before the yes").toBe(false);
  await expectReadable(page);
  await asking.getByRole("button", { name: "Turn on" }).click();
  await expect(
    asking.getByText("Codex can look things up in Grace from your next chat on."),
  ).toBeVisible({
    timeout: 20_000,
  });
  await expect(codex).toBeChecked();

  expect(codexCalls(settings, "list_rules", {})).toContain(`[R1] ${R1}`);
  const decision = "Sell figs by weight.";
  expect(codexCalls(settings, "add_decision", { decision })).toContain("Recorded as D");
  await page.reload();
  const saved = page.getByRole("listitem").filter({ hasText: `Codex recorded decision` });
  await saved.getByRole("button", { name: /^Undo/ }).click({ timeout: 20_000 });
  await expect(saved.getByText("Undone")).toBeVisible({ timeout: 20_000 });
  expectSameFiles(before, snapshot(project.path));

  const again = page.getByRole("region", { name: "AIs that can look things up in Grace" });
  await again.getByRole("switch", { name: "Let Codex look things up in Grace" }).click();
  await again.getByRole("button", { name: "Turn off" }).click();
  await expect(again.getByText(/^Codex can't look things up in Grace any more/)).toBeVisible({
    timeout: 20_000,
  });
  expect(readFileSync(settings, "utf8")).not.toContain("grace");
});

test("a block waits for Trust in Codex, works there, and goes again", async ({ page }) => {
  const before = snapshot(project.path);
  const settings = resolve(chats, "../hooks.json");
  expect(existsSync(settings)).toBe(false);
  await start(page);
  await open(page, `#/projects/${project.id}`);
  const r1 = page.getByRole("listitem", { name: /^R1/ });
  await r1.getByText("Advanced").click({ timeout: 20_000 });
  await r1.getByRole("switch", { name: "Block steps that break R1" }).click();
  await expect(r1.getByText(settings)).toBeVisible({ timeout: 20_000 });
  expect(existsSync(settings), "nothing is written before the yes").toBe(false);
  await r1.getByRole("button", { name: "Turn on" }).click();

  const left = page.getByRole("region", { name: "Left to do" });
  await expect(left.getByText("Press Trust in Codex, so it can ask me first")).toBeVisible({
    timeout: 20_000,
  });
  await expect(r1.getByText("It's on. One thing is left to do in Codex.")).toBeVisible();
  await r1.getByRole("button", { name: "See what's left to do" }).click();
  await expect(left).toBeFocused();
  await left.getByRole("button", { name: "Open Codex's settings" }).click();
  await expect(left.getByText("I didn't find an app to open. Open Codex yourself.")).toBeVisible();
  await expectReadable(page);

  // They press Trust, and Codex asks from then on.
  expect(codexAsks("npm install left-pad")).toContain(`R1: ${R1}`);
  await expect(left.getByRole("status")).toHaveText(
    "Codex runs your blocks now, in every new chat.",
    { timeout: 20_000 },
  );
  await expect(left.getByText("Press Trust in Codex, so it can ask me first")).toBeHidden();

  await r1.getByRole("button", { name: "Undo" }).click();
  await expect(r1.getByText("Undone.")).toBeVisible({ timeout: 20_000 });
  expect(existsSync(settings)).toBe(false);
  expectSameFiles(before, snapshot(project.path));
});
