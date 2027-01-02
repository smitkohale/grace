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
      "The AI runs a command with “npm install”",
    );
    expect(checkWords({ type: "bash_forbid", pattern: "^rm -rf" })).toBe(
      "The AI runs a command with “^rm -rf” (using a pattern)",
    );
    expect(checkWords({ type: "path_forbid", glob: "migrations/**" })).toBe(
      "The AI changes files in the migrations folder and everything in it",
    );
    expect(checkWords({ type: "text_forbid", pattern: String.raw`\bconsole\.log\b` })).toBe(
      "The AI writes text with “console.log”",
    );
    expect(
      checkWords({
        type: "require_before",
        first: String.raw`\bpnpm\s+test\b`,
        // biome-ignore lint/suspicious/noThenProperty: the engine's name for the second command
        then: String.raw`\bgit\s+commit\b`,
      }),
    ).toBe("The AI runs “git commit” without “pnpm test” first");
  });

  it("names a folder, a file and a pattern for what they are", () => {
    const words = (glob: string) => checkWords({ type: "path_forbid", glob });
    expect(words("src/")).toBe("The AI changes files in the src folder and everything in it");
    expect(words("src/db/**")).toBe(
      "The AI changes files in the src/db folder and everything in it",
    );
    expect(words("package.json")).toBe("The AI changes “package.json”");
    expect(words("**/*.test.ts")).toBe("The AI changes files in “**/*.test.ts” (using a pattern)");
  });
});
