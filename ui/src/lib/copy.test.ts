import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { copyText, pasteKeys } from "./copy";

const NOTE = "Please carry on.\nGrace hand-off 7K2F";

function withClipboard(writeText: ((text: string) => Promise<void>) | undefined) {
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: writeText && { writeText },
  });
}

/** What the older way would copy: the text that's selected when it's asked. */
let selected: string[];

beforeEach(() => {
  selected = [];
  document.execCommand = vi.fn((command: string) => {
    const field = document.activeElement as HTMLTextAreaElement;
    selected.push(`${command}: ${field.value.slice(field.selectionStart, field.selectionEnd)}`);
    return true;
  });
});

afterEach(() => {
  withClipboard(undefined);
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

describe("copying a note", () => {
  it("puts it on the clipboard", async () => {
    const writeText = vi.fn(async () => {});
    withClipboard(writeText);
    expect(await copyText(NOTE)).toBe(true);
    expect(writeText).toHaveBeenCalledWith(NOTE);
    expect(selected).toEqual([]);
  });

  it("goes the older way when the browser says no, and keeps your place", async () => {
    withClipboard(async () => {
      throw new DOMException("Document is not focused.", "NotAllowedError");
    });
    const button = document.body.appendChild(document.createElement("button"));
    button.focus();
    expect(await copyText(NOTE)).toBe(true);
    expect(selected).toEqual([`copy: ${NOTE}`]);
    expect(document.activeElement).toBe(button);
    expect(document.querySelector("textarea")).toBeNull();
  });

  it("says when neither way works", async () => {
    document.execCommand = vi.fn(() => false);
    expect(await copyText(NOTE)).toBe(false);
    document.execCommand = vi.fn(() => {
      throw new Error("not here");
    });
    expect(await copyText(NOTE)).toBe(false);
    expect(document.querySelector("textarea")).toBeNull();
  });

  it("names the keys that paste on this computer", () => {
    const on = (userAgent: string) => {
      vi.stubGlobal("navigator", { userAgent });
      return pasteKeys();
    };
    expect(on("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe("Ctrl+V");
    expect(on("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)")).toBe("Cmd+V");
  });
});
