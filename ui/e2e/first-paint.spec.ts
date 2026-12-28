import { expect, test } from "@playwright/test";

// What the window shows before Grace's script runs. Scripts are off here, so
// the page stays as it is at its first paint. It has to match the system's
// theme, or dark mode flashes light every time she starts.

const papers = [
  { colorScheme: "light", paper: "rgb(247, 241, 235)" },
  { colorScheme: "dark", paper: "rgb(31, 29, 27)" },
] as const;

for (const { colorScheme, paper } of papers) {
  test.describe(`with the system set to ${colorScheme}`, () => {
    test.use({ colorScheme, javaScriptEnabled: false });

    test(`the first paint is ${colorScheme}`, async ({ page }) => {
      await page.goto("/");
      await expect(page.locator("html")).toHaveCSS("background-color", paper);
      await expect(page.locator("body")).toHaveCSS("background-color", paper);
    });
  });
}
