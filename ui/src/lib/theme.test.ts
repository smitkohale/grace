import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { applyTheme, setThemeChoice } from "./theme";

const invoke = vi.hoisted(() => vi.fn().mockResolvedValue(undefined));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

describe("the desktop window's theme", () => {
  beforeEach(() => {
    localStorage.clear();
    invoke.mockClear();
  });
  afterEach(() => {
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
  });

  it("follows the page, so the window behind it matches and starts that way next time", async () => {
    Object.assign(window, { __TAURI_INTERNALS__: {} });
    setThemeChoice("dark");
    await vi.waitFor(() => expect(invoke).toHaveBeenLastCalledWith("page_theme", { dark: true }));
    setThemeChoice("light");
    await vi.waitFor(() => expect(invoke).toHaveBeenLastCalledWith("page_theme", { dark: false }));
  });

  it("is left alone in a browser", async () => {
    applyTheme("dark");
    await vi.dynamicImportSettled();
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(invoke).not.toHaveBeenCalled();
  });
});
