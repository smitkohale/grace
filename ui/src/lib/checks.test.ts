import { describe, expect, it } from "vitest";
import { checkWords, patternToPlain, plainToPattern } from "./checks";

// The same pairs as the engine's own tests (crates/grace-core/src/checks.rs),
// so the words people type become the patterns Grace checks.
describe("plain words and patterns", () => {
  it("turns plain words into a pattern, as the engine does", () => {
    expect(plainToPattern("npm install")).toBe(String.raw`\bnpm\s+install\b`);
    expect(plainToPattern("console.log")).toBe(String.raw`\bconsole\.log\b`);
    expect(plainToPattern("  rm -rf /  ")).toBe(String.raw`\brm\s+\-rf\s+/`);
  });

  it("reads a pattern back as plain words when it's no more than words", () => {
    expect(patternToPlain(String.raw`\bnpm\s+install\b`)).toBe("npm install");
    expect(patternToPlain(String.raw`\bconsole\.log\b`)).toBe("console.log");
    expect(patternToPlain(String.raw`\bnpm\b`)).toBe("npm");
    expect(patternToPlain("^rm -rf")).toBeNull();
    expect(patternToPlain(String.raw`\d+`)).toBeNull();
  });
});

describe("checkWords", () => {
  it("says each kind of check in plain words", () => {
    expect(checkWords({ type: "bash_forbid", pattern: String.raw`\bnpm\s+install\b` })).toBe(
      "Commands containing “npm install”",
    );
    expect(checkWords({ type: "bash_forbid", pattern: "^rm -rf" })).toBe(
      "Commands matching the pattern ^rm -rf",
    );
    expect(checkWords({ type: "path_forbid", glob: "migrations/**" })).toBe(
      "Edits in migrations/**",
    );
    expect(checkWords({ type: "text_forbid", pattern: String.raw`\bconsole\.log\b` })).toBe(
      "Text in edits containing “console.log”",
    );
    expect(
      checkWords({
        type: "require_before",
        first: String.raw`\bpnpm\s+test\b`,
        // biome-ignore lint/suspicious/noThenProperty: the engine's name for the second command
        then: String.raw`\bgit\s+commit\b`,
      }),
    ).toBe("Run “pnpm test” before “git commit”");
  });
});
