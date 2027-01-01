import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

/** The colours of each theme in a stylesheet: light first, then dark. */
function colours(file: string, dark: string) {
  const css = readFileSync(join(import.meta.dirname, file), "utf8");
  const read = (part = "") =>
    Object.fromEntries([...part.matchAll(/(--[\w-]+): (#\w{6});/g)].map((m) => [m[1], m[2]]));
  const [light, rest] = css.split(dark);
  return [read(light), read(rest?.split("\n\n")[0])];
}

test("the popup has the app's colours", () => {
  const [light, dark] = colours(
    "../entrypoints/popup/popup.css",
    "@media (prefers-color-scheme: dark)",
  );
  const [appLight, appDark] = colours("../../ui/src/styles.css", '\n[data-theme="dark"] {');
  expect(Object.keys(light ?? {})).toHaveLength(8);
  expect(appLight).toMatchObject(light ?? {});
  expect(Object.keys(dark ?? {})).toHaveLength(8);
  expect(appDark).toMatchObject(dark ?? {});
});
