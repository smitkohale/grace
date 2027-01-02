import { screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type EventRow, type SessionRow } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { SessionDetail } from "./SessionDetail";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: { ...actual.api, session: vi.fn(), projects: vi.fn(), projectRules: vi.fn() },
  };
});

const session: SessionRow = {
  id: 4,
  tool: "claude_code",
  session_id: "11111111",
  title: "Fix the sprite sheet",
  project_path: "C:/p",
  project_name: "Maple & Moss",
  started_at: null,
  last_active_at: null,
  turns: 2,
  compactions: 0,
  event_count: 4,
  version: null,
  entrypoint: null,
  models: [],
  source_file: "C:/s/11111111.jsonl",
  first_prompt: null,
  last_prompt: null,
};

function event(seq: number, kind: EventRow["kind"], turn: number | null): EventRow {
  return {
    seq,
    kind,
    label: kind,
    line_no: seq,
    turn,
    timestamp: null,
    model: null,
    summary: `${kind} ${seq}`,
    detail: {},
  };
}

beforeEach(() => {
  vi.mocked(api.session).mockResolvedValue({
    session,
    boundaries: [],
    events: [
      event(1, "user_message", 1),
      event(2, "tool_call", 1),
      event(3, "user_message", 2),
      event(4, "assistant_message", 2),
    ],
    next_after: null,
  });
  vi.mocked(api.projects).mockResolvedValue([
    {
      id: 1,
      name: "Maple & Moss",
      path: "C:/p",
      exists: true,
      has_rules: true,
      rules: 1,
      sessions: 1,
      last_active_at: null,
      last_tool: "claude_code",
    },
  ]);
  vi.mocked(api.projectRules).mockResolvedValue({
    has_rules: true,
    keep_path: "C:/p/.grace/keep.toml",
    rules: [{ id: "R1", text: "Use pnpm, never npm.", pinned: false, applies_to: [] }],
    decisions: [],
    suggested: [],
  });
});

describe("Session detail", () => {
  it("offers “This broke a rule” once on each turn", async () => {
    renderWithQuery(<SessionDetail id={4} />);
    expect(
      await screen.findByRole("button", { name: "This broke a rule: message 1" }),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "This broke a rule: message 2" }),
    ).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /broke a rule/ })).toHaveLength(2);
    const first = screen.getByText("user_message 1").closest("li");
    expect(first).not.toBeNull();
    expect(
      within(first as HTMLElement).getByRole("button", { name: "This broke a rule: message 1" }),
    ).toBeInTheDocument();
  });

  it("doesn't offer it in a project without rules", async () => {
    vi.mocked(api.projects).mockResolvedValue([
      {
        id: 1,
        name: "Maple & Moss",
        path: "C:/p",
        exists: true,
        has_rules: false,
        rules: 0,
        sessions: 1,
        last_active_at: null,
        last_tool: "claude_code",
      },
    ]);
    renderWithQuery(<SessionDetail id={4} />);
    expect(await screen.findByText("user_message 1")).toBeInTheDocument();
    await waitFor(() => expect(api.projects).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(screen.queryByRole("button", { name: /broke a rule/ })).toBeNull();
    expect(api.projectRules).not.toHaveBeenCalled();
  });

  it("doesn't offer it in a saved web chat", async () => {
    vi.mocked(api.session).mockResolvedValue({
      session: { ...session, tool: "chatgpt" },
      boundaries: [],
      events: [event(1, "user_message", 1)],
      next_after: null,
    });
    renderWithQuery(<SessionDetail id={4} />);
    expect(await screen.findByText("user_message 1")).toBeInTheDocument();
    await waitFor(() => expect(api.projectRules).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(screen.queryByRole("button", { name: /broke a rule/ })).toBeNull();
  });

  it("names the AI, and links a hand-off to what arrived", async () => {
    vi.mocked(api.session).mockResolvedValue({
      session: { ...session, tool: "codex", version: "0.180.0" },
      boundaries: [
        {
          kind: "handoff",
          event_seq: 1,
          line_no: 9,
          timestamp: null,
          detail: { mark: "7K2F" },
        },
      ],
      events: [event(1, "handoff", 1)],
      next_after: null,
    });
    renderWithQuery(<SessionDetail id={4} />);
    expect(await screen.findByText(/Codex 0\.180\.0/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "See what arrived" })).toHaveAttribute(
      "href",
      "/handoffs/7K2F",
    );
  });

  it("opens at the line a finding cites, and offers the start", async () => {
    vi.mocked(api.session).mockResolvedValue({
      session,
      boundaries: [],
      events: [event(3, "user_message", 2), event(4, "assistant_message", 2)],
      next_after: null,
    });
    renderWithQuery(<SessionDetail id={4} line={3} />);
    expect(await screen.findByText("Starting at line 3.")).toBeInTheDocument();
    expect(api.session).toHaveBeenLastCalledWith(4, { after: undefined, fromLine: 3 });
    expect(screen.getByText("user_message 3").closest("li")).toHaveFocus();
    expect(screen.getByRole("link", { name: "Show from the start" })).toHaveAttribute(
      "href",
      "/sessions/4",
    );
  });
});
