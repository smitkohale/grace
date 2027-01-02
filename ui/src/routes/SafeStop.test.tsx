import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError, api } from "../lib/api";
import { type Checkpoint, type SafeStopState, safeStop } from "../lib/safeStop";
import { renderWithQuery } from "../test/render";
import { SafeStop } from "./SafeStop";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: { ...actual.api, undoGroup: vi.fn(async () => []), openCodexHooks: vi.fn() },
  };
});
const DAY = 86_400_000;
const point = (n: number, more: Partial<Checkpoint> = {}): Checkpoint => ({
  id: `cp-${n}`,
  made_ms: Date.now() - n * DAY,
  reason: "session_start",
  branch: "main",
  ...more,
});
const quiet: SafeStopState = {
  on: true,
  unavailable: null,
  runs: [{ tool: "claude_code", state: "on" }],
  checkpoints: [],
  cut_off: null,
  asked: null,
  asked_in: null,
  missed: [],
};
const SWITCH = { name: "Keep a way back, with save points" };
const show = (state: Partial<SafeStopState> = {}) => {
  vi.spyOn(safeStop, "state").mockResolvedValue({ ...quiet, ...state });
  return renderWithQuery(<SafeStop id={7} />);
};

beforeEach(() => {
  vi.restoreAllMocks();
  vi.mocked(api.undoGroup).mockResolvedValue([]);
});

it("is off until you say yes, shows the change first, and has Undo", async () => {
  show({ on: false, runs: [] });
  const preview = vi.spyOn(safeStop, "preview").mockResolvedValue({
    on: true,
    summary: "Keep Maple & Moss's files as they are.",
    changes: [
      {
        file: "settings.local.json",
        path: "C:/p/.claude/settings.local.json",
        summary: "Add save points to Claude Code",
        before: null,
        after: "{}\n",
        optional: false,
      },
    ],
  });
  const set = vi
    .spyOn(safeStop, "set")
    .mockResolvedValue({ group_id: 8, changes: [], problem: null, checkpoint: point(0) });
  const off = await screen.findByRole("switch", SWITCH);
  expect(off).not.toBeChecked();
  expect(screen.getByText(/Turn on the switch above/)).toBeInTheDocument();

  fireEvent.click(off);
  expect(await screen.findByText("Add save points to Claude Code")).toBeInTheDocument();
  expect(preview).toHaveBeenCalledWith(7, true);
  expect(set).not.toHaveBeenCalled();
  vi.mocked(safeStop.state).mockResolvedValue({ ...quiet, checkpoints: [point(0)] });
  fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
  expect(await screen.findByText("Done. I made the first save point.")).toBeInTheDocument();
  expect(set).toHaveBeenCalledWith(7, true, []);
  expect(screen.getByRole("switch", SWITCH)).toBeChecked();

  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(8));
});

it("says plainly what a checkpoint leaves out", async () => {
  show();
  const heading = await screen.findByRole("heading", { name: "What a save point leaves out" });
  const section = heading.closest("section") as HTMLElement;
  for (const part of [/git ignores/, /\.env/, /100 MB/, /Other git projects/, /databases/])
    expect(within(section).getByText(part)).toBeVisible();
  expect(within(section).getByText(/isn't a backup/)).toBeVisible();
});

it("says why it can't work, instead of a switch that wouldn't", async () => {
  show({
    on: false,
    unavailable: "This folder isn't in a git project, so Grace can't make save points in it.",
  });
  expect(
    await screen.findByText(
      "This folder isn't in a git project, so Grace can't make save points in it.",
    ),
  ).toBeInTheDocument();
  expect(screen.queryByRole("switch")).toBeNull();
  expect(screen.queryByRole("button", { name: "Make a save point now" })).toBeNull();
});

it("names all three entries to trust in Codex, and says when it's done", async () => {
  show({ runs: [{ tool: "codex", state: "waiting" }] });
  expect(
    await screen.findByRole("heading", {
      name: "Press Trust in Codex, so I can make save points there",
    }),
  ).toBeVisible();
  for (const entry of [
    "“Saving your files with Grace”",
    "“Saving your files with Grace before a risky command”",
    "“Asking Grace whether you went back”",
  ])
    expect(screen.getByText(entry)).toBeVisible();
  vi.mocked(safeStop.state).mockResolvedValue({
    ...quiet,
    runs: [{ tool: "codex", state: "on" }],
  });
  expect(
    await screen.findByText(/^I make save points in Codex now/, undefined, { timeout: 6_000 }),
  ).toBeInTheDocument();
}, 10_000);

it("offers to add the hooks to an AI that doesn't have them", async () => {
  show({ runs: [{ tool: "codex", state: "off" }] });
  vi.spyOn(safeStop, "preview").mockResolvedValue({
    on: true,
    summary: "",
    changes: [
      {
        file: "hooks.json",
        path: "C:/.codex/hooks.json",
        summary: "Let Grace make save points in Codex",
        before: null,
        after: "{}",
        optional: false,
      },
    ],
  });
  const set = vi
    .spyOn(safeStop, "set")
    .mockResolvedValue({ group_id: 9, changes: [], checkpoint: null });
  expect(await screen.findByText("Let Grace make save points in Codex")).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Add save points to Codex" }));
  await waitFor(() => expect(set).toHaveBeenCalledWith(7, true, []));
});

it("lists the checkpoints, the older ones on request", async () => {
  const checkpoints = Array.from({ length: 12 }, (_, n) => point(n));
  checkpoints[1] = point(1, { reason: "risky_command", branch: null });
  show({ checkpoints });
  expect(await screen.findByText("Before a risky command")).toBeVisible();
  expect(screen.getAllByText("See what would change")).toHaveLength(8);
  expect(screen.getByRole("link", { name: /Before a risky command/ })).toHaveAttribute(
    "href",
    "/projects/7/safe-stop/cp-1",
  );
  fireEvent.click(screen.getByRole("button", { name: "Show all 12" }));
  expect(screen.getAllByText("See what would change")).toHaveLength(12);
});

it("makes a checkpoint now, and says when the newest has it all", async () => {
  show({ checkpoints: [point(1)] });
  const make = vi.spyOn(safeStop, "make").mockResolvedValue(point(0, { reason: "asked" }));
  const button = await screen.findByRole("button", { name: "Make a save point now" });
  fireEvent.click(button);
  expect(await screen.findByText(/^Done\. Your files are kept/)).toBeInTheDocument();
  make.mockResolvedValue(point(1));
  fireEvent.click(button);
  expect(await screen.findByText(/haven't changed since the newest/)).toBeInTheDocument();
  const why = "A merge has files in conflict.";
  make.mockRejectedValue(new ApiError(409, JSON.stringify({ error: why })));
  fireEvent.click(button);
  expect(await screen.findByRole("alert")).toHaveTextContent(why);
});

it("brings back what a cut-off restore left behind", async () => {
  show({
    checkpoints: [point(0, { reason: "before_restore" })],
    cut_off: { folders: ["C:/p/.git/grace/going-back"], bring_back: "cp-0" },
  });
  expect(await screen.findByRole("heading", { name: "Going back stopped partway" })).toBeVisible();
  expect(screen.getByRole("link", { name: "Bring them back" })).toHaveAttribute(
    "href",
    "/projects/7/safe-stop/cp-0",
  );
  // Some of it is in no checkpoint, so it stays and is still named.
  const settle = vi.spyOn(safeStop, "settle").mockResolvedValue({
    ...quiet,
    cut_off: { folders: ["C:/p/.git/grace/going-back"], bring_back: null },
  });
  fireEvent.click(screen.getByRole("button", { name: "Nothing is missing" }));
  expect(await screen.findByText(/aren't in any save point, so I keep them/)).toBeVisible();
  expect(settle).toHaveBeenCalledWith(7);
  expect(screen.queryByRole("link", { name: "Bring them back" })).toBeNull();
  expect(screen.getByText("C:/p/.git/grace/going-back")).toBeVisible();
});

it("shows what an AI asked, in its own words, with the checkpoint from before", async () => {
  const state = {
    checkpoints: [point(0, { reason: "asked" }), point(1, { reason: "risky_command" }), point(2)],
    asked: {
      at: new Date().toISOString(),
      ai: "codex" as const,
      tool_use_id: null,
      checkpoint: "cp-0",
      text: "The migration deleted rows.",
    },
  };
  show(state);
  expect(await screen.findByText("Codex says: “The migration deleted rows.”")).toBeVisible();
  expect(screen.getByText(/It can't go back by itself/)).toBeVisible();
  expect(screen.getByRole("link", { name: "Look at the save point from before" })).toHaveAttribute(
    "href",
    "/projects/7/safe-stop/cp-1",
  );
  const dismiss = vi.spyOn(safeStop, "dismiss").mockResolvedValue(quiet);
  fireEvent.click(screen.getByRole("button", { name: "I don't need it" }));
  await waitFor(() => expect(screen.queryByText(/asks you to step in/)).toBeNull());
  expect(dismiss).toHaveBeenCalledWith(7);
});

it("offers no checkpoint of this folder when the AI asked from a worktree", async () => {
  show({
    checkpoints: [point(1), point(2)],
    asked: {
      at: new Date().toISOString(),
      ai: "claude_code",
      tool_use_id: null,
      checkpoint: "cp-in-the-worktree",
      text: null,
    },
    asked_in: "C:/p/.claude/worktrees/side",
  });
  expect(await screen.findByText("C:/p/.claude/worktrees/side")).toBeVisible();
  expect(screen.queryByRole("link", { name: "Look at the save point from before" })).toBeNull();
  expect(screen.getByRole("button", { name: "I don't need it" })).toBeVisible();
});

it("says when there was no checkpoint, and why", async () => {
  const note = {
    at: "2027-01-01T08:00:00.000Z",
    ai: "claude_code" as const,
    checkpoint: null,
    text: "It took longer than 2 seconds.",
  };
  show({
    missed: [
      { ...note, tool_use_id: "t1" },
      { ...note, tool_use_id: null },
    ],
  });
  expect(
    await screen.findByRole("heading", {
      name: "2 times in the last 7 days, I made no save point",
    }),
  ).toBeVisible();
  expect(screen.getByText("Before a command in Claude Code")).toBeInTheDocument();
  expect(screen.getByText("At the start of a Claude Code chat")).toBeInTheDocument();
  expect(screen.getAllByText("It took longer than 2 seconds.")).toHaveLength(2);
});

it("says so when it can't check, and tries again", async () => {
  const state = vi.spyOn(safeStop, "state").mockRejectedValue(new Error("no"));
  renderWithQuery(<SafeStop id={7} />);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "I couldn't check your save points here.",
  );
  state.mockResolvedValue(quiet);
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByRole("switch", SWITCH)).toBeChecked();
});
