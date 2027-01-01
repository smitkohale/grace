import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

const read = (file: string) => readFileSync(join(import.meta.dirname, "..", file), "utf8");

// R16: the licenses of what's built in have to travel with it.
test("the extension carries the licenses of what it's built with", () => {
  const shipped = read("public/licenses.txt");
  const { dependencies } = JSON.parse(read("package.json"));
  for (const name of [...Object.keys(dependencies), "scheduler", "wxt", "@wxt-dev/browser"])
    expect(shipped).toContain(`- ${name}\n`);
  expect(shipped).toContain(read("node_modules/react/LICENSE").trim());
});
