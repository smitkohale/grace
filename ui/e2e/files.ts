import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { expect } from "@playwright/test";

/** Every file under `folder`, by path, with its bytes. */
export function snapshot(folder: string): Map<string, Buffer> {
  const files = new Map<string, Buffer>();
  const walk = (dir: string) => {
    for (const name of readdirSync(dir)) {
      const path = join(dir, name);
      if (statSync(path).isDirectory()) walk(path);
      else files.set(relative(folder, path), readFileSync(path));
    }
  };
  walk(folder);
  return files;
}

/** Undo's promise: the same files, with the same bytes. */
export function expectSameFiles(before: Map<string, Buffer>, after: Map<string, Buffer>) {
  expect([...after.keys()].sort()).toEqual([...before.keys()].sort());
  for (const [name, bytes] of before) {
    expect(after.get(name)?.equals(bytes), `${name} is back byte for byte`).toBe(true);
  }
}
