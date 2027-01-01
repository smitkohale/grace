// Copies the built pages to dist-packed with the larger text files gzipped.
// The CLI carries those copies (crates/grace-cli/src/assets.rs) and sends them
// as they are: every browser unpacks gzip itself. That keeps about 1.7 MB out
// of the program. The desktop app uses dist, which Tauri compresses by itself.
import { cpSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { gzipSync } from "node:zlib";

const from = resolve(import.meta.dirname, "../dist");
const to = resolve(import.meta.dirname, "../dist-packed");

rmSync(to, { recursive: true, force: true });
cpSync(from, to, { recursive: true });
for (const name of readdirSync(to, { recursive: true })) {
  const path = join(to, name);
  if (!statSync(path).isFile()) continue;
  const file = readFileSync(path);
  // The start page is tiny, and stays readable without a browser.
  if (file.length < 2048) continue;
  const packed = gzipSync(file, { level: 9 });
  // Fonts and pictures are compressed already.
  if (packed.length < file.length * 0.9) writeFileSync(path, packed);
}
