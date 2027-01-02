import { fireEvent, screen, waitFor } from "@testing-library/react";
import type { ReactElement } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type ScanJob } from "../lib/api";
import { Home } from "../routes/Home";
import { Problems } from "../routes/Problems";
import { ProjectOverview } from "../routes/ProjectOverview";
import { Projects } from "../routes/Projects";
import { ProjectTasks } from "../routes/ProjectTasks";
import { Sessions } from "../routes/Sessions";
import { YourRules } from "../routes/YourRules";
import { t } from "../strings/en";
import { renderWithQuery } from "../test/render";

// Every page, with nothing to show.
vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      startScan: vi.fn(),
      scanStatus: vi.fn(),
      home: vi.fn(async () => ({ cards: [], needs_a_look: [], all_reached_today: false })),
      sessions: vi.fn(async () => []),
      projects: vi.fn(async () => []),
      incidents: vi.fn(async () => []),
      overview: vi.fn(async () => ({ items: [] })),
      brief: vi.fn(async () => ({ on: true, text: null })),
      tasks: vi.fn(async () => ({ yours: [], sessions: [] })),
    },
  };
});
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

const worked: ScanJob = {
  running: false,
  done: 0,
  total: 0,
  current: null,
  last: null,
  error: null,
};
const failed: ScanJob = { ...worked, error: "couldn't open grace.db: disk I/O error" };
const unfinished =
  "I couldn't finish checking your sessions, so what you see here may be out of date. Your data is safe.";

beforeEach(() => {
  vi.mocked(api.startScan).mockReset().mockResolvedValue({ started: true });
  vi.mocked(api.scanStatus).mockReset().mockResolvedValue(worked);
});

// Every page that checks your sessions, and what it says when there's nothing.
const claude = [t.toolNames.claude_code];
const pages: [string, ReactElement, string][] = [
  ["Home", <Home key="home" />, t.home.empty(claude)],
  ["Sessions", <Sessions key="sessions" />, t.sessions.empty(claude)],
  ["Projects", <Projects key="projects" />, t.projects.empty(claude)],
  ["Problems", <Problems key="problems" />, t.problems.empty],
  ["Overview", <ProjectOverview key="overview" id={7} />, t.overview.empty],
  ["Tasks", <ProjectTasks key="tasks" id={7} />, t.tasks.noLists],
  ["Your rules", <YourRules key="rules" />, t.rules.noProjects(claude)],
];

describe.each(pages)("%s", (_name, page, nothing) => {
  it("says there's nothing when a check worked", async () => {
    renderWithQuery(page);
    expect(await screen.findByText(nothing)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("says when a check failed, instead of that there's nothing", async () => {
    vi.mocked(api.scanStatus).mockResolvedValue(failed);
    renderWithQuery(page);
    expect(await screen.findByRole("alert")).toHaveTextContent(unfinished);
    expect(screen.getByText(/disk I\/O error/)).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByText(nothing)).toBeNull());
    expect(screen.queryByText(/^0 /)).toBeNull();
  });
});

describe("a failed check", () => {
  it("says when rules couldn't be read, and why", async () => {
    const errors = ["Maple & Moss: keep.toml has a mistake on line 3"];
    vi.mocked(api.scanStatus).mockResolvedValue({ ...worked, found: { breaks: 0, errors } });
    renderWithQuery(<Problems />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't look for broken rules everywhere, so one could be missing here. Your data is safe.",
    );
    expect(screen.getByText(/keep\.toml has a mistake/)).toBeInTheDocument();
    expect(screen.queryByText(t.problems.empty)).toBeNull();
  });

  it("goes away once trying again works", async () => {
    vi.mocked(api.scanStatus).mockResolvedValueOnce(failed);
    renderWithQuery(<Problems />);
    fireEvent.click(await screen.findByRole("button", { name: "Try again" }));
    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(await screen.findByText(t.problems.empty)).toBeInTheDocument();
    expect(api.startScan).toHaveBeenCalledTimes(2);
  });

  it("stays while trying again, and is read out again if that fails", async () => {
    let finish = (_: ScanJob) => {};
    vi.mocked(api.scanStatus)
      .mockResolvedValueOnce(failed)
      .mockImplementationOnce(() => new Promise((resolve) => (finish = resolve)));
    renderWithQuery(<Problems />);
    const first = await screen.findByRole("alert");
    const again = screen.getByRole("button", { name: "Try again" });
    again.focus();
    fireEvent.click(again);
    await waitFor(() => expect(api.scanStatus).toHaveBeenCalledTimes(2));
    expect(screen.getByRole("alert")).toBe(first);
    expect(again).toHaveAttribute("aria-busy", "true");

    finish(failed);
    // Screen readers read an alert when it's added, not when it stays.
    await waitFor(() => expect(screen.getByRole("alert")).not.toBe(first));
    expect(screen.getByRole("alert")).toHaveTextContent(unfinished);
    expect(again).toHaveFocus();
    expect(again).toHaveAttribute("aria-busy", "false");
  });

  it("names a tool whose sessions can't be read", async () => {
    const report = {
      sessions_found: 0,
      parsed: 0,
      skipped: 0,
      removed: 0,
      events_added: 0,
      unknown: {},
      errors: ["maple/session.jsonl: Access is denied."],
      unread: [
        { tool: "claude_code" as const, why: "couldn't list C:\\x: Access is denied." },
        { tool: "claude_code" as const, why: "couldn't list C:\\y: Not ready." },
      ],
      duration_ms: 1,
    };
    vi.mocked(api.scanStatus).mockResolvedValue({ ...worked, last: report });
    renderWithQuery(<Sessions />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't read all of Claude Code's session files, so what you see here may be out of date. Your data is safe.",
    );
    expect(screen.getByText(/Access is denied.*Not ready/)).toBeInTheDocument();
    expect(screen.queryByText(/The rest are up to date/)).toBeNull();
  });

  it("says when Grace's engine doesn't answer", async () => {
    vi.mocked(api.startScan).mockRejectedValue(new TypeError("Failed to fetch"));
    renderWithQuery(<Projects />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I can't reach Grace's engine right now. Your data is safe. Try again in a moment.",
    );
    expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
  });
});
