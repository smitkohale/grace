import { defineConfig } from "@playwright/test";

// One worker: the stand-in listens on the one port that the extension asks.
export default defineConfig({ testDir: "./e2e", timeout: 15_000, workers: 1 });
