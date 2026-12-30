import { screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { api, type OverviewItem } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { ProjectOverview } from "./ProjectOverview";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      overview: vi.fn(),
      brief: vi.fn(async () => ({ on: true, text: null })),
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

const at = (daysAgo: number, hour: number) => {
  const now = new Date();
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() - daysAgo, hour).toISOString();
};
const day = (daysAgo: number) => {
  const local = new Date(at(daysAgo, 12));
  const two = (n: number) => String(n).padStart(2, "0");
  return `${local.getFullYear()}-${two(local.getMonth() + 1)}-${two(local.getDate())}`;
};
const source = (line_no: number) => ({ session_ref: 3, line_no, turn: null });

const items: OverviewItem[] = [
  {
    at: at(0, 0),
    kind: "session",
    session_ref: 3,
    tool: "claude_code",
    title: "Fix the sprite sheet",
    last_prompt: "Now add a test",
    duration_ms: 40 * 60_000,
    files_changed: 3,
  },
  {
    at: at(1, 16),
    kind: "handoff",
    mark: "7K2F",
    from: "claude_code",
    to: "codex",
    source: source(9),
    note: "whole",
    got: {
      rules: { arrived: 5, unsure: 0, of: 5 },
      decisions: { arrived: 0, unsure: 0, of: 0 },
    },
  },
  {
    at: at(1, 15),
    kind: "handoff",
    mark: "9A4C",
    from: "codex",
    to: "claude_code",
    source: source(7),
    note: "whole",
    got: null,
  },
  { at: at(1, 14), kind: "context_change", change: "compaction", source: source(11) },
  { at: at(1, 13), kind: "problem", incident_id: 4, rule_id: "R1", rule_text: "Use pnpm." },
  { at: at(1, 12), kind: "task_done", text: "Fix the loader", source: source(9) },
  { at: at(1, 11), kind: "task_done", text: "Call the café", source: null },
  { at: at(1, 10), kind: "task_added", task_id: 1, text: "Call the café" },
  { at: day(1), kind: "decision", id: "D1", text: "Sell loose-leaf only." },
  {
    at: at(3, 9),
    kind: "session",
    session_ref: 2,
    tool: "claude_code",
    title: null,
    last_prompt: null,
    duration_ms: 3 * 86_400_000,
    files_changed: 1,
  },
];

it("shows the last 7 days by day, each line linked to where it came from", async () => {
  vi.mocked(api.overview).mockResolvedValue({
    project: { id: 7, name: "Maple & Moss", path: "C:/p" },
    from: at(7, 12),
    items,
  });
  renderWithQuery(<ProjectOverview id={7} />);
  const today = within(await screen.findByRole("region", { name: "Today" }));
  expect(
    await screen.findByRole("switch", { name: "Tell new sessions where you left off" }),
  ).toBeChecked();
  expect(
    today.getByRole("link", { name: "Worked on “Fix the sprite sheet” in Claude Code" }),
  ).toHaveAttribute("href", "/sessions/3");
  expect(today.getByText("40 min · 3 files changed")).toBeInTheDocument();

  const yesterday = within(screen.getByRole("region", { name: "Yesterday" }));
  const rows = yesterday
    .getAllByRole("listitem")
    .map((row) => row.querySelector("[data-what]")?.textContent);
  expect(rows).toEqual([
    "Handed off to Codex with 5 of 5 rules and your note",
    "Handed off to Claude Code. It hasn't answered yet.",
    "Context compacted",
    "R1 was broken: “Use pnpm.”",
    "Finished “Fix the loader”",
    "You finished “Call the café”",
    "You added the task “Call the café”",
    "Decided: Sell loose-leaf only. (D1)",
  ]);
  const href = (name: string) => yesterday.getByRole("link", { name }).getAttribute("href");
  expect(href("Handed off to Codex with 5 of 5 rules and your note")).toBe("/handoffs/7K2F");
  expect(href("Context compacted")).toBe("/sessions/3/line/11");
  expect(href("R1 was broken: “Use pnpm.”")).toBe("/problems/4");
  expect(href("Finished “Fix the loader”")).toBe("/sessions/3/line/9");
  // A decision has a day but no time.
  const decided = yesterday.getByText(/^Decided/).closest("li");
  expect(decided?.querySelector("time")).toBeNull();
  expect(yesterday.getAllByRole("listitem")[0]?.querySelector("time")).not.toBeNull();

  expect(
    screen.getByRole("link", { name: "Worked on “Untitled session” in Claude Code" }),
  ).toHaveAttribute("href", "/sessions/2");
  // Left open for days, its length says nothing.
  expect(screen.getByText("1 file changed")).toBeInTheDocument();
});
