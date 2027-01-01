// Draws the extension's icons: Grace's head, and at small sizes her two eyes,
// which stay readable there (docs/DESIGN.md §5).
//
//   node scripts/icons.mjs
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { chromium } from "@playwright/test";

const root = join(import.meta.dirname, "..");
const head = readFileSync(join(root, "../assets/brand/mascot/renders/grace-icon-1024.png"));
const large = `<img src="data:image/png;base64,${head.toString("base64")}">`;
// The same drawing as ui/src/mascot/GraceGlyph.tsx.
const small = `<svg viewBox="0 0 32 32">
  <rect x="2" y="3" width="28" height="26" rx="5" fill="#FFFBF7" stroke="#137879" stroke-width="2"/>
  <path d="M8 11h6v9H8zM18 11h6v9h-6z" fill="#35312E"/>
  <path d="M10 13h2v5h-2zM20 13h2v5h-2z" fill="#FCC067"/>
</svg>`;

// GRACE_CHROMIUM names a Chromium to use instead of the one Playwright installs.
const browser = await chromium.launch({ executablePath: process.env.GRACE_CHROMIUM });
const page = await browser.newPage();
for (const size of [16, 32, 48, 128]) {
  await page.setViewportSize({ width: size, height: size });
  await page.setContent(
    `<style>body{margin:0}img,svg{display:block;width:100vw;height:100vh}</style>${size > 32 ? large : small}`,
  );
  const path = join(root, `public/icon/${size}.png`);
  await page.screenshot({ path, omitBackground: true });
}
await browser.close();
