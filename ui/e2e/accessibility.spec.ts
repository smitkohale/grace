import { expect, type Locator, type Page, test } from "@playwright/test";
import { contrastProblems } from "./contrast";
import { open } from "./open";

// WCAG 2.2 AA checks for every screen (AGENTS.md R5, DESIGN.md §1).
// Keyboard-only use of the first run is covered in onboarding.spec.ts.

const auth = { Authorization: "Bearer e2e-token" };
const spriteSheet = (page: Page) => page.getByRole("link", { name: /Fix the sprite sheet/ });
// The Maple & Moss project's ID, found once the fixture chats are scanned,
// and a move to Codex from it.
let project = 0;
let mark = "";

const screens: {
  name: string;
  go: (page: Page) => Promise<void>;
  ready: (page: Page) => Locator;
}[] = [
  {
    name: "Hello",
    go: (page) => open(page, "#/welcome"),
    ready: (page) => page.getByRole("heading", { name: "Hi, I'm Grace." }),
  },
  {
    name: "Find your tools",
    go: (page) => open(page, "#/welcome/tools"),
    ready: (page) => page.getByRole("switch", { name: "Read Claude Code chats" }),
  },
  {
    // With a card, a task in progress and a lost rule to look at.
    name: "Home",
    go: (page) => open(page, "#/home"),
    ready: (page) => page.getByText("1 thing needs a look."),
  },
  {
    name: "Chats",
    go: (page) => open(page, "#/sessions"),
    ready: (page) => page.getByText("summarised once"),
  },
  {
    name: "Chat",
    go: async (page) => {
      await open(page, "#/sessions");
      await spriteSheet(page).click({ timeout: 20_000 });
    },
    ready: (page) => page.getByRole("heading", { name: "When the chat changed" }),
  },
  {
    name: "Chat at a line",
    go: async (page) => {
      await open(page, "#/sessions");
      await spriteSheet(page).click({ timeout: 20_000 });
      await page.waitForURL(/#\/sessions\/\d+$/);
      await page.evaluate(() => {
        location.hash += "/line/10";
      });
    },
    ready: (page) => page.getByText("Starting at line 10."),
  },
  {
    name: "Your rules",
    go: (page) => open(page, "#/welcome/rules"),
    ready: (page) => page.getByText("This project already has 2 rules."),
  },
  {
    name: "Give your AIs your rules",
    go: (page) => open(page, `#/welcome/connect/${project}`),
    ready: (page) => page.getByText("Add a rules block with 2 rules to AGENTS.md"),
  },
  {
    name: "Projects",
    go: (page) => open(page, "#/projects"),
    ready: (page) => page.getByRole("link", { name: /Maple & Moss/ }),
  },
  {
    name: "Project",
    go: (page) => open(page, `#/projects/${project}`),
    ready: (page) => page.getByText("Lost", { exact: true }),
  },
  {
    name: "Overview",
    go: (page) => open(page, `#/projects/${project}/overview`),
    ready: (page) => page.getByRole("link", { name: "Chat summarised" }),
  },
  {
    name: "Tasks",
    go: (page) => open(page, `#/projects/${project}/tasks`),
    ready: (page) => page.getByRole("checkbox", { name: "Call the café" }),
  },
  {
    name: "Continue in Codex",
    go: (page) => open(page, `#/projects/${project}/continue/codex`),
    ready: (page) => page.getByRole("button", { name: "Continue in Codex" }),
  },
  {
    name: "Continue in a web chat",
    go: (page) => open(page, `#/projects/${project}/pack`),
    ready: (page) => page.getByRole("button", { name: "Copy for ChatGPT" }),
  },
  {
    // One that nobody has pasted yet.
    name: "Moving to Codex",
    go: (page) => open(page, `#/handoffs/${mark}`),
    ready: (page) => page.getByRole("list", { name: "What to do now" }),
  },
  {
    name: "Settings",
    go: (page) => open(page, "#/connections"),
    // The rules flow leaves one undone change here.
    ready: (page) => page.getByText("Undone", { exact: true }),
  },
  {
    // Still empty: why.spec.ts, which finds problems, runs after this file.
    name: "Problems",
    go: (page) => open(page, "#/problems"),
    ready: (page) => page.getByText(/^No problems found\./),
  },
  {
    name: "Choose who writes my answers",
    go: async (page) => {
      await open(page, "#/welcome/brain");
      await page.getByRole("radio", { name: /Use a key from an AI company/ }).check();
    },
    ready: (page) => page.getByRole("button", { name: "Check it" }),
  },
  {
    name: "Suggest an AI",
    go: async (page) => {
      await open(page, "#/suggest");
      await page.getByLabel("What do you want to do?").fill("Fix a bug");
      await page.keyboard.press("Enter");
    },
    ready: (page) => page.getByRole("heading", { name: "From your projects" }).first(),
  },
  {
    // With a license open, for its text and its source line.
    name: "About",
    go: async (page) => {
      await open(page, "#/about");
      await page.getByText(/^The engine \(\d+\)$/).click();
      await page.getByText(/^cssparser \d/).click();
    },
    ready: (page) => page.getByText("Mozilla Public License Version 2.0").first(),
  },
];

// Grace as her flat picture, the one people without 3D see, for the tests that
// open every screen. Each opens through the start screen with live 3D Grace on
// it. On a computer without a graphics card, such as GitHub's, drawing her takes
// seconds each time, and a whole walk ran out of its minute.
async function withFlatGrace(page: Page) {
  await page.addInitScript(() => {
    const getContext = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = function (
      this: HTMLCanvasElement,
      ...args: unknown[]
    ) {
      return String(args[0]).startsWith("webgl") ? null : Reflect.apply(getContext, this, args);
    } as typeof getContext;
  });
}

// The fixture sessions are read through the API, so onboarding stays
// unfinished for onboarding.spec.ts whichever file runs first.
test.beforeAll(async ({ request }) => {
  await request.post("/api/scan", { headers: auth });
  await expect
    .poll(
      async () => {
        const response = await request.get("/api/sessions", { headers: auth });
        return ((await response.json()) as unknown[]).length;
      },
      { timeout: 30_000 },
    )
    .toBe(2);
  // Rules for Maple & Moss, so its Rules tab has a lost rule to show.
  const projects = (await (await request.get("/api/projects", { headers: auth })).json()) as {
    id: number;
    name: string;
    has_rules: boolean;
  }[];
  const maple = projects.find((p) => p.name === "Maple & Moss");
  if (!maple) throw new Error("the fixture project wasn't found");
  project = maple.id;
  if (!maple.has_rules) {
    const setup = await request.post(`/api/projects/${project}/rules/setup`, {
      headers: auth,
      data: {
        rules: [
          { id: "R1", text: "Use pnpm, never npm.", pinned: false },
          { id: "R2", text: "Never edit files in migrations/.", pinned: true },
        ],
      },
    });
    expect(setup.ok()).toBe(true);
    // Home names the lost rule once the rules have been checked.
    await request.post("/api/scan", { headers: auth });
  }
  // A task of yours, so the Tasks tab has one to show.
  const tasks = `/api/projects/${project}/tasks`;
  const list = (await (await request.get(tasks, { headers: auth })).json()) as {
    yours: unknown[];
  };
  if (list.yours.length === 0) {
    const added = await request.post(tasks, { headers: auth, data: { text: "Call the café" } });
    expect(added.ok()).toBe(true);
  }
  // This only writes the note: nothing is copied or opened.
  const started = await request.post(`/api/projects/${project}/handoff`, {
    headers: auth,
    data: { to: "codex", add_rules: false },
  });
  expect(started.ok()).toBe(true);
  mark = (await started.json()).handoff.mark;
});

for (const colorScheme of ["light", "dark"] as const) {
  test(`text and inputs have enough contrast (${colorScheme})`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await withFlatGrace(page);
    const found: Record<string, string[]> = {};
    for (const screen of screens) {
      await screen.go(page);
      await expect(screen.ready(page)).toBeVisible({ timeout: 20_000 });
      const problems = await page.evaluate(contrastProblems);
      if (problems.length > 0) found[screen.name] = problems;
    }
    expect(found).toEqual({});
  });
}

// 480 px is the app's smallest window at 200% zoom; 320 px is WCAG's reflow
// test (a 1280 px window at 400%).
for (const width of [480, 320]) {
  test(`every screen fits ${width} px without sideways scrolling`, async ({ page }) => {
    await page.setViewportSize({ width, height: 640 });
    await withFlatGrace(page);
    const overflows: Record<string, number> = {};
    for (const screen of screens) {
      await screen.go(page);
      await expect(screen.ready(page)).toBeAttached({ timeout: 20_000 });
      const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - document.documentElement.clientWidth,
      );
      if (overflow > 0) overflows[screen.name] = overflow;
    }
    expect(overflows, "pixels each screen scrolls sideways").toEqual({});
    await open(page, "#/sessions");
    // It may start below the window; what matters is that nothing is cut off.
    const row = spriteSheet(page);
    await row.evaluate((element) => element.scrollIntoView({ block: "center" }));
    await expect(row.getByText("Fix the sprite sheet", { exact: true })).toBeInViewport();
    await expect(row.getByText("2 messages", { exact: true })).toBeInViewport();
  });
}

// Text squeezed to a few letters a line doesn't scroll sideways, so the test
// above misses it.
for (const ais of ["one AI", "several AIs"]) {
  test(`a rule's text has room at 320 px with ${ais}`, async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 640 });
    if (ais === "several AIs") {
      // The fixtures only have Claude Code, so the same check stands in for Codex.
      await page.route("**/api/projects/*/manifest", async (route) => {
        const response = await route.fetch();
        const [one] = await response.json();
        const codex = { ...one, session: { ...one.session, tool: "codex" } };
        await route.fulfill({ response, json: [one, codex] });
      });
    }
    await open(page, `#/projects/${project}`);
    const rule = page.getByRole("listitem", { name: /^R1/ });
    await expect(rule.locator("[data-status=reached]")).toHaveCount(ais === "one AI" ? 1 : 2, {
      timeout: 20_000,
    });
    const box = await rule.getByText("Use pnpm, never npm.").boundingBox();
    expect(box?.width).toBeGreaterThanOrEqual(200);
  });
}

test("Skip to content moves focus to the main content", async ({ page }) => {
  await open(page, "#/sessions");
  await expect(spriteSheet(page)).toBeVisible({ timeout: 20_000 });
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Skip to content" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("main")).toBeFocused();
  await expect(page).toHaveURL(/#\/sessions$/);
});

test("each screen has its own title", async ({ page }) => {
  await withFlatGrace(page);
  const titles: Record<string, string> = {};
  for (const screen of screens) {
    await screen.go(page);
    await expect(screen.ready(page)).toBeVisible({ timeout: 20_000 });
    titles[screen.name] = await page.title();
  }
  expect(titles).toEqual({
    Hello: "Hello · Grace",
    "Find your tools": "Find your tools · Grace",
    Home: "Home · Grace",
    Chats: "Chats · Grace",
    Chat: "Fix the sprite sheet · Grace",
    "Chat at a line": "Fix the sprite sheet · Grace",
    "Your rules": "Your rules · Grace",
    "Give your AIs your rules": "Give your AIs your rules · Grace",
    Projects: "Projects · Grace",
    Project: "Maple & Moss: Rules · Grace",
    Overview: "Maple & Moss: Overview · Grace",
    Tasks: "Maple & Moss: Tasks · Grace",
    "Continue in Codex": "Continue in Codex: Maple & Moss · Grace",
    "Continue in a web chat": "Continue in ChatGPT: Maple & Moss · Grace",
    "Moving to Codex": "Moving to Codex: Maple & Moss · Grace",
    Settings: "Settings · Grace",
    Problems: "Problems · Grace",
    "Choose who writes my answers": "Choose who writes my answers · Grace",
    "Suggest an AI": "Suggest an AI · Grace",
    About: "About Grace · Grace",
  });
});

test("each chat in the list reads clearly to screen readers", async ({ page }) => {
  await open(page, "#/sessions");
  await expect(spriteSheet(page)).toHaveAccessibleName(
    /^Fix the sprite sheet\. You last asked: Now add a test\. Project: Maple & Moss\. Claude Code\. Last active [^.]+\. 2 messages$/,
    { timeout: 20_000 },
  );
});

test("Find your tools says what it found", async ({ page }) => {
  await open(page, "#/welcome/tools");
  await expect(page.getByRole("status")).toHaveText("Found 1 of 5 tools.", { timeout: 20_000 });
});

test("with reduced motion, Grace holds still", async ({ page }) => {
  await page.addInitScript(() => {
    const counted = window as Window & { frames_requested?: number };
    counted.frames_requested = 0;
    const request = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = (callback) => {
      counted.frames_requested = (counted.frames_requested ?? 0) + 1;
      return request(callback);
    };
  });
  await page.emulateMedia({ reducedMotion: "reduce" });
  await open(page, "#/welcome");
  await expect(page.getByRole("heading", { name: "Hi, I'm Grace." })).toBeVisible();
  // Live Grace replaces her still picture when WebGL works; without WebGL
  // she stays a picture, which holds still anyway.
  await page
    .locator(".mascot-card img")
    .waitFor({ state: "detached", timeout: 10_000 })
    .catch(() => {});
  const frames = () =>
    page.evaluate(() => (window as Window & { frames_requested?: number }).frames_requested ?? 0);
  const before = await frames();
  await page.waitForTimeout(1_500);
  expect(await frames()).toBe(before);
});
