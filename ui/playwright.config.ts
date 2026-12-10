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
  // Why it broke runs last, so Problems is still empty for the screens before it.
  projects: [
    { name: "rules flow", testMatch: /rules\.spec\.ts/ },
    {
      name: "screens",
      testIgnore: [/rules\.spec\.ts/, /why\.spec\.ts/],
      dependencies: ["rules flow"],
    },
    { name: "why it broke", testMatch: /why\.spec\.ts/, dependencies: ["screens"] },
  ],
  webServer: {
    command: `node e2e/serve.mjs ${port}`,
    url: `http://127.0.0.1:${port}/`,
    reuseExistingServer: false,
    timeout: 120_000,
  },
});
