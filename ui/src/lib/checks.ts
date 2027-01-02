import { t } from "../strings/en";
import type { CheckKind } from "./api";

// Plain words ⇄ patterns, matching the engine's `plain_to_pattern` and
// `pattern_to_plain` (crates/grace-core/src/checks.rs), so people never need
// to write a pattern themselves.

/** The characters the engine's `regex::escape` escapes. */
const META = /[\\.+*?()|[\]{}^$#&\-~]/g;
const WORD = /[\p{L}\p{N}_]/u;
const ALNUM = /[\p{L}\p{N}]/u;

/** A pattern that matches `text` as words: case-sensitive, with any run of spaces between them. */
export function plainToPattern(text: string): string {
  const trimmed = text.trim();
  const body = trimmed
    .split(/\s+/)
    .filter(Boolean)
    .map((word) => word.replace(META, "\\$&"))
    .join(String.raw`\s+`);
  const chars = [...trimmed];
  const start = chars.length > 0 && WORD.test(chars[0] ?? "") ? String.raw`\b` : "";
  const end = chars.length > 0 && WORD.test(chars[chars.length - 1] ?? "") ? String.raw`\b` : "";
  return `${start}${body}${end}`;
}

/** The plain words a pattern stands for, or null when it's more than words. */
export function patternToPlain(pattern: string): string | null {
  let body = pattern.startsWith(String.raw`\b`) ? pattern.slice(2) : pattern;
  body = body.endsWith(String.raw`\b`) ? body.slice(0, -2) : body;
  let out = "";
  const chars = [...body];
  for (let i = 0; i < chars.length; i++) {
    const c = chars[i] ?? "";
    if (c === "\\") {
      const next = chars[++i];
      if (next === undefined) return null;
      if (next === "s") {
        if (chars[i + 1] === "+") i++;
        out += " ";
      } else if (!ALNUM.test(next)) {
        out += next;
      } else {
        return null;
      }
    } else if (".^$*+?()[]{}|".includes(c)) {
      return null;
    } else {
      out += c;
    }
  }
  const plain = out.split(/\s+/).filter(Boolean).join(" ");
  return plain === "" ? null : plain;
}

/** What a check counts as breaking its rule, such as “The AI runs a command with “npm install””. */
export function checkWords(check: CheckKind): string {
  switch (check.type) {
    case "bash_forbid": {
      const plain = patternToPlain(check.pattern);
      return plain ? t.check.commands(plain) : t.check.commandsPattern(check.pattern);
    }
    case "path_forbid":
      return t.check.edits(check.glob);
    case "text_forbid": {
      const plain = patternToPlain(check.pattern);
      return plain ? t.check.text(plain) : t.check.textPattern(check.pattern);
    }
    case "require_before":
      return t.check.order(
        patternToPlain(check.first) ?? check.first,
        patternToPlain(check.then) ?? check.then,
      );
  }
}
