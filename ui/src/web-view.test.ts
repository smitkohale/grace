// On Windows, Grace makes the web view's environment herself, to keep its crash
// reports on the computer (app/src-tauri/src/web_view.rs). The other settings
// there are copied from wry, so a new wry means comparing them again. CI has no
// Windows job for the desktop app, so this is what notices.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (path: string) => readFileSync(new URL(path, import.meta.url), "utf8");

describe("the Windows web view", () => {
  it("is compared with the wry version Grace uses", () => {
    const wry = /name = "wry"\r?\nversion = "([^"]+)"/.exec(read("../../Cargo.lock"))?.[1];
    expect(wry).toBeTruthy();
    expect(read("../../app/src-tauri/src/web_view.rs")).toContain(`//! ${wry} sets in`);
  });

  it("opens in Grace's own environment, with crash uploads off", () => {
    expect(read("../../app/src-tauri/src/main.rs")).toMatch(
      /\.with_environment\(\s*web_view::environment\(/,
    );
    expect(read("../../app/src-tauri/src/web_view.rs")).toContain(
      "options.set_is_custom_crash_reporting_enabled(true);",
    );
  });
});
