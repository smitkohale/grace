import { screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type HomeData, type ResumeCard } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { Home } from "./Home";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      home: vi.fn(),
      uncommitted: vi.fn(),
      startScan: vi.fn(async () => ({ started: true })),
      scanStatus: vi.fn(async () => ({
        running: false,
        done: 0,
        total: 0,
        current: null,
        last: null,
        error: null,
      })),
    },
  };
});
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();

const maple: ResumeCard = {
  project: { id: 7, name: "Maple & Moss", path: "C:/p/maple" },
  last_session: {
    session_ref: 3,
    session_id: "s-3",
    tool: "claude_code",
    title: null,
    started_at: ago(140),
    last_active_at: ago(120),
    duration_ms: 20 * 60_000,
    turns: 4,
  },
  last_asked: { text: "Now add a test", at: { session_ref: 3, line_no: 13, turn: 2 } },
  files_changed: {
    total: 7,
    recent: [
      { path: "src/loader.rs", edits: 2, at: { session_ref: 3, line_no: 11, turn: 1 } },
      { path: "README.md", edits: 1, at: { session_ref: 3, line_no: 12, turn: 1 } },
    ],
  },
  open_tasks: [
    { text: "Fix the loader", status: "in_progress", at: { session_ref: 3, line_no: 9, turn: 1 } },
    { text: "Add a test", status: "pending", at: { session_ref: 3, line_no: 9, turn: 1 } },
  ],
  your_tasks: [
    {
      id: 1,
      project_path: "C:/p/maple",
      text: "Call the café",
      created_at: ago(30),
      done_at: null,
    },
  ],
  open_problems: [],
  uncommitted: null,
  next_step: { kind: "task", text: "Fix the loader", at: { session_ref: 3, line_no: 9, turn: 1 } },
};

const fern: ResumeCard = {
  ...maple,
  project: { id: 8, name: "Fern", path: "C:/p/fern" },
  last_asked: null,
  files_changed: { total: 0, recent: [] },
  open_tasks: [],
  your_tasks: [],
  open_problems: [
    { incident_id: 4, rule_id: "R1", rule_text: "Use pnpm, never npm.", opened_at: ago(10) },
  ],
  next_step: { kind: "problem", incident_id: 4, rule_id: "R1", rule_text: "Use pnpm, never npm." },
};

function home(data: Partial<HomeData>) {
  vi.mocked(api.home).mockResolvedValue({
    needs_a_look: [],
    all_reached_today: false,
    cards: [maple, fern],
    ...data,
  });
}

beforeEach(() => {
  home({});
  vi.mocked(api.uncommitted).mockResolvedValue(null);
});

describe("Home", () => {
  it("greets you with today's status", async () => {
    home({ all_reached_today: true });
    renderWithQuery(<Home />);
    expect(await screen.findByText("All rules reached your AIs today.")).toBeInTheDocument();
    expect(api.home).toHaveBeenLastCalledWith(expect.any(Number));
    expect(screen.getAllByTestId("grace")).toHaveLength(1);
  });

  it("names each thing that needs a look, linked to where to look", async () => {
    const at = { session_ref: 3, line_no: 17, turn: null };
    const maple = { project_id: 7, project: "Maple & Moss", at };
    const lost = (...ids: string[]) =>
      ids.map((rule_id) => ({ rule_id, rule_text: "Use pnpm, never npm." }));
    home({
      needs_a_look: [
        {
          kind: "problem",
          incident_id: 4,
          rule_id: "R1",
          rule_text: "Use pnpm, never npm.",
          project_id: 8,
          project: "Fern",
        },
        { kind: "lost", rules: lost("R2"), change: "session_start", ...maple },
        { kind: "lost", rules: lost("R1", "R2", "R3"), change: "compaction", ...maple },
        { kind: "lost", rules: lost("R1", "R2", "R3", "R4"), change: "resume", ...maple },
      ],
    });
    renderWithQuery(<Home />);
    expect(await screen.findByText("4 things need a look.")).toBeInTheDocument();
    const links = within(screen.getByRole("list", { name: "What needs a look" }));
    const hrefs = links
      .getAllByRole("link")
      .map((link) => [link.textContent, link.getAttribute("href")]);
    expect(hrefs).toEqual([
      ["R1 was broken in Fern.", "/problems/4"],
      ["R2 didn't load when the session started in Maple & Moss.", "/projects/7"],
      ["R1, R2 and R3 were lost after a compaction in Maple & Moss.", "/projects/7"],
      ["4 rules were lost when the session resumed in Maple & Moss.", "/projects/7"],
    ]);
  });

  it("leaves out the turns when you typed nothing in the last session", async () => {
    const last_session = { ...maple.last_session, turns: 0 };
    home({ cards: [{ ...maple, last_session, last_asked: null }] });
    renderWithQuery(<Home />);
    expect(await screen.findByText("Claude Code · 2 hours ago · 20 min")).toBeInTheDocument();
  });

  it("shows a card per project with where you left off and one next step", async () => {
    renderWithQuery(<Home />);
    const card = await screen.findByRole("region", { name: "Maple & Moss" });
    const inCard = within(card);
    expect(inCard.getByText(/Claude Code · 2 hours ago · 20 min · 4 turns/)).toBeInTheDocument();
    expect(inCard.getByRole("link", { name: "“Now add a test”" })).toHaveAttribute(
      "href",
      "/sessions/3/line/13",
    );
    expect(inCard.getByText("src/loader.rs")).toBeInTheDocument();
    expect(inCard.getByText("and 5 more")).toBeInTheDocument();
    expect(inCard.getByRole("link", { name: "Fix the loader" })).toHaveAttribute(
      "href",
      "/sessions/3/line/9",
    );
    expect(inCard.getByText("In progress")).toBeInTheDocument();
    expect(inCard.getByText("Call the café")).toBeInTheDocument();
    expect(inCard.getByText("Carry on with “Fix the loader”.")).toBeInTheDocument();
    expect(inCard.getByRole("link", { name: "Open project Maple & Moss" })).toHaveAttribute(
      "href",
      "/projects/7/overview",
    );
    expect(inCard.getByRole("link", { name: "Open the session" })).toHaveAttribute(
      "href",
      "/sessions/3/line/9",
    );
  });

  it("makes uncommitted files the next step when no task is in progress", async () => {
    const idle: ResumeCard = {
      ...maple,
      open_tasks: [],
      next_step: {
        kind: "last_asked",
        text: "Now add a test",
        at: { session_ref: 3, line_no: 13, turn: 2 },
      },
    };
    vi.mocked(api.uncommitted).mockResolvedValue({
      files: [
        { path: "README.md", change: "modified" },
        { path: "src/loader.rs", change: "modified" },
      ],
    });
    home({ cards: [idle] });
    renderWithQuery(<Home />);
    expect(
      await screen.findByText("Review the 2 uncommitted files, then commit them."),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Pick up from what you last asked/)).not.toBeInTheDocument();
  });

  it("keeps a task in progress as the next step over uncommitted files", async () => {
    vi.mocked(api.uncommitted).mockResolvedValue({
      files: [{ path: "README.md", change: "modified" }],
    });
    home({ cards: [maple] });
    renderWithQuery(<Home />);
    expect(await screen.findByText("1 file isn't committed yet.")).toBeInTheDocument();
    expect(screen.getByText("Carry on with “Fix the loader”.")).toBeInTheDocument();
  });

  it("makes an open problem the next step, linked to why it broke", async () => {
    renderWithQuery(<Home />);
    const card = within(await screen.findByRole("region", { name: "Fern" }));
    expect(card.getByText("R1 Use pnpm, never npm.")).toHaveAttribute("href", "/problems/4");
    expect(card.getByRole("link", { name: "See why R1 broke" })).toHaveAttribute(
      "href",
      "/problems/4",
    );
  });

  it("teaches the next step when there's nothing yet", async () => {
    home({ cards: [] });
    renderWithQuery(<Home />);
    expect(
      await screen.findByText(
        "No sessions in the last 30 days. Start a chat in Claude Code and I'll pick it up.",
      ),
    ).toBeInTheDocument();
    expect(screen.getAllByTestId("grace")).toHaveLength(1);
  });

  it("says it's still reading during the first scan, not that there's nothing", async () => {
    vi.mocked(api.scanStatus).mockResolvedValueOnce({
      running: true,
      done: 3,
      total: 90,
      current: null,
      last: null,
      error: null,
    });
    home({ cards: [] });
    renderWithQuery(<Home />);
    expect(await screen.findByText("Reading your Claude Code sessions…")).toBeInTheDocument();
    expect(await screen.findByText(/No sessions in the last 30 days/)).toBeInTheDocument();
    expect(screen.queryByText("Reading your Claude Code sessions…")).not.toBeInTheDocument();
  });

  it("promises nothing after a failed check, but keeps what it knows", async () => {
    const failed = {
      running: false,
      done: 0,
      total: 0,
      current: null,
      last: null,
      error: "disk I/O error",
    };
    vi.mocked(api.scanStatus).mockResolvedValueOnce(failed);
    home({ all_reached_today: true });
    const { unmount } = renderWithQuery(<Home />);
    expect(await screen.findByRole("alert")).toHaveTextContent(/^I couldn't finish checking/);
    expect(await screen.findByText("“Now add a test”")).toBeInTheDocument();
    expect(screen.queryByText("All rules reached your AIs today.")).toBeNull();
    unmount();

    const rules = [{ rule_id: "R2", rule_text: "Never edit files in migrations/." }];
    const at = { session_ref: 3, line_no: 17, turn: null };
    vi.mocked(api.scanStatus).mockResolvedValueOnce(failed);
    home({
      needs_a_look: [
        { kind: "lost", rules, change: "compaction", project_id: 7, project: "Maple & Moss", at },
      ],
    });
    renderWithQuery(<Home />);
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(await screen.findByText("1 thing needs a look.")).toBeInTheDocument();
  });

  it("keeps Grace out of the way of an error", async () => {
    vi.mocked(api.home).mockRejectedValue(new Error("offline"));
    renderWithQuery(<Home />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't load where you left off. Your data is safe. Try again in a moment.",
    );
    expect(screen.queryByTestId("grace")).not.toBeInTheDocument();
  });
});
