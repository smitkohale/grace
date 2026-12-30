/**
 * Puts text on the clipboard, and says whether that worked. A page can only
 * do it while it has the focus, so copy before another app opens.
 */
export async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return copySelected(text);
  }
}

/** The older way, for a browser that refuses the clipboard. */
function copySelected(text: string): boolean {
  const before = document.activeElement;
  const field = document.createElement("textarea");
  field.value = text;
  field.readOnly = true;
  // Out of sight but not hidden: nothing can be copied from a hidden field.
  field.style.cssText = "position: fixed; top: 0; opacity: 0";
  document.body.append(field);
  field.focus({ preventScroll: true });
  field.select();
  try {
    return document.execCommand("copy");
  } catch {
    return false;
  } finally {
    field.remove();
    if (before instanceof HTMLElement) before.focus({ preventScroll: true });
  }
}

/** The keys that paste on this computer. */
export function pasteKeys(): string {
  return navigator.userAgent.includes("Macintosh") ? "Cmd+V" : "Ctrl+V";
}
