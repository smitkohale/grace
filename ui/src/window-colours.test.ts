// The desktop window is painted before the page loads (app/src-tauri/src/main.rs),
// and in dark mode the page is painted before Grace's script runs (index.html;
// e2e/first-paint.spec.ts checks that one in a browser). Both must match
// --paper, or the window flashes a different colour as she starts.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

const styles = read("./styles.css");
const paper = (block: string) => {
  const start = styles.indexOf(block);
  const match = /--paper:\s*(#[0-9a-f]{6});/.exec(styles.slice(start));
  return match?.[1];
};
const light = paper(":root {");
const dark = paper('[data-theme="dark"] {');

const rustHex = (name: string) => {
  const match = new RegExp(`const ${name}: Color = Color\\(0x(..), 0x(..), 0x(..), 0xff\\);`).exec(
    read("../../app/src-tauri/src/main.rs"),
  );
  return match ? `#${match.slice(1, 4).join("")}` : undefined;
};

describe("the window's first colours", () => {
  it("finds both paper colours", () => {
    expect(light).toMatch(/^#/);
    expect(dark).toMatch(/^#/);
  });

  it("paints index.html in the dark paper colour until the theme is set", () => {
    expect(read("../index.html")).toContain(
      `html:not([data-theme]), html:not([data-theme]) body { background: ${dark}; }`,
    );
  });

  it("paints the desktop window in the paper colours", () => {
    expect(rustHex("PAPER_LIGHT")).toBe(light);
    expect(rustHex("PAPER_DARK")).toBe(dark);
  });
});
