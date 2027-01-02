import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  ApiError,
  api,
  type QuickNow,
  type QuickPlan,
  type QuickResult,
  type Reader,
} from "../lib/api";
import { copyText } from "../lib/copy";
import { renderWithQuery } from "../test/render";
import { QuickCheck } from "./QuickCheck";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      projects: vi.fn(),
      projectRules: vi.fn(),
      tools: vi.fn(),
      quickPlan: vi.fn(),
      quickAsk: vi.fn(),
      quickNow: vi.fn(),
      quickStop: vi.fn(),
      quickEarlier: vi.fn(),
    },
  };
});
vi.mock("../lib/copy", () => ({ copyText: vi.fn(async () => true), pasteKeys: () => "Ctrl+V" }));
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const chat = { id: 3, session_id: "s-3", title: "Wire up the build" };
const plan: QuickPlan = {
  ai: "claude_code",
  session: chat,
  prompt: "1. Which rule covers npm?",
  cost: { sentence: "About 20,700 tokens: 20,500 for your chat so far." },
  token: "t-1",
};
const base = { ai: "claude_code" as const, session: chat, started_at: ago(1) };
const asking: QuickNow = { ...base, ended_at: null, state: "asking", stopping: false };
const result: QuickResult = {
  ai: "claude_code",
  answers: [
    { question: { rule_id: "R1", text: "Which rule covers `npm`?" }, mark: "right", said: "R1" },
    {
      question: { rule_id: "R2", text: "Which rule covers migrations/?" },
      mark: "didnt_know",
      said: "I don't see one.",
    },
  ],
  right: 1,
  missed: ["R2"],
  counts: true,
  tokens: 20_912,
};
const done = (more: Partial<QuickResult> = {}, session: typeof chat | null = chat): QuickNow => ({
  ...base,
  session,
  ended_at: ago(0),
  state: "done",
  result: { ...result, ...more },
});
const reader = (tool: "claude_code" | "codex", name: string): Reader => ({
  tool,
  name,
  found: true,
  folder: "C:/x",
  on: true,
  offer: false,
  compressed: 0,
});
const going = (now: QuickNow | null) =>
  vi.mocked(api.quickNow).mockResolvedValue({ now, offer: null });

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.projects).mockResolvedValue([
    {
      id: 7,
      name: "Maple & Moss",
      path: "C:/p/maple",
      exists: true,
      has_rules: true,
      rules: 2,
      sessions: 1,
      last_active_at: null,
      last_tool: "codex",
    },
  ]);
  const rule = (id: string, text: string) => ({ id, text, pinned: false, applies_to: [] });
  vi.mocked(api.projectRules).mockResolvedValue({
    has_rules: true,
    rules: [rule("R1", "Use pnpm, never npm."), rule("R2", "Never edit files in migrations/.")],
    decisions: [],
    suggested: [],
  } as unknown as Awaited<ReturnType<typeof api.projectRules>>);
  vi.mocked(api.tools).mockResolvedValue([
    reader("claude_code", "Claude Code"),
    reader("codex", "Codex"),
  ]);
  vi.mocked(api.quickPlan).mockResolvedValue(plan);
  vi.mocked(api.quickAsk).mockResolvedValue(asking);
  vi.mocked(api.quickStop).mockResolvedValue({ ...asking, stopping: true });
  vi.mocked(api.quickEarlier).mockResolvedValue([]);
  going(null);
});

const show = () => renderWithQuery(<QuickCheck id={7} />);
const button = (name: string) => screen.findByRole("button", { name });

describe("QuickCheck", () => {
  it("shows the cost and the exact question first, and asks after a yes", async () => {
    show();
    expect(
      await screen.findByText(`${plan.cost.sentence} A token is a piece of a word.`),
    ).toBeInTheDocument();
    expect(screen.getByText(plan.prompt)).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: /In a copy of “Wire up the build”/ })).toBeChecked();
    expect(screen.getByRole("radio", { name: "Claude Code" })).toBeChecked();
    expect(screen.getByRole("link", { name: "Not now" })).toHaveAttribute("href", "/projects/7");
    expect(api.quickAsk).not.toHaveBeenCalled();
    await waitFor(() => expect(document.title).toBe("Quick check: Maple & Moss · Grace"));

    fireEvent.click(await button("Ask now"));
    const status = await screen.findByText("Claude Code is answering.");
    expect(api.quickAsk).toHaveBeenCalledWith(7, {}, "t-1");
    await waitFor(() => expect(document.activeElement).toContainElement(status));
  });

  it("asks where and whom the person picks", async () => {
    show();
    fireEvent.click(await screen.findByRole("radio", { name: /In a new chat/ }));
    await waitFor(() =>
      expect(api.quickPlan).toHaveBeenLastCalledWith(7, { ai: "codex", new_chat: true }),
    );
    fireEvent.click(screen.getByRole("radio", { name: "Claude Code" }));
    const wanted = { ai: "claude_code", new_chat: true };
    await waitFor(() => expect(api.quickPlan).toHaveBeenLastCalledWith(7, wanted));
    fireEvent.click(await button("Ask now"));
    await waitFor(() => expect(api.quickAsk).toHaveBeenCalledWith(7, wanted, "t-1"));
  });

  it("says what's missing instead of a button that can't work", async () => {
    vi.mocked(api.quickPlan).mockRejectedValue(
      new ApiError(
        400,
        JSON.stringify({ error: "Grace couldn't find the `claude` command on this computer." }),
      ),
    );
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent("couldn't find the `claude`");
    expect(screen.queryByRole("button", { name: "Ask now" })).not.toBeInTheDocument();

    // Once it's installed.
    vi.mocked(api.quickPlan).mockResolvedValue(plan);
    fireEvent.click(await button("Try again"));
    expect(await button("Ask now")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("shows the new cost when something changed after it was shown", async () => {
    vi.mocked(api.quickAsk).mockRejectedValueOnce(new ApiError(409, "changed"));
    show();
    const ask = await button("Ask now");
    vi.mocked(api.quickPlan).mockResolvedValue({
      ...plan,
      cost: { sentence: "About 30,000 tokens." },
      token: "t-2",
    });
    fireEvent.click(ask);
    expect(await screen.findByText(/^About 30,000 tokens\./)).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("I asked nothing");
    fireEvent.click(ask);
    await waitFor(() => expect(api.quickAsk).toHaveBeenLastCalledWith(7, {}, "t-2"));
  });

  it("stops a running check", async () => {
    going(asking);
    show();
    fireEvent.click(await button("Stop"));
    expect(await button("Stopping…")).toHaveAttribute("aria-busy", "true");
    expect(api.quickStop).toHaveBeenCalledTimes(1);
  });

  it("names the missed rules, keeps the AI's words apart, and copies a reminder", async () => {
    going(done());
    show();
    expect(
      await screen.findByText("Claude Code knew 1 of 2 rules. It missed R2."),
    ).toBeInTheDocument();
    expect(screen.getByText(/It took 20,912 tokens\./)).toBeInTheDocument();
    const answers = within(screen.getByRole("region", { name: "Rule by rule" }));
    expect(answers.getByText("Which rule covers npm?")).toBeInTheDocument();
    expect(answers.getByText("Right")).toBeInTheDocument();
    expect(answers.getByText("Didn't know")).toBeInTheDocument();
    expect(answers.getAllByText("Model opinion")).toHaveLength(2);

    const copy = await button("Copy the missed rule");
    await waitFor(() => expect(copy).toBeEnabled());
    fireEvent.click(copy);
    expect(await screen.findByText(/^Copied\. .*Ctrl\+V/)).toBeInTheDocument();
    expect(copyText).toHaveBeenCalledWith(
      "Please keep to these project rules from now on:\n- [R2] Never edit files in migrations/.",
    );

    fireEvent.click(screen.getByRole("button", { name: "Ask again" }));
    expect(await button("Ask now")).toBeInTheDocument();
  });

  it("leads to the delivery check when a new chat missed a rule", async () => {
    going(done({}, null));
    show();
    const link = await screen.findByRole("link", { name: "See whether they arrived" });
    expect(link).toHaveAttribute("href", "/projects/7");
    expect(screen.queryByRole("button", { name: /^Copy/ })).not.toBeInTheDocument();
  });

  it("says when it knew everything, and when the check doesn't count", async () => {
    going(done({ missed: [], right: 2 }));
    const { unmount } = show();
    expect(await screen.findByText(/knew all 2 rules I asked about/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Copy/ })).not.toBeInTheDocument();
    unmount();
    going(done({ counts: false }));
    show();
    expect(await screen.findByText(/this check doesn't count/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Copy/ })).not.toBeInTheDocument();
  });

  it("says what a stopped or failed check left behind", async () => {
    const ended = { ...base, ended_at: ago(0) };
    going({ ...ended, state: "stopped" });
    const { unmount } = show();
    expect(await screen.findByText("You stopped it.")).toBeInTheDocument();
    expect(screen.getByText(/may have used some tokens/)).toBeInTheDocument();
    unmount();
    going({ ...ended, state: "failed", why: "Claude Code didn't answer" });
    show();
    expect(await screen.findByText("The check didn't work.")).toBeInTheDocument();
    expect(screen.getByText("Claude Code didn't answer")).toBeInTheDocument();
  });

  it("keeps an old result among the earlier ones", async () => {
    going({ ...done(), ended_at: ago(90) });
    vi.mocked(api.quickEarlier).mockResolvedValue([
      {
        id: 2,
        ai: "codex",
        session_id: null,
        asked_at: ago(120),
        asked: 2,
        knew: 2,
        missed: [],
        counts: true,
      },
      {
        id: 1,
        ai: "claude_code",
        session_id: "s-3",
        asked_at: ago(180),
        asked: 2,
        knew: 0,
        missed: ["R2", "R1"],
        counts: true,
      },
    ]);
    show();
    expect(await button("Ask now")).toBeInTheDocument();
    expect(screen.getByText("Codex knew all 2 rules.")).toBeInTheDocument();
    expect(screen.getByText("Claude Code knew 0 of 2. It missed R1 and R2.")).toBeInTheDocument();
  });
});
