import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Route } from "wouter";
import { ApiError, api, type Of, type ProjectSummary } from "../lib/api";
import type { Ai, Measure, ScoreboardData, ScoreRow, Spot } from "../lib/scoreboard";
import { renderAt } from "../test/render";
import { Scoreboard } from "./Scoreboard";

const idle = { running: false, done: 0, total: 0, current: null, last: null, error: null };
vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      scoreboard: vi.fn(),
      projects: vi.fn(),
      startScan: vi.fn(),
      scanStatus: vi.fn(),
    },
  };
});
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

const of = (count: number, total: number): Of => ({ count, total });
const spot = (more: Partial<Spot>): Spot => ({
  session: 0,
  line_no: 5,
  turn: 1,
  rules: [],
  fair: true,
  ...more,
});
const measure = (all: Of, fair: Of, evidence: Spot[] = []): Measure => ({
  all,
  fair,
  enough: fair.total >= 5,
  evidence,
});
const none = measure(of(0, 0), of(0, 0));
const claude: Ai = { tool: "claude_code", name: "Claude Code", model: null, version: null };
const codex: Ai = { tool: "codex", name: "Codex", model: null, version: null };

const arrived = measure(of(212, 220), of(38, 40), [
  spot({ checked: 5 }),
  spot({ session: 1, line_no: 9, turn: 2, rules: ["R1", "R2"], checked: 5 }),
]);
const broke = measure(of(3, 41), of(2, 40), [
  spot({ line_no: 6, fair: false }),
  spot({ session: 1, line_no: 8, rules: ["R1"], found_by: "flag", fair: false }),
  spot({ session: 2, line_no: 30, turn: null, rules: ["R2"], found_by: "check" }),
]);
const lost = measure(of(1, 2), of(1, 2), [
  spot({ session: null, line_no: null, turn: null, rules: ["R3"], hand_off: "7K2F" }),
  spot({ session: 1, line_no: 1, hand_off: "8M3P" }),
]);
const row = (ai: Ai, sessions: number, parts: ScoreRow[] = []): ScoreRow => ({
  ...ai,
  sessions,
  arrived: none,
  broke: none,
  lost: none,
  parts,
});
const opus = { ...claude, model: "claude-opus-5-5" };
const board: ScoreboardData = {
  days: 90,
  project: null,
  least: 5,
  tools: [
    {
      ...row(claude, 41, [
        {
          ...row(opus, 41, [
            row({ ...opus, version: "2.1.330" }, 30),
            row({ ...opus, version: "unknown" }, 11),
          ]),
          arrived,
        },
      ]),
      arrived,
      broke,
      lost,
    },
    row(codex, 1, [
      row({ ...codex, model: "unknown" }, 1, [
        row({ ...codex, model: "unknown", version: "0.180.0" }, 1),
      ]),
    ]),
  ],
  comparisons: [],
  sessions: [
    {
      session_ref: 7,
      session_id: "s1",
      source_file: "C:\\Users\\T\\.claude\\s1.jsonl",
      project_path: "C:\\Projects\\Maple & Moss",
    },
    { session_ref: 8, session_id: "s2", source_file: "/t/s2.jsonl", project_path: "/p/Shop" },
    { session_ref: null, session_id: "s3", source_file: "/t/s3.jsonl", project_path: null },
  ],
};
const maple = { id: 3, name: "Maple & Moss", has_rules: true } as ProjectSummary;

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.startScan).mockResolvedValue({ started: true });
  vi.mocked(api.scanStatus).mockResolvedValue(idle);
  vi.mocked(api.projects).mockResolvedValue([maple]);
  vi.mocked(api.scoreboard).mockResolvedValue(board);
});

function show(path = "/scoreboard") {
  return renderAt(
    path,
    <Route path="/scoreboard/:days?/:project?">
      {(params) => <Scoreboard days={params.days} project={params.project} />}
    </Route>,
  );
}

const card = async (name: string) => {
  const heading = await screen.findByRole("heading", { level: 2, name });
  return heading.closest("li") as HTMLElement;
};
/** Opens a fold, as a click on its summary does. */
const unfold = (inside: HTMLElement, name: RegExp) => {
  const summaries = within(inside).getAllByText(name, { selector: "summary" });
  const details = summaries[0]?.closest("details") as HTMLDetailsElement;
  details.open = true;
  fireEvent(details, new Event("toggle"));
  return details;
};

describe("Scoreboard", () => {
  it("shows a card for each AI with counts out of totals, and no percentage", async () => {
    show();
    const first = await card("Claude Code");
    expect(within(first).getByText("212 of 220")).toBeInTheDocument();
    expect(within(first).getByText("Every rule arrived in 38 of 40 sessions.")).toBeInTheDocument();
    expect(within(first).getByText("3 of 41")).toBeInTheDocument();
    expect(
      within(first).getByText("Where a check was watching, it caught one in 2 of 40."),
    ).toBeInTheDocument();
    expect(screen.getByText(/the one you used most first\. This isn't a ranking\./)).toHaveRole(
      "status",
    );
    expect(document.body.textContent).not.toContain("%");
  });

  it("says what it takes when there's not enough, instead of a count", async () => {
    show();
    const first = await card("Claude Code");
    expect(within(first).getByText("Not enough yet")).toBeInTheDocument();
    expect(
      within(first).getByText("It takes 5 hand-offs with rules to bring. So far: 2."),
    ).toBeInTheDocument();
    expect(within(first).queryByText("1 of 2")).toBeNull();
    expect(within(await card("Codex")).getAllByText("Not enough yet")).toHaveLength(3);
  });

  it("leads from each number to its sessions, what went wrong first", async () => {
    show();
    const first = await card("Claude Code");
    const places = (fold: HTMLElement) =>
      within(fold)
        .getAllByRole("listitem")
        .map((item) => [
          item.textContent,
          within(item).queryByRole("link")?.getAttribute("href") ?? null,
        ]);
    expect(within(first).queryByRole("link")).toBeNull();
    // Screen readers hear which number it's behind.
    expect(within(first).getByText("See the 2 sessions").textContent).toBe(
      "See the 2 sessions: Rules that arrived, Claude Code",
    );
    const byRules = unfold(first, /^See the 2 sessions$/);
    expect(places(byRules)).toEqual([
      ["R1 and R2 didn't arrive as writtenShop · s2.jsonl · line 9 · turn 2", "/sessions/8/line/9"],
      ["All 5 rules arrivedMaple & Moss · s1.jsonl · line 5 · turn 1", "/sessions/7/line/5"],
    ]);
    const byBreaks = unfold(first, /^See the 3 sessions$/);
    expect(places(byBreaks)).toEqual([
      ["R1 broke: you flagged itShop · s2.jsonl · line 8 · turn 1", "/sessions/8/line/8"],
      // That session is gone, so there's nothing to open.
      ["R2 broke: a check caught its3.jsonl · line 30", null],
      [
        "No broken rule found, but no check was watchingMaple & Moss · s1.jsonl · line 6 · turn 1",
        "/sessions/7/line/6",
      ],
    ]);
    const byHandoffs = unfold(first, /^See the 2 hand-offs/);
    expect(places(byHandoffs)).toEqual([
      ["R3 got lostThe session isn't on this computer any more.", "/handoffs/7K2F"],
      ["Every rule came alongShop · s2.jsonl · line 1 · turn 1", "/handoffs/8M3P"],
    ]);
  });

  it("shows a long list bit by bit, and the keyboard goes on at what's new", async () => {
    const evidence = Array.from({ length: 45 }, (_, at) => spot({ line_no: at + 1, checked: 5 }));
    const [tool] = board.tools as [ScoreRow];
    const long = { ...tool, arrived: measure(of(225, 225), of(45, 45), evidence) };
    vi.mocked(api.scoreboard).mockResolvedValue({ ...board, tools: [long] });
    show();
    const fold = unfold(await card("Claude Code"), /^See the 1 session/);
    expect(within(fold).getAllByRole("listitem")).toHaveLength(20);
    fireEvent.click(within(fold).getByRole("button", { name: "Show 20 more of 25" }));
    const items = within(fold).getAllByRole("listitem");
    expect(items).toHaveLength(40);
    expect(items[20]).toHaveFocus();
    fireEvent.click(within(fold).getByRole("button", { name: "Show the last 5" }));
    expect(within(fold).getAllByRole("listitem")).toHaveLength(45);
    expect(within(fold).queryByRole("button")).toBeNull();
  });

  it("folds models and versions under their AI", async () => {
    show();
    const first = await card("Claude Code");
    expect(within(first).queryByText("claude-opus-5-5")).toBeNull();
    const models = unfold(first, /^By model and version \(1 model\)/);
    expect(
      within(models).getByRole("heading", { level: 3, name: "claude-opus-5-5" }),
    ).toBeInTheDocument();
    const versions = unfold(models, /^By version \(2\)/);
    const names = within(versions).getAllByRole("heading", { level: 4 });
    expect(names.map((one) => one.textContent)).toEqual(["Version 2.1.330", "Unknown version"]);
    // One version has the model's own numbers, so it isn't folded out again.
    const other = unfold(await card("Codex"), /^By model and version/);
    expect(within(other).getByText("Unknown model")).toBeInTheDocument();
    expect(within(other).getByText("1 session · Version 0.180.0")).toBeInTheDocument();
    expect(within(other).queryByText(/^By version/)).toBeNull();
  });

  it("points to a difference only when the engine says luck can't explain it", async () => {
    const pair = { first: claude, second: codex, first_fair: of(20, 40), second_fair: of(39, 40) };
    vi.mocked(api.scoreboard).mockResolvedValue({
      ...board,
      comparisons: [
        { ...pair, measure: "arrived", luck: 0.000001, better: "second" },
        { ...pair, measure: "broke", luck: 0.0001, better: null },
        {
          ...pair,
          first: opus,
          second: { ...codex, model: "gpt-6.2" },
          measure: "broke",
          luck: 0.6,
          better: null,
        },
      ],
    });
    show();
    const section = await screen.findByRole("region", { name: "Side by side" });
    const [differs, chance] = within(section).getAllByRole("listitem") as [
      HTMLElement,
      HTMLElement,
    ];
    expect(differs).toHaveTextContent(
      "Every rule arrived more often with Codex.Sessions where every rule arrived: Claude Code 20 of 40, Codex 39 of 40.If both were equally good, luck alone would give a difference this big less than once in 100.",
    );
    expect(chance).toHaveTextContent(/^No clear difference\..*It could be chance\.$/);
    const parts = unfold(section, /^Models and versions \(1\)$/);
    expect(parts).toHaveTextContent("Claude Code, claude-opus-5-5 20 of 40, Codex, gpt-6.2 39 of");
  });

  it("says when there's nothing to compare yet, and how it counts", async () => {
    show();
    expect(
      await screen.findByText(/^Not enough yet\. It takes two AIs with at least 5/),
    ).toBeInTheDocument();
    unfold(document.body, /^How this is counted$/);
    expect(screen.getByText(/^With fewer than 5 sessions/)).toBeInTheDocument();
  });

  it("keeps the period and the project in its address", async () => {
    const location = show("/scoreboard/30/3");
    await waitFor(() => expect(api.scoreboard).toHaveBeenCalledWith(30, 3));
    await screen.findByRole("option", { name: "Maple & Moss" });
    expect(screen.getByLabelText("Period")).toHaveValue("30");
    expect(screen.getByLabelText("Project")).toHaveValue("3");
    fireEvent.change(screen.getByLabelText("Period"), { target: { value: "365" } });
    await waitFor(() => expect(api.scoreboard).toHaveBeenCalledWith(365, 3));
    fireEvent.change(screen.getByLabelText("Project"), { target: { value: "" } });
    await waitFor(() => expect(api.scoreboard).toHaveBeenCalledWith(365, null));
    expect(location.history).toEqual(["/scoreboard/365/all"]);
  });

  it("looks at 90 days and every project when its address makes no sense", async () => {
    show("/scoreboard/abc/xyz");
    await waitFor(() => expect(api.scoreboard).toHaveBeenCalledWith(90, null));
  });

  it("says what's missing: rules, or a check watching", async () => {
    const [, unwatched] = board.tools as [ScoreRow, ScoreRow];
    vi.mocked(api.scoreboard).mockResolvedValue({ ...board, tools: [unwatched] });
    vi.mocked(api.projects).mockResolvedValue([{ ...maple, has_rules: false }]);
    show();
    expect(await screen.findByText(/^There are no rules here yet/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Pick a project" })).toHaveAttribute(
      "href",
      "/projects",
    );
  });

  it("leads to the project's rules when none has a check", async () => {
    const [, unwatched] = board.tools as [ScoreRow, ScoreRow];
    vi.mocked(api.scoreboard).mockResolvedValue({ ...board, tools: [unwatched] });
    show("/scoreboard/90/3");
    expect(await screen.findByText(/^No check was watching these sessions/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Open its rules" })).toHaveAttribute(
      "href",
      "/projects/3",
    );
  });

  it("is still reading at first, and then says there's nothing in that time", async () => {
    vi.mocked(api.scoreboard).mockResolvedValue({ ...board, tools: [], sessions: [] });
    let finish = (_: typeof idle) => {};
    vi.mocked(api.scanStatus).mockReturnValue(new Promise((resolve) => (finish = resolve)));
    show();
    await screen.findByTestId("grace");
    expect(screen.queryByText(/^No sessions in the last/)).toBeNull();
    finish(idle);
    expect(await screen.findByText(/^No sessions in the last 90 days\./)).toBeInTheDocument();
  });

  it("doesn't claim there's nothing after a check that failed", async () => {
    vi.mocked(api.scoreboard).mockResolvedValue({ ...board, tools: [], sessions: [] });
    vi.mocked(api.scanStatus).mockResolvedValue({ ...idle, error: "disk full" });
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent(/^I couldn't finish checking/);
    await waitFor(() => expect(screen.queryByTestId("grace")).toBeNull());
    expect(screen.queryByText(/^No sessions/)).toBeNull();
  });

  it.each([
    [
      new ApiError(404, '{"error":"Not found."}'),
      "I couldn't find that project. Pick another one.",
    ],
    [new Error("down"), /^I couldn't count that\. Your data is safe\./],
  ])("says when it couldn't load: %s", async (error, said) => {
    vi.mocked(api.scoreboard).mockRejectedValue(error);
    show("/scoreboard/90/9");
    expect(await screen.findByText(said)).toHaveRole("alert");
    expect(screen.getByLabelText("Project")).toHaveValue("9");
  });
});
