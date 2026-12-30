import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type Carried, type Handoff, type HandoffPlan } from "../lib/api";
import { copyText } from "../lib/copy";
import { renderAt } from "../test/render";
import { ContinueIn } from "./ContinueIn";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      projects: vi.fn(),
      handoffPlan: vi.fn(),
      startHandoff: vi.fn(),
      openHandoff: vi.fn(async () => ({ app: null, filled: false })),
    },
  };
});
vi.mock("../lib/copy", () => ({ copyText: vi.fn(async () => true) }));

const R1: Carried = { id: "R1", text: "Use pnpm, never npm.", loads: false };
const R2: Carried = { id: "R2", text: "Never edit files in migrations/.", loads: false };
const D1: Carried = { id: "D1", text: "Prices are in rupees.", loads: false };
const loads = (one: Carried): Carried => ({ ...one, loads: true });

const plan: HandoffPlan = {
  from: "claude_code",
  to: "codex",
  app: "vs_code",
  rules: [loads({ ...R1, id: "R3", text: "Ask before deleting any file." }), R1, R2],
  decisions: [D1],
  changes: [
    {
      file: "AGENTS.md",
      path: "C:/p/maple/AGENTS.md",
      summary: "Put your rules in AGENTS.md",
      before: null,
      after: "<!-- grace:begin -->\nR1 Use pnpm, never npm.",
      optional: false,
    },
  ],
  advice: null,
};
const allLoad: HandoffPlan = {
  ...plan,
  rules: plan.rules.map(loads),
  decisions: plan.decisions.map(loads),
  changes: [],
};
const advice =
  "Codex doesn't read AGENTS.md in this folder, because the folder isn't trusted. Trust it in Codex.";

const handoff: Handoff = {
  mark: "7K2F",
  project_path: "C:/p/maple",
  from_tool: "claude_code",
  from_session_id: "s-3",
  to_tool: "codex",
  created_at: "2026-12-30T10:00:00.000Z",
  note: "Please carry on.\nGrace hand-off 7K2F",
  rules: plan.rules,
  decisions: plan.decisions,
  group_id: null,
};

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.projects).mockResolvedValue([
    {
      id: 7,
      name: "Maple & Moss",
      path: "C:/p/maple",
      exists: true,
      has_rules: true,
      rules: 3,
      sessions: 2,
      last_active_at: null,
      last_tool: "claude_code",
    },
  ]);
  vi.mocked(api.handoffPlan).mockResolvedValue(plan);
  vi.mocked(api.startHandoff).mockResolvedValue({
    handoff,
    made: { group_id: null, changes: [] },
  });
});

const show = (from?: "claude_code") =>
  renderAt("/projects/7/continue/codex", <ContinueIn project={7} to="codex" from={from} />);
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

describe("Before carrying on in Codex", () => {
  it("names what Codex wouldn't get, and the change that puts it right", async () => {
    show();
    expect(await screen.findByText("Codex wouldn't get R1, R2 and D1.")).toBeInTheDocument();
    const missing = screen.getByRole("list", { name: "What Codex wouldn't get" });
    expect(
      within(missing)
        .getAllByRole("listitem")
        .map((item) => item.textContent),
    ).toEqual([
      "R1Use pnpm, never npm.",
      "R2Never edit files in migrations/.",
      "D1Prices are in rupees.",
    ]);
    expect(screen.getByText("Put your rules in AGENTS.md")).toBeInTheDocument();
    expect(screen.queryByRole("checkbox")).toBeNull();
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Continue in Codex");
    expect(screen.getByRole("link", { name: "Maple & Moss" })).toHaveAttribute(
      "href",
      "/projects/7/overview",
    );
    await waitFor(() => expect(document.title).toBe("Continue in Codex: Maple & Moss · Grace"));
    expect(api.startHandoff).not.toHaveBeenCalled();
  });

  it("adds them and carries on", async () => {
    const location = show();
    await screen.findByText("Codex wouldn't get R1, R2 and D1.");
    press("Add them and continue");
    await waitFor(() => expect(location.history).toContain("/handoffs/7K2F"));
    expect(api.startHandoff).toHaveBeenCalledWith(7, { to: "codex", add_rules: true });
    expect(copyText).toHaveBeenCalledWith(handoff.note);
    expect(api.openHandoff).toHaveBeenCalledWith("7K2F");
  });

  it("carries on without them when the person says so", async () => {
    const location = show("claude_code");
    await screen.findByText("Codex wouldn't get R1, R2 and D1.");
    press("Continue without them");
    await waitFor(() => expect(location.history).toContain("/handoffs/7K2F"));
    expect(api.handoffPlan).toHaveBeenCalledWith(7, "codex", "claude_code");
    expect(api.startHandoff).toHaveBeenCalledWith(7, {
      to: "codex",
      from: "claude_code",
      add_rules: false,
    });
  });

  it("says what only the person can change, and looks again", async () => {
    vi.mocked(api.handoffPlan).mockResolvedValueOnce({ ...plan, changes: [], advice });
    show();
    expect(await screen.findByText(advice)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Add/ })).toBeNull();
    expect(screen.getByRole("button", { name: "Continue without them" })).toBeEnabled();
    vi.mocked(api.handoffPlan).mockResolvedValue(allLoad);
    press("Check again");
    expect(
      await screen.findByText(
        "Codex loads all your rules by itself. The note tells it where you left off.",
      ),
    ).toBeInTheDocument();
    press("Continue in Codex");
    await waitFor(() =>
      expect(api.startHandoff).toHaveBeenCalledWith(7, { to: "codex", add_rules: false }),
    );
  });

  it("adds what it can when some need the person too", async () => {
    vi.mocked(api.handoffPlan).mockResolvedValue({ ...plan, advice });
    show();
    expect(await screen.findByText(advice)).toBeInTheDocument();
    press("Add what I can and continue");
    await waitFor(() =>
      expect(api.startHandoff).toHaveBeenCalledWith(7, { to: "codex", add_rules: true }),
    );
  });

  it("speaks of one as one", async () => {
    vi.mocked(api.handoffPlan).mockResolvedValue({ ...plan, rules: [R1], decisions: [] });
    show();
    expect(await screen.findByText("Codex wouldn't get R1.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add it and continue" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Continue without it" })).toBeEnabled();
  });

  it("counts them when there are many", async () => {
    const many = Array.from({ length: 6 }, (_, n) => ({ ...R1, id: `R${n + 1}` }));
    vi.mocked(api.handoffPlan).mockResolvedValue({ ...plan, rules: many, decisions: [] });
    show();
    expect(
      await screen.findByText("Codex wouldn't get 6 of your rules and decisions."),
    ).toBeInTheDocument();
  });

  it("only sends the note for a project without rules", async () => {
    vi.mocked(api.handoffPlan).mockResolvedValue({
      ...plan,
      rules: [],
      decisions: [],
      changes: [],
    });
    show();
    expect(
      await screen.findByText("This project has no rules yet, so Codex only gets your note."),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Continue in Codex" })).toBeEnabled();
  });

  it("says why when it can't carry on", async () => {
    const why = "You left off in Codex already. Open your last session there to carry on.";
    vi.mocked(api.handoffPlan).mockRejectedValue(new ApiError(400, JSON.stringify({ error: why })));
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent(why);
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("says when it couldn't start, and leaves the choice open", async () => {
    vi.mocked(api.startHandoff).mockRejectedValue(new TypeError("Failed to fetch"));
    const location = show();
    await screen.findByText("Codex wouldn't get R1, R2 and D1.");
    press("Add them and continue");
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't get that ready. Your files are safe. Try again.",
    );
    expect(screen.getByRole("button", { name: "Add them and continue" })).toBeEnabled();
    expect(location.history).toEqual(["/projects/7/continue/codex"]);
  });
});
