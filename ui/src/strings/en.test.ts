import { expect, it } from "vitest";
import { t } from "./en";

it("counts Antigravity's sessions in steps, and the others' in lines", () => {
  expect(t.detail.line(0, "antigravity")).toBe("step 0");
  expect(t.detail.line(3, "codex")).toBe("line 3");
  expect(t.detail.fromLine(3, "antigravity")).toBe("Starting at step 3.");
  expect(t.why.breakAt(3, 1, "antigravity")).toBe("Step 3, turn 1");
  expect(t.why.at(3, null, "claude_code")).toBe("line 3");
  const db = "5b1c0000-0000-4000-8000-000000000001.db";
  expect(t.why.evidenceSource(db, 3, 1)).toBe(`${db}, step 3, turn 1`);
  expect(t.why.evidenceSource("transcript_full.jsonl", 3, null)).toBe(
    "transcript_full.jsonl, step 3",
  );
  expect(t.why.evidenceSource("a.jsonl", 3, null)).toBe("a.jsonl, line 3");
  expect(t.project.evidenceLine("Session started", 0, "antigravity", 9)).toBe(
    "Session started at step 0. I looked at step 9.",
  );
});
