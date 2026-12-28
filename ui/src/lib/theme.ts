// Light and dark themes. Grace follows the system unless the user picks one.

export type ThemeChoice = "system" | "light" | "dark";

const KEY = "grace-theme";
const darkQuery = () => window.matchMedia?.("(prefers-color-scheme: dark)");

export function themeChoice(): ThemeChoice {
  const saved = localStorage.getItem(KEY);
  return saved === "light" || saved === "dark" ? saved : "system";
}

export function applyTheme(choice: ThemeChoice = themeChoice()): void {
  const dark = choice === "dark" || (choice === "system" && Boolean(darkQuery()?.matches));
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  // Only colours are at stake, so a window that can't be told is no problem.
  tellWindow(dark).catch(() => {});
}

/** The desktop window takes the page's theme, and starts in it next time. */
async function tellWindow(dark: boolean): Promise<void> {
  if (!("__TAURI_INTERNALS__" in window)) return;
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("page_theme", { dark });
}

export function setThemeChoice(choice: ThemeChoice): void {
  if (choice === "system") localStorage.removeItem(KEY);
  else localStorage.setItem(KEY, choice);
  applyTheme(choice);
}

export function initTheme(): void {
  applyTheme();
  darkQuery()?.addEventListener("change", () => applyTheme());
}
