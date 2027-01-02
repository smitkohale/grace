import { defineConfig } from "@playwright/test";

const port = 4329;

export default defineConfig({
  testDir: "./e2e",
  timeout: 60_000,
  fullyParallel: false,
  workers: 1,
  use: {
    baseURL: `http://127.0.0.1:${port}`,
    // Locally, use the Edge that ships with Windows (no browser download); CI installs Chromium.
    channel: process.env.CI ? undefined : "msedge",
  },
  // One server for the whole run, so order matters: the rules flow starts
  // from a project with no rules; the other checks run against what it leaves.
  // Where you left off finishes setup, so it comes after the first run's checks.
  // Why it broke comes after that, so Problems is still empty for the screens
  // before it, then the hand-off, because Codex is on this computer from then on, and
  // Ask Grace late, because it starts a stand-in Ollama, as do the web chats,
  // Ollama and the browser extension after it. The Scoreboard adds sessions of
  // its own, so it comes after those, and Find the moment last.
  projects: [
    { name: "rules flow", testMatch: /rules\.spec\.ts/ },
    {
      name: "screens",
      testIgnore: [
        /rules\.spec\.ts/,
        /left-off\.spec\.ts/,
        /why\.spec\.ts/,
        /handoff\.spec\.ts/,
        /ask\.spec\.ts/,
        /memory-quick\.spec\.ts/,
        /safe-stop\.spec\.ts/,
        /outside\.spec\.ts/,
        /scoreboard\.spec\.ts/,
        /moment\.spec\.ts/,
      ],
      dependencies: ["rules flow"],
    },
    { name: "where you left off", testMatch: /left-off\.spec\.ts/, dependencies: ["screens"] },
    { name: "why it broke", testMatch: /why\.spec\.ts/, dependencies: ["where you left off"] },
    { name: "hand-off", testMatch: /handoff\.spec\.ts/, dependencies: ["why it broke"] },
    { name: "ask grace", testMatch: /ask\.spec\.ts/, dependencies: ["hand-off"] },
    // Puts a stand-in `claude` on the PATH, so it comes after the others.
    {
      name: "memory and quick check",
      testMatch: /memory-quick\.spec\.ts/,
      dependencies: ["ask grace"],
    },
    // With a server of its own, since it needs git.
    { name: "safe stop", testMatch: /safe-stop\.spec\.ts/ },
    {
      name: "outside",
      testMatch: /outside\.spec\.ts/,
      dependencies: ["memory and quick check"],
    },
    {
      name: "scoreboard",
      testMatch: /scoreboard\.spec\.ts/,
      dependencies: ["memory and quick check", "outside"],
    },
    // Adds a session and a problem that the others don't expect.
    { name: "find the moment", testMatch: /moment\.spec\.ts/, dependencies: ["scoreboard"] },
  ],
  webServer: {
    command: `node e2e/serve.mjs ${port}`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 120_000,
  },
});
