import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { BUILT } from "../e2e/browser.ts";
import { unzip } from "./zip.ts";

const { version } = JSON.parse(readFileSync(join(import.meta.dirname, "../package.json"), "utf8"));
const ZIP = join(BUILT, `../graceextension-${version}-chrome.zip`);

test("the zip holds the extension as it was built, and nothing else", () => {
  const files = unzip(readFileSync(ZIP));
  const built = readdirSync(BUILT, { recursive: true, encoding: "utf8" })
    .filter((file) => statSync(join(BUILT, file)).isFile())
    .map((file) => file.replaceAll("\\", "/"));
  expect([...files.keys()].sort()).toEqual(built.sort());
  for (const [name, file] of files)
    expect(file.equals(readFileSync(join(BUILT, name))), name).toBe(true);
  for (const name of files.keys()) expect(name).not.toMatch(/\.map$|\.env|(^|\/)\./);

  const manifest = JSON.parse(files.get("manifest.json")?.toString("utf8") ?? "{}");
  expect(manifest.manifest_version).toBe(3);
  expect(manifest.version).toBe(version);
  for (const [size, file] of Object.entries<string>(manifest.icons))
    expect(files.get(file)?.readUInt32BE(16), file).toBe(Number(size));

  // No code from elsewhere, and none made from text.
  for (const [name, file] of files) {
    const text = file.toString("utf8");
    if (name.endsWith(".html"))
      expect(text, name).not.toMatch(/(src|href)="(https?:)?\/\/|<script(?![^>]*src=)/);
    if (name.endsWith(".js"))
      expect(text, name).not.toMatch(/\beval\(|new Function\(|import\(["'`]https?:/);
  }
  console.log(`The zip to upload: ${ZIP}`);
});
