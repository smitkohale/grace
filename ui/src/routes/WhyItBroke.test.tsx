import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Router } from "wouter";
import { memoryLocation } from "wouter/memory-location";
import { ApiError, api, type FixPlan, type Incident, type Verdict } from "../lib/api";
import { WhyItBroke } from "./WhyItBroke";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      incident: vi.fn(),
      evidence: vi.fn(),
      fixPreview: vi.fn(),
      applyFix: vi.fn(),
      saveReport: vi.fn(),
      undoGroup: vi.fn(),
      testIsFine: vi.fn(),
      hooks: vi.fn(),
    },
  };
});

const verdict: Verdict = {
  kind: "ignored",
  reason: null,
  confidence: "high",
  confidence_reasons: [],
  changed_wording: false,
  sentence:
    "Claude Code ran `npm install` although R1 says “Use pnpm, never npm.” R1 was in what it received, and nothing contradicted it.",
  explanation: "R1 reached Claude Code, and nothing in the session asked for something else.",
  citations: [],
  conflict: null,
};

function incident(changes: Partial<Incident> = {}): Incident {
  return {
    row: {
      id: 2,
      tool: "claude_code",
      project_name: "Maple & Moss",
      project_path: "C:/p",
      rule_id: "R1",
      rule_text: "Use pnpm, never npm.",
      verdict: "ignored",
      state: "open",
      opened_at: new Date(Date.now() - 5 * 60_000).toISOString(),
      breaks: 1,
    },
    session_ref: 9,
    session_id: "66666666-6666-4666-8666-666666666601",
    source_file: "C:/s/66666666-6666-4666-8666-666666666601.jsonl",
    breaks: [
      {
        id: 1,
        found_by: "check",
        line_no: 6,
        turn: 2,
        ts: "2026-11-30T10:00:05.000Z",
        tool: "Bash",
        matched: "npm install",
        note: null,
        verdict,
      },
    ],
    timeline: [
      { kind: "session_start", line_no: 1, turn: null, delivery: "reached" },
      { kind: "compaction", line_no: 4, turn: 1, delivery: null },
      { kind: "break", line_no: 6, turn: 2, delivery: null },
    ],
    fix_group: null,
    project_id: 1,
    label: "Ignored",
    sentence: verdict.sentence,
    explanation: verdict.explanation,
    confidence: "high",
    confidence_reasons: [],
    citations: [],
    failed_test: null,
    ...changes,
  };
}

const blockPlan: FixPlan = {
  kind: "block",
  summary: "Refuse calls that break R1 before Claude Code runs them.",
  changes: [
    {
      file: "keep.toml",
      path: "C:/p/.grace/keep.toml",
      summary: "Turn on R1's block in keep.toml",
      before: "version = 1\n",
      after: "version = 1\n",
      optional: false,
    },
    {
      file: ".gitignore",
      path: "C:/p/.gitignore",
      summary: "Add .claude/settings.local.json to .gitignore",
      before: "",
      after: ".claude/settings.local.json\n",
      optional: true,
    },
  ],
  advice: null,
  decision_text: null,
};

let current: Incident;

beforeEach(() => {
  current = incident();
  vi.mocked(api.hooks).mockResolvedValue({ blocks: [], note: [] });
  vi.mocked(api.incident).mockImplementation(async () => current);
  vi.mocked(api.fixPreview).mockResolvedValue(blockPlan);
  vi.mocked(api.applyFix).mockImplementation(async () => {
    current = incident({ fix_group: 7, row: { ...incident().row, state: "fixed" } });
    return { group_id: 7, changes: [], self_test: null };
  });
  vi.mocked(api.undoGroup).mockImplementation(async () => {
    current = incident();
    return [];
  });
});

function show(path = "/problems/2") {
  const location = memoryLocation({ path, record: true });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <Router hook={location.hook}>
        <WhyItBroke id={2} />
      </Router>
    </QueryClientProvider>,
  );
  return location;
}

describe("Why it broke", () => {
  it("says what happened in one sentence, with the verdict and its explanation", async () => {
    show();
    expect(await screen.findByRole("heading", { level: 1 })).toHaveTextContent(
      "Claude Code ran npm install although R1 says “Use pnpm, never npm.”",
    );
    expect(screen.getByText("npm install", { selector: "code" })).toBeInTheDocument();
    expect(screen.getByText("Ignored")).toBeInTheDocument();
    expect(screen.getByText(verdict.explanation)).toBeInTheDocument();
    expect(screen.getByText("High confidence")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Open the session" })).toHaveAttribute(
      "href",
      "/sessions/9",
    );
  });

  it("marks the break on a timeline of the session's context changes", async () => {
    show();
    const timeline = await screen.findByRole("list", { name: "Timeline" });
    const items = within(timeline).getAllByRole("listitem");
    expect(items).toHaveLength(3);
    expect(items[0]).toHaveTextContent("Session started");
    expect(items[0]).toHaveTextContent("Reached");
    expect(items[0]).toHaveTextContent("line 1");
    expect(items[1]).toHaveTextContent("Context compacted");
    expect(items[1]).toHaveTextContent("Not checked yet");
    expect(items[1]).toHaveTextContent("line 4, turn 1");
    expect(items[2]).toHaveTextContent("R1 broke here");
    expect(items[2]).toHaveTextContent("line 6, turn 2");
  });

  it("fixes it after showing every change, then offers Undo", async () => {
    show();
    expect(
      await screen.findByText("Refuse calls that break R1 before Claude Code runs them."),
    ).toBeInTheDocument();
    expect(screen.getByText("Turn on R1's block in keep.toml")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Fix it" }));
    await waitFor(() => expect(api.applyFix).toHaveBeenCalledWith(2, { files: [".gitignore"] }));
    expect(
      await screen.findByText("I saved a check, and I'll tell you if this happens again."),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(7));
    expect(await screen.findByText("Undone. The problem is open again.")).toBeInTheDocument();
    expect(await screen.findByRole("button", { name: "Fix it" })).toBeInTheDocument();
  });

  it("leaves optional changes out when they're unticked", async () => {
    show();
    fireEvent.click(await screen.findByRole("checkbox", { name: "Change .gitignore" }));
    fireEvent.click(screen.getByRole("button", { name: "Fix it" }));
    await waitFor(() => expect(api.applyFix).toHaveBeenCalledWith(2, { files: [] }));
  });

  it("shows a fixed problem with its test and Undo, without a new preview", async () => {
    current = incident({ fix_group: 7, row: { ...incident().row, state: "fixed" } });
    show();
    expect(await screen.findByText("Fixed.")).toBeInTheDocument();
    expect(
      screen.getByText("I saved a check, and I'll tell you if this happens again."),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
    expect(api.fixPreview).not.toHaveBeenCalled();
  });

  const again = {
    fix_group: 7,
    row: { ...incident().row, state: "fixed" as const },
    failed_test: {
      file: ".grace/tests/2026-11-30-R1.toml",
      message: "R1 no longer blocks `npm install` in Bash.",
    },
  };

  it("offers Fix it again when its saved check fails, and names the file", async () => {
    current = incident(again);
    show();
    expect(
      await screen.findByText("R1 no longer blocks `npm install` in Bash."),
    ).toBeInTheDocument();
    expect(
      screen.getByText("The check is in .grace/tests/2026-11-30-R1.toml."),
    ).toBeInTheDocument();
    expect(screen.queryByText("Fixed.")).not.toBeInTheDocument();
    fireEvent.click(await screen.findByRole("button", { name: "Fix it" }));
    expect(await screen.findByText("Fixed.")).toBeInTheDocument();
  });

  it("leaves it when the person says it's fine", async () => {
    current = incident(again);
    vi.mocked(api.testIsFine).mockImplementation(async () => {
      current = incident({ ...again, failed_test: null });
      return current;
    });
    show();
    fireEvent.click(await screen.findByRole("button", { name: "It's fine like this" }));
    expect(await screen.findByText("Fixed.")).toBeInTheDocument();
    expect(api.testIsFine).toHaveBeenCalledWith(2);
  });

  it("lets people word an Overridden decision themselves", async () => {
    vi.mocked(api.fixPreview).mockResolvedValue({
      kind: "decision",
      summary: "Record which rule wins, so the next session knows.",
      changes: [],
      advice: null,
      decision_text: "R1 wins: Use pnpm, never npm.",
    });
    show();
    const field = await screen.findByRole("textbox", { name: "The decision, in your words" });
    expect(field).toHaveValue("R1 wins: Use pnpm, never npm.");
    fireEvent.change(field, { target: { value: "R1 wins over the README." } });
    fireEvent.click(screen.getByRole("button", { name: "Fix it" }));
    await waitFor(() =>
      expect(api.applyFix).toHaveBeenCalledWith(2, {
        files: [],
        decision_text: "R1 wins over the README.",
      }),
    );
  });

  it("gives advice and saves a report when there's nothing Grace can change", async () => {
    vi.mocked(api.fixPreview).mockResolvedValue({
      kind: "advice",
      summary: "Save a report on why R1 broke, in .grace/incidents",
      changes: [],
      advice: "Keep AGENTS.md shorter, so it isn't cut short.",
      decision_text: null,
    });
    vi.mocked(api.saveReport).mockResolvedValue({
      id: 4,
      made_at: "2026-12-10T10:00:00Z",
      path: "C:/p/.grace/incidents/2026-12-10-R1.md",
      summary: "Saved a report on why R1 broke",
      created_file: true,
      undone_at: null,
    });
    show();
    expect(
      await screen.findByText("Keep AGENTS.md shorter, so it isn't cut short."),
    ).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Fix it" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Save report" }));
    await waitFor(() => expect(api.saveReport).toHaveBeenCalledWith(2));
    expect(
      await screen.findByText("Saved the report to C:/p/.grace/incidents/2026-12-10-R1.md."),
    ).toBeInTheDocument();
  });

  describe("when Codex broke it", () => {
    const inCodex = (changes: Partial<Incident> = {}) =>
      incident({ ...changes, row: { ...incident().row, ...changes.row, tool: "codex" } });
    const didntFire = (reason: string) =>
      inCodex({
        breaks: incident().breaks.map((one) => ({
          ...one,
          verdict: { ...verdict, kind: "safety_check_didnt_fire", reason },
        })),
      });
    const waits = () =>
      vi.mocked(api.hooks).mockResolvedValue({
        blocks: [{ tool: "codex", state: "waiting" }],
        note: [],
      });
    const advises = (advice: string) =>
      vi.mocked(api.fixPreview).mockResolvedValue({
        kind: "advice",
        summary: "Save a report on why R1 broke, in .grace/incidents",
        changes: [],
        advice,
        decision_text: null,
      });

    it("says to press Trust once the block is there", async () => {
      current = inCodex({ fix_group: 7, row: { ...incident().row, state: "fixed" } });
      waits();
      show();
      expect(await screen.findByText("Fixed.")).toBeInTheDocument();
      expect(await screen.findByText("Now press Trust in Codex")).toBeInTheDocument();
    });

    it("shows the steps in place of the same advice", async () => {
      current = didntFire("hook_didnt_run");
      waits();
      advises("Grace's safety check is waiting in Codex for your Trust.");
      show();
      expect(await screen.findByText("Now press Trust in Codex")).toBeInTheDocument();
      expect(screen.queryByText(/is waiting in Codex for your Trust/)).toBeNull();
      expect(screen.getByRole("button", { name: "Save report" })).toBeInTheDocument();
    });

    it("keeps advice about something else", async () => {
      current = didntFire("didnt_match");
      waits();
      advises("Change R1's check, so it matches this call.");
      show();
      expect(
        await screen.findByText("Change R1's check, so it matches this call."),
      ).toBeInTheDocument();
      await waitFor(() => expect(api.hooks).toHaveBeenCalled());
      expect(screen.queryByText("Now press Trust in Codex")).toBeNull();
    });
  });

  it("shows the safety check's test after repairing the hook", async () => {
    vi.mocked(api.fixPreview).mockResolvedValue({ ...blockPlan, kind: "repair_hook" });
    vi.mocked(api.applyFix).mockImplementation(async () => {
      current = incident({ fix_group: 7, row: { ...incident().row, state: "fixed" } });
      return {
        group_id: 7,
        changes: [],
        self_test: [
          {
            rule_id: "R1",
            tool: "Bash",
            sample: "npm install",
            refused: true,
            message: "Grace's hook refused it in R1's words.",
          },
        ],
      };
    });
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Fix it" }));
    expect(await screen.findByText("I tested the safety check:")).toBeInTheDocument();
    expect(
      screen.getByText("R1: refused. Grace's hook refused it in R1's words."),
    ).toBeInTheDocument();
  });

  it("says why a fix was refused, in Grace's words", async () => {
    vi.mocked(api.applyFix).mockRejectedValue(
      new ApiError(409, JSON.stringify({ error: "keep.toml changed since the preview." })),
    );
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Fix it" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "keep.toml changed since the preview.",
    );
  });

  it("goes back to Problems on Not now, changing nothing", async () => {
    const location = show();
    fireEvent.click(await screen.findByRole("button", { name: "Not now" }));
    expect(location.history?.at(-1)).toBe("/problems");
    expect(api.applyFix).not.toHaveBeenCalled();
  });

  it("reads the evidence from the transcript when asked", async () => {
    vi.mocked(api.evidence).mockResolvedValue([
      {
        label: "The command",
        file: "66666666-6666-4666-8666-666666666601.jsonl",
        line: 6,
        turn: 2,
        text: "npm install left-pad",
      },
    ]);
    show();
    fireEvent.click(await screen.findByText("Show evidence"));
    expect(await screen.findByText("npm install left-pad")).toBeInTheDocument();
    expect(screen.getByText("The command")).toBeInTheDocument();
    expect(
      screen.getByText("66666666-6666-4666-8666-666666666601.jsonl, line 6, turn 2"),
    ).toBeInTheDocument();
  });

  it("lists every break and the person's own note", async () => {
    current = incident({
      breaks: [
        ...incident().breaks,
        {
          id: 2,
          found_by: "flag",
          line_no: 9,
          turn: 3,
          ts: null,
          tool: null,
          matched: null,
          note: "it ran npm again",
          verdict,
        },
      ],
    });
    show();
    expect(await screen.findByText("R1 broke 2 times in this session.")).toBeInTheDocument();
    expect(screen.getByText("Your note: it ran npm again")).toBeInTheDocument();
    expect(screen.getByText("Line 9, turn 3")).toBeInTheDocument();
  });

  it("labels what the AI says about it as its opinion", async () => {
    const one = { ...incident().breaks[0], found_by: "report" as const, matched: null };
    current = incident({ breaks: [{ ...one, note: "I ran npm." }] as typeof current.breaks });
    show();
    expect(
      await screen.findByText("Claude Code's note (model opinion): I ran npm."),
    ).toBeInTheDocument();
  });

  it("says when the problem isn't there", async () => {
    vi.mocked(api.incident).mockRejectedValue(new ApiError(404, '{"error":"Not found."}'));
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't find this problem. It may have been removed.",
    );
  });
});
