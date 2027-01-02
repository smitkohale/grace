import { parseSync } from "vite";
import { describe, expect, it } from "vitest";
import { t } from "./en";
import source from "./en.ts?raw";

it("counts Antigravity's chats in steps, and the others' in lines", () => {
  expect(t.detail.line(0, "antigravity")).toBe("step 0");
  expect(t.detail.line(3, "codex")).toBe("line 3");
  expect(t.detail.fromLine(3, "antigravity")).toBe("Starting at step 3.");
  expect(t.why.breakAt(3, 1, "antigravity")).toBe("Step 3, message 1");
  expect(t.why.at(3, null, "claude_code")).toBe("line 3");
  const db = "5b1c0000-0000-4000-8000-000000000001.db";
  expect(t.why.evidenceSource(db, 3, 1)).toBe(`${db}, step 3, message 1`);
  expect(t.why.evidenceSource("transcript_full.jsonl", 3, null)).toBe(
    "transcript_full.jsonl, step 3",
  );
  expect(t.why.evidenceSource("a.jsonl", 3, null)).toBe("a.jsonl, line 3");
  expect(t.project.evidenceLine("Chat started", 0, "antigravity", 9)).toBe(
    "Chat started at step 0. I looked at step 9.",
  );
});

describe("a rule's name", () => {
  const broken = (text: string) => t.home.look.broken("R1", text, "Maple & Moss");

  it("is its own words, then its number", () => {
    expect(broken("Use pnpm, never npm.")).toBe(
      "“Use pnpm, never npm” (R1) was broken in Maple & Moss.",
    );
  });

  it("is cut at a whole word after about 40 characters", () => {
    expect(broken("Never touch the migrations folder without asking me first")).toBe(
      "“Never touch the migrations folder…” (R1) was broken in Maple & Moss.",
    );
    expect(broken("Answer in Dutch, in short and plain words, always")).toBe(
      "“Answer in Dutch, in short and plain…” (R1) was broken in Maple & Moss.",
    );
    expect(broken("x".repeat(60))).toContain(`“${"x".repeat(40)}…” (R1)`);
  });

  it("is its number where there are more of them, and then how many", () => {
    const rules = [1, 2, 3, 4].map((n) => ({ rule_id: `R${n}`, rule_text: "Be kind." }));
    const lost = (n: number) => t.home.look.handoff(rules.slice(0, n), "Codex", "Maple & Moss");
    expect(lost(1)).toBe("“Be kind” (R1) was lost in Maple & Moss when you moved to Codex.");
    expect(lost(3)).toBe("R1, R2 and R3 were lost in Maple & Moss when you moved to Codex.");
    expect(lost(4)).toBe("4 rules were lost in Maple & Moss when you moved to Codex.");
  });
});

/** Words that DESIGN §4 replaced, and what to write instead. */
const OLD: [RegExp, string][] = [
  [/\bsessions?\b/i, "chat"],
  [/\btranscripts?\b/i, "the chat"],
  // Not the verb, as in "Turn on".
  [/\bturns? ?$|\bturn \d/i, "message 3"],
  [/\bconnections\b/i, "Settings"],
  [/^connect$/i, "Add my rules"],
  [/\bwho can ask me\b/i, "AIs that can look things up in Grace"],
  [/\bsafe stop\b/i, "save points"],
  [/\bcheckpoints?\b/i, "save point"],
  [/\bstaged\b|\brebase\b/i, "git's list of changes ready to save, joining two versions"],
  [/\buncommitted\b/i, "changed files that aren't saved in git yet"],
  [/\bhand(?:s|ed|ing)?[ -]?offs?\b/i, "move"],
  [/\bcompact(?:s|ed|ing|ions?)?\b/i, "the chat was summarised"],
  [/\bcontext changes?\b/i, "when the chat changed"],
  [/\b(?:insert|copy|puts?) (?:your )?context\b/i, "Add my project info"],
  [/\bpin(?:s|ned|ning)?\b/i, "Important"],
  [/\bsafety checks?\b|\brefuse\w* (?:the |a )?calls?\b/i, "block, or stop a step"],
  [/\bnever loaded\b/i, "Never reached the AI"],
  [/\bnot on record\b|^couldn't check$/i, "Couldn't tell"],
  [/\boverridden\b/i, "Asked otherwise later"],
  [/\bpick a brain\b/i, "Choose who writes my answers"],
];

/** The texts in a source: what's between quotes, without the code in `${…}`. */
function texts(code: string): string[] {
  const found: string[] = [];
  const look = (node: unknown) => {
    if (Array.isArray(node)) return node.forEach(look);
    if (typeof node !== "object" || node === null) return;
    const { type, ...rest } = node as Record<string, unknown>;
    if (type === "ImportDeclaration" || type === "TSLiteralType") return;
    if (type === "Literal" && typeof rest.value === "string") found.push(rest.value);
    if (type === "TemplateElement") found.push((rest.value as { cooked: string }).cooked);
    // A key's name is code, such as "safe-stop".
    if (type === "Property") return look(rest.value);
    Object.values(rest).forEach(look);
  };
  look(parseSync("en.ts", code).program);
  return found;
}

const oldWords = (code: string) =>
  texts(code).flatMap((text) =>
    OLD.filter(([word]) => word.test(text)).map(([, say]) => `“${text}” should say: ${say}`),
  );

describe("the words DESIGN §4 replaced", () => {
  it("don't come back", () => {
    expect(texts(source).length).toBeGreaterThan(1000);
    expect(oldWords(source)).toEqual([]);
  });

  it("are noticed in every kind of text, and not in code", () => {
    const found = (code: string) => oldWords(code).length;
    // biome-ignore-start lint/suspicious/noTemplateCurlyInString: these are code to look through
    expect(found('const a = { session: "Open the session" }; // a session')).toBe(1);
    expect(found("const b = (n) => `${n > 1 ? `${n} checkpoints` : 'Pinned'}, turn ${n}`;")).toBe(
      3,
    );
    expect(found('const c = { "safe-stop": "Turn on", turn: f("turn", "turns") };')).toBe(2);
    expect(found('const d = kind === "session_start" ? "Chat started" : `${sessions}`;')).toBe(0);
    // biome-ignore-end lint/suspicious/noTemplateCurlyInString: these are code to look through
  });
});
