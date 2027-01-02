import { readFileSync } from "node:fs";
import { join } from "node:path";
import { inflateSync } from "node:zlib";
import { expect, test } from "vitest";
import config from "../wxt.config.ts";

// What the Chrome Web Store asks of the package. docs/store/rules.md has the
// address of each rule.
const SITES = /ChatGPT|Claude|Gemini|OpenAI|Anthropic|Google/i;

const manifest = (config.manifest as (env: { mode: string }) => Record<string, unknown>)({
  mode: "production",
});

test("the name and the summary fit, and borrow no one's name", () => {
  const { name, description } = manifest as { name: string; description: string };
  expect(name).toMatch(/^Grace: /);
  expect(name.length).toBeLessThanOrEqual(75);
  expect(manifest.short_name).toBe("Grace");
  expect(description.length).toBeLessThanOrEqual(132);
  for (const text of [name, description]) expect(text).not.toMatch(SITES);
});

/** How opaque each pixel is, row by row. Only for 8-bit RGBA, as Chromium writes it. */
function alphas(file: Buffer): { width: number; rows: number[][] } {
  const width = file.readUInt32BE(16);
  const height = file.readUInt32BE(20);
  expect([file[24], file[25]]).toEqual([8, 6]);
  const parts: Buffer[] = [];
  for (let at = 8; at < file.length; ) {
    const size = file.readUInt32BE(at);
    if (file.toString("latin1", at + 4, at + 8) === "IDAT")
      parts.push(file.subarray(at + 8, at + 8 + size));
    at += size + 12;
  }
  const raw = inflateSync(Buffer.concat(parts));
  const line = width * 4;
  let above = Buffer.alloc(line);
  const rows: number[][] = [];
  for (let y = 0; y < height; y++) {
    const start = y * (line + 1);
    const filter = raw[start];
    const now = Buffer.from(raw.subarray(start + 1, start + 1 + line));
    for (let x = 0; x < line; x++) {
      const a = now[x - 4] ?? 0;
      const b = above[x] ?? 0;
      const c = above[x - 4] ?? 0;
      const p = a + b - c;
      const [pa, pb, pc] = [Math.abs(p - a), Math.abs(p - b), Math.abs(p - c)];
      const paeth = pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      now[x] = (now[x] ?? 0) + ([0, a, b, (a + b) >> 1, paeth][filter ?? 0] ?? 0);
    }
    rows.push(Array.from({ length: width }, (_, x) => now[x * 4 + 3] ?? 0));
    above = now;
  }
  return { width, rows };
}

test("the store's icon is 96 pixels wide, with 16 clear pixels on each side", () => {
  const { width, rows } = alphas(readFileSync(join(import.meta.dirname, "../public/icon/128.png")));
  expect([width, rows.length]).toEqual([128, 128]);
  const drawn = rows.flatMap((row, y) => row.flatMap((alpha, x) => (alpha ? [[x, y]] : [])));
  const xs = drawn.map(([x]) => x ?? 0);
  const ys = drawn.map(([, y]) => y ?? 0);
  const ends = (all: number[]) => [
    all.reduce((a, b) => Math.min(a, b)),
    all.reduce((a, b) => Math.max(a, b)),
  ];
  expect([ends(xs), ends(ys)]).toEqual([
    [16, 111],
    [16, 111],
  ]);
});

test("the store's texts match the manifest", () => {
  const listing = readFileSync(
    join(import.meta.dirname, "../../docs/store/listing.md"),
    "utf8",
  ).replaceAll("\r\n", "\n");
  const { name, description, permissions, host_permissions } = manifest as {
    name: string;
    description: string;
    permissions: string[];
    host_permissions: string[];
  };
  expect(listing).toContain(`\n> ${name}\n`);
  expect(listing).toContain(`\n> ${description}\n`);
  // Each permission has its reason, and no other permission is explained.
  const explained = [...listing.matchAll(/^### `(.+)`$/gm)].map(([, permission]) => permission);
  expect(explained).toEqual([...permissions, ...host_permissions]);
});
