import { createServer, type Server } from "node:http";
import { expect, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// M5's done-when, end to end, with a stand-in for Ollama: ask, open a source,
// add a task, undo it, see exactly what would go to a cloud, and get a
// suggestion with both parts. No AI is involved, and nothing leaves this
// computer. Runs last (see playwright.config.ts).

const auth = { Authorization: "Bearer e2e-token" };
const LOCAL = "small:2b (on this computer)";
const CLOUD = "Ollama: big:cloud (cloud)";

/** What was sent to the stand-in, in full. */
const sent: string[] = [];
let ollama: Server;

const line = (value: unknown) => `${JSON.stringify(value)}\n`;

function answer(body: string): string {
  const { model } = JSON.parse(body);
  const remote = model === "big:cloud" ? { remote_host: "https://ollama.com:443" } : {};
  const tools = body.includes('"add_task"');
  const message = tools
    ? { tool_calls: [{ function: { name: "add_task", arguments: { text: "Order the tiles" } } }] }
    : { content: "It was the sprite sheet [1]." };
  return (
    line({ ...remote, message: { role: "assistant", ...message }, done: false }) +
    line({ message: { content: "" }, done: true, done_reason: "stop" })
  );
}

test.describe.configure({ mode: "serial" });

test.beforeAll(async ({ request }) => {
  ollama = createServer((asked, reply) => {
    let body = "";
    asked.on("data", (part) => {
      body += part;
    });
    asked.on("end", () => {
      const cloud = body.includes("big:cloud");
      if (asked.url === "/api/tags") {
        const models = [
          { name: "small:2b", size: 2_700_000_000 },
          { name: "big:cloud", size: 300, remote_host: "https://ollama.com:443" },
        ];
        reply.end(JSON.stringify({ models }));
      } else if (asked.url === "/api/show") {
        const remote = cloud ? { remote_host: "https://ollama.com:443" } : {};
        reply.end(JSON.stringify({ capabilities: ["completion", "tools"], ...remote }));
      } else if (asked.url === "/api/chat") {
        sent.push(body);
        reply.end(answer(body));
      } else {
        reply.end("Ollama is running");
      }
    });
  });
  await new Promise<void>((ready) => ollama.listen(4330, "127.0.0.1", ready));
  await request.put("/api/config", { headers: auth, data: { onboarding_done: true } });
  await request.delete("/api/chat", { headers: auth });
});

test.afterAll(async ({ request }) => {
  await request.delete("/api/ai/ollama", { headers: auth });
  await new Promise((closed) => ollama.close(closed));
});

const drawer = (page: Page) => page.getByRole("complementary", { name: "Ask Grace" });

async function ask(page: Page, question: string) {
  const field = drawer(page).getByRole("textbox", { name: "Your question" });
  await field.fill(question);
  await field.press("Enter");
}

async function noContrastProblems(page: Page) {
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    expect(await page.evaluate(contrastProblems), colorScheme).toEqual([]);
  }
}

test("without an AI, Grace shows what she finds", async ({ page }) => {
  await open(page, "#/home");
  await expect(page.getByRole("button", { name: "Ask Grace" })).toBeVisible();
  await page.keyboard.press("Control+K");
  await expect(drawer(page).getByRole("textbox", { name: "Your question" })).toBeFocused();
  await ask(page, "What about the sprite sheet?");
  await expect(drawer(page).getByRole("heading", { name: "What I found" })).toBeVisible();
  await drawer(page).getByRole("link", { name: "Open: Source 1" }).click();
  await expect(page).toHaveURL(/#\/(sessions\/\d+|projects\/\d+)/);
  // She stays open beside the source.
  await expect(drawer(page).getByRole("heading", { name: "What I found" })).toBeVisible();
  await page.keyboard.press("Escape");
  await drawer(page)
    .getByRole("textbox")
    .press("Escape")
    .catch(() => {});
  await expect(drawer(page)).toBeHidden();
  expect(sent).toEqual([]);
});

test("an AI on this computer answers with its source", async ({ page }) => {
  await open(page, "#/home");
  await page.getByRole("button", { name: "Ask Grace" }).click();
  await drawer(page).getByRole("combobox", { name: "Who answers" }).selectOption(LOCAL);
  await ask(page, "What broke in the sprite sheet?");
  await expect(drawer(page).getByText("It was the sprite sheet [1].")).toBeVisible();
  await expect(drawer(page).getByText("Model opinion")).toBeVisible();
  await expect(drawer(page).getByRole("link", { name: "Source 1", exact: true })).toBeVisible();
  expect(sent).toHaveLength(1);
  await noContrastProblems(page);
});

test("a task it proposes is added only when pressed, and can be undone", async ({
  page,
  request,
}) => {
  const projects = await (await request.get("/api/projects", { headers: auth })).json();
  const { id } = projects.find((one: { name: string }) => one.name === "Maple & Moss");
  const yours = async () => {
    const list = await (await request.get(`/api/projects/${id}/tasks`, { headers: auth })).json();
    return list.yours.map((task: { text: string }) => task.text);
  };
  await open(page, `#/projects/${id}/tasks`);
  await page.getByRole("button", { name: "Ask Grace" }).click();
  await ask(page, "What should my next task be? Suggest one to add.");
  const add = drawer(page).getByRole("button", { name: /^Add a task to Maple & Moss: / });
  await expect(add).toBeVisible();
  expect(await yours()).not.toContain("Order the tiles");
  await add.click();
  await expect(page.getByRole("checkbox", { name: "Order the tiles" })).toBeVisible();
  await drawer(page).getByRole("button", { name: "Undo" }).click();
  await expect(page.getByRole("checkbox", { name: "Order the tiles" })).toBeHidden();
  expect(await yours()).not.toContain("Order the tiles");
});

test("a cloud gets exactly what was shown, and only after a yes", async ({ page }) => {
  await open(page, "#/home");
  await page.getByRole("button", { name: "Ask Grace" }).click();
  await drawer(page).getByRole("combobox", { name: "Who answers" }).selectOption(CLOUD);
  const before = sent.length;
  await ask(page, "Who asked about the sprite sheet, me@example.com?");
  await expect(
    drawer(page).getByRole("heading", { name: /^Going to .+ \(cloud\)$/ }),
  ).toBeVisible();
  await drawer(page).getByText("See it all").click();
  const shown = await drawer(page).getByRole("textbox", { name: "See it all" }).inputValue();
  expect(shown).not.toContain("me@example.com");
  expect(sent).toHaveLength(before);
  await noContrastProblems(page);
  await drawer(page).getByRole("button", { name: "Send" }).click();
  // The earlier question has the same answer.
  await expect(drawer(page).getByText("It was the sprite sheet [1].")).toHaveCount(2);
  expect(sent).toHaveLength(before + 1);
  expect(sent.at(-1) === shown, "what was sent is what was shown").toBe(true);
});

test("the drawer fits a small window", async ({ page }) => {
  await open(page, "#/home");
  await page.getByRole("button", { name: "Ask Grace" }).click();
  for (const width of [480, 320]) {
    await page.setViewportSize({ width, height: 640 });
    await expect(drawer(page).getByRole("button", { name: "Ask", exact: true })).toBeInViewport();
    const over = await page.evaluate(
      () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
    );
    expect(over, `${width}`).toBeLessThanOrEqual(0);
  }
});

test("suggests an AI with the facts and your own numbers", async ({ page }) => {
  await open(page, "#/suggest");
  await page.getByLabel("What do you want to do?").fill("Fix a bug in my shop's website");
  await page.keyboard.press("Enter");
  const cards = page.getByRole("region", { name: "Suggestions" }).getByRole("listitem");
  await expect(cards.first()).toBeVisible({ timeout: 20_000 });
  for (const card of await cards.all()) {
    await expect(card.getByRole("heading", { name: "Why" })).toBeVisible();
    await expect(card.getByRole("heading", { name: "From your projects" })).toBeVisible();
    await expect(card.getByText(/^Last checked \d{4}-/)).toBeVisible();
  }
});
