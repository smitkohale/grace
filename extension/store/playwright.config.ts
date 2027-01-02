import { defineConfig } from "@playwright/test";

// Not part of the tests: `pnpm -C extension for-store` runs these to make what the
// Chrome Web Store asks for.
export default defineConfig({
  testDir: ".",
  outputDir: "../test-results/store",
  timeout: 15_000,
  workers: 1,
});
