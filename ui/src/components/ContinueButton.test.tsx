import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type Handoff, type HandoffPlan, type Reader } from "../lib/api";
import { copyText } from "../lib/copy";
import { queryClient, renderAt } from "../test/render";
import { ContinueButton } from "./ContinueButton";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      tools: vi.fn(),
      handoffPlan: vi.fn(),
      startHandoff: vi.fn(),
      openHandoff: vi.fn(),
    },
  };
});
vi.mock("../lib/copy", () => ({ copyText: vi.fn() }));

const reader: Reader = {
  tool: "claude_code",
  name: "Claude Code",
  found: true,
  folder: "C:/Users/Test User/.claude/projects",
  on: true,
  offer: false,
  compressed: 0,
};
const codex: Reader = { ...reader, tool: "codex", name: "Codex" };

const plan: HandoffPlan = {
  from: "claude_code",
  to: "codex",
  app: "vs_code",
  rules: [{ id: "R1", text: "Use pnpm, never npm.", loads: true }],
  decisions: [],
  changes: [],
  advice: null,
};
const missing: HandoffPlan = {
  ...plan,
  rules: plan.rules.map((one) => ({ ...one, loads: false })),
};

const handoff: Handoff = {
  mark: "7K2F",
  project_path: "C:/p/maple",
  from_tool: "claude_code",
  from_session_id: "s-3",
  to_tool: "codex",
  created_at: "2026-12-30T10:00:00.000Z",
  note: "Please carry on.\nGrace hand-off 7K2F",
  rules: plan.rules,
  decisions: [],
  group_id: null,
};

/** What Grace did, in order. */
let done: string[];

beforeEach(() => {
  vi.clearAllMocks();
  done = [];
  vi.mocked(api.tools).mockResolvedValue([reader, codex]);
  vi.mocked(api.handoffPlan).mockResolvedValue(plan);
  vi.mocked(api.startHandoff).mockImplementation(async () => {
    done.push("start");
    return { handoff, made: { group_id: null, changes: [] } };
  });
  vi.mocked(copyText).mockImplementation(async (text) => {
    done.push(`copy ${text}`);
    return true;
  });
  vi.mocked(api.openHandoff).mockImplementation(async (mark) => {
    done.push(`open ${mark}`);
    return { app: "vs_code", filled: true };
  });
});

const button = (last: "claude_code" | "codex" | null) => (
  <ContinueButton project={7} name="Maple & Moss" last={last} />
);
const press = async (name = "Continue in Codex: Maple & Moss") => {
  const found = await screen.findByRole("button", { name });
  found.focus();
  fireEvent.click(found);
  return found;
};

describe("Continue in Codex", () => {
  it("writes the note, copies it, and only then opens Codex", async () => {
    const client = queryClient();
    const location = renderAt("/home", button("claude_code"), client);
    await press();
    await waitFor(() => expect(location.history).toEqual(["/home", "/handoffs/7K2F"]));
    await waitFor(() => expect(done).toEqual(["start", `copy ${handoff.note}`, "open 7K2F"]));
    expect(api.handoffPlan).toHaveBeenCalledWith(7, "codex", undefined);
    expect(api.startHandoff).toHaveBeenCalledWith(7, { to: "codex", add_rules: false });
    await waitFor(() =>
      expect(client.getQueryData(["handoff-sent", "7K2F"])).toEqual({
        copied: true,
        opening: false,
        app: "vs_code",
        filled: true,
        problem: null,
      }),
    );
  });

  it("asks first when Codex wouldn't get a rule", async () => {
    vi.mocked(api.handoffPlan).mockResolvedValue(missing);
    const location = renderAt("/home", button("claude_code"));
    await press();
    await waitFor(() => expect(location.history).toEqual(["/home", "/projects/7/continue/codex"]));
    expect(done).toEqual([]);
  });

  it("goes the other way after a session with Codex", async () => {
    renderAt("/home", button("codex"));
    expect(
      await screen.findByRole("button", { name: "Continue in Claude Code: Maple & Moss" }),
    ).toHaveTextContent("Continue in Claude Code");
    expect(screen.getAllByRole("button")).toHaveLength(1);
  });

  it("isn't there without another AI, or a session to carry on from", async () => {
    vi.mocked(api.tools).mockResolvedValue([reader, { ...codex, found: false }]);
    const client = queryClient();
    renderAt(
      "/home",
      <>
        {button("claude_code")}
        {button(null)}
      </>,
      client,
    );
    await waitFor(() => expect(client.getQueryData(["tools"])).toBeDefined());
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("says why when it can't, and keeps your place", async () => {
    vi.mocked(api.handoffPlan).mockRejectedValue(
      new ApiError(400, JSON.stringify({ error: "Maple & Moss's folder isn't at C:/p any more." })),
    );
    const location = renderAt("/home", button("claude_code"));
    const pressed = await press();
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Maple & Moss's folder isn't at C:/p any more.",
    );
    expect(pressed).toHaveFocus();
    expect(location.history).toEqual(["/home"]);
  });

  it("starts once, however often it's pressed", async () => {
    let answer = (_: HandoffPlan) => {};
    vi.mocked(api.handoffPlan).mockReturnValue(new Promise((resolve) => (answer = resolve)));
    renderAt("/home", button("claude_code"));
    const pressed = await press();
    await waitFor(() => expect(pressed).toHaveAttribute("aria-busy", "true"));
    expect(pressed).toBeEnabled();
    fireEvent.click(pressed);
    answer(plan);
    await waitFor(() => expect(done).toHaveLength(3));
    expect(api.handoffPlan).toHaveBeenCalledTimes(1);
    expect(api.startHandoff).toHaveBeenCalledTimes(1);
  });

  it("remembers what went wrong with opening Codex", async () => {
    const problem = "Grace couldn't open VS Code. Open it yourself, and paste the note.";
    vi.mocked(copyText).mockResolvedValue(false);
    vi.mocked(api.openHandoff).mockRejectedValue(
      new ApiError(500, JSON.stringify({ error: problem })),
    );
    const client = queryClient();
    const location = renderAt("/home", button("claude_code"), client);
    await press();
    await waitFor(() => expect(location.history).toContain("/handoffs/7K2F"));
    await waitFor(() =>
      expect(client.getQueryData(["handoff-sent", "7K2F"])).toEqual({
        copied: false,
        opening: false,
        app: null,
        filled: false,
        problem,
      }),
    );
  });
});
