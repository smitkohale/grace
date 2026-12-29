import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { ProjectPage } from "./ProjectPage";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      projects: vi.fn(),
      projectRules: vi.fn(),
      projectManifest: vi.fn(),
      connectPreview: vi.fn(),
      updateRule: vi.fn(async () => ({
        id: "R1",
        text: "Use pnpm, never npm.",
        pinned: true,
        applies_to: [],
      })),
      addRule: vi.fn(),
      overview: vi.fn(),
      tasks: vi.fn(),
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

beforeEach(() => {
  vi.mocked(api.projects).mockResolvedValue([
    {
      id: 1,
      name: "Maple & Moss",
      path: "C:/p",
      exists: true,
      has_rules: true,
      rules: 2,
      sessions: 1,
      last_active_at: null,
    },
  ]);
  vi.mocked(api.projectRules).mockResolvedValue({
    has_rules: true,
    keep_path: "C:/p/.grace/keep.toml",
    rules: [
      { id: "R1", text: "Use pnpm, never npm.", pinned: false, applies_to: [] },
      { id: "R2", text: "Never edit files in migrations/.", pinned: true, applies_to: [] },
    ],
    decisions: [],
    suggested: [],
  });
  vi.mocked(api.projectManifest).mockResolvedValue({
    session: { id: 7, session_id: "3333", title: "Wire up the build", last_active_at: null },
    manifest: {
      session_ref: 7,
      shadowing: null,
      checks: [
        {
          boundary_idx: 0,
          kind: "session_start",
          line_no: 1,
          request_line: 5,
          files_loaded: ["AGENTS.md"],
          deliveries: [
            { rule_id: "R1", pinned: false, status: "reached", line_no: 5 },
            { rule_id: "R2", pinned: true, status: "reached", line_no: 5 },
          ],
          missing: null,
        },
        {
          boundary_idx: 1,
          kind: "compaction",
          line_no: 11,
          request_line: 17,
          files_loaded: ["AGENTS.md"],
          deliveries: [
            { rule_id: "R1", pinned: false, status: "reached", line_no: 17 },
            { rule_id: "R2", pinned: true, status: "lost", line_no: 17 },
          ],
          missing: null,
        },
      ],
    },
  });
  vi.mocked(api.connectPreview).mockResolvedValue({ changes: [] });
});

describe("Project page, Rules tab", () => {
  it("shows whether each rule reached Claude Code after the latest context change", async () => {
    renderWithQuery(<ProjectPage id={1} />);
    const r2 = await screen.findByRole("listitem", { name: /R2/ });
    expect(await within(r2).findByText("Lost")).toBeInTheDocument();
    expect(
      within(screen.getByRole("listitem", { name: /R1/ })).getByText("Reached"),
    ).toBeInTheDocument();
    expect(screen.getByText("Checked in “Wire up the build”")).toBeInTheDocument();
    expect(
      screen.getAllByText("Context compacted at line 11. First request after it: line 17.").length,
    ).toBeGreaterThan(0);
  });

  it("pins a rule", async () => {
    renderWithQuery(<ProjectPage id={1} />);
    fireEvent.click(await screen.findByRole("switch", { name: "Notify me if R1 is lost" }));
    await waitFor(() => expect(api.updateRule).toHaveBeenCalledWith(1, "R1", { pinned: true }));
  });

  it("explains CLAUDE.md shadowing and offers the changes", async () => {
    vi.mocked(api.projectManifest).mockResolvedValueOnce({
      session: { id: 7, session_id: "3333", title: "Wire up the build", last_active_at: null },
      manifest: {
        session_ref: 7,
        checks: [],
        shadowing: "Claude Code loaded CLAUDE.md, so it skipped AGENTS.md.",
      },
    });
    vi.mocked(api.connectPreview).mockResolvedValueOnce({
      changes: [
        {
          file: "CLAUDE.md",
          path: "C:/p/CLAUDE.md",
          summary: "Add `@AGENTS.md` to CLAUDE.md",
          before: "",
          after: "@AGENTS.md\n",
        },
      ],
    });
    renderWithQuery(<ProjectPage id={1} />);
    expect(
      await screen.findByText("Claude Code loaded CLAUDE.md, so it skipped AGENTS.md."),
    ).toBeInTheDocument();
    expect(await screen.findByRole("link", { name: "Review changes" })).toHaveAttribute(
      "href",
      "/projects/1/connect",
    );
  });

  it("tells AGENTS.md being up to date apart from CLAUDE.md missing the import", async () => {
    vi.mocked(api.connectPreview).mockResolvedValueOnce({
      changes: [
        {
          file: "CLAUDE.md",
          path: "C:/p/CLAUDE.md",
          summary: "Add @AGENTS.md to CLAUDE.md",
          before: "",
          after: "@AGENTS.md\n",
        },
      ],
    });
    renderWithQuery(<ProjectPage id={1} />);
    expect(
      await screen.findByText(
        "AGENTS.md has your latest rules, but CLAUDE.md doesn't load it yet.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText("AGENTS.md doesn't have your latest rules yet.")).toBeNull();
    expect(screen.getByRole("link", { name: "Review changes" })).toBeInTheDocument();
  });

  it("shows how often a block refused calls, and links to an open problem", async () => {
    vi.mocked(api.projectRules).mockResolvedValue({
      has_rules: true,
      keep_path: "C:/p/.grace/keep.toml",
      rules: [
        {
          id: "R1",
          text: "Use pnpm, never npm.",
          pinned: false,
          applies_to: [],
          check: { type: "bash_forbid", pattern: String.raw`\bnpm\b`, block: true },
          blocked_this_week: 3,
          open_incident: 12,
        },
        { id: "R2", text: "Never edit files in migrations/.", pinned: true, applies_to: [] },
      ],
      decisions: [],
      suggested: [],
    });
    renderWithQuery(<ProjectPage id={1} />);
    const r1 = await screen.findByRole("listitem", { name: /R1/ });
    expect(within(r1).getByText("Blocked 3 times this week")).toBeInTheDocument();
    expect(within(r1).getByRole("link", { name: "Why R1 broke" })).toHaveAttribute(
      "href",
      "/problems/12",
    );
    const r2 = screen.getByRole("listitem", { name: /R2/ });
    expect(within(r2).queryByText(/Blocked/)).toBeNull();
    expect(within(r2).queryByRole("link", { name: /broke/ })).toBeNull();
  });

  it("keeps each rule's check under Advanced", async () => {
    renderWithQuery(<ProjectPage id={1} />);
    const r1 = await screen.findByRole("listitem", { name: /R1/ });
    expect(within(r1).getByText("Advanced")).toBeInTheDocument();
  });

  it("lists the project's decisions", async () => {
    vi.mocked(api.projectRules).mockResolvedValue({
      has_rules: true,
      keep_path: "C:/p/.grace/keep.toml",
      rules: [{ id: "R1", text: "Use pnpm, never npm.", pinned: false, applies_to: [] }],
      decisions: [{ id: "D1", date: "2026-12-04", text: "R1 wins: Use pnpm, never npm." }],
      suggested: [],
    });
    renderWithQuery(<ProjectPage id={1} />);
    const decisions = await screen.findByRole("region", { name: "Decisions" });
    expect(within(decisions).getByText("R1 wins: Use pnpm, never npm.")).toBeInTheDocument();
    expect(within(decisions).getByText("D1")).toBeInTheDocument();
  });

  it("says not checked yet when no session was checked", async () => {
    vi.mocked(api.projectManifest).mockRejectedValueOnce(new ApiError(404, "{}"));
    renderWithQuery(<ProjectPage id={1} />);
    const r1 = await screen.findByRole("listitem", { name: /R1/ });
    expect(within(r1).getByText("Not checked yet")).toBeInTheDocument();
  });
});

describe("Project page, tabs", () => {
  it("links the tabs and marks the open one", async () => {
    renderWithQuery(<ProjectPage id={1} />);
    const tabs = within(await screen.findByRole("navigation", { name: "Project" }));
    const links = tabs.getAllByRole("link").map((link) => ({
      name: link.textContent,
      href: link.getAttribute("href"),
      current: link.getAttribute("aria-current"),
    }));
    expect(links).toEqual([
      { name: "Overview", href: "/projects/1/overview", current: null },
      { name: "Rules", href: "/projects/1", current: "page" },
      { name: "Tasks", href: "/projects/1/tasks", current: null },
    ]);
    await waitFor(() => expect(document.title).toBe("Maple & Moss: Rules · Grace"));
  });

  it("opens the Overview and Tasks tabs", async () => {
    vi.mocked(api.overview).mockResolvedValue({
      project: { id: 1, name: "Maple & Moss", path: "C:/p" },
      from: "2026-12-10T12:00:00.000Z",
      items: [],
    });
    vi.mocked(api.tasks).mockResolvedValue({ yours: [], sessions: [] });
    const view = renderWithQuery(<ProjectPage id={1} tab="overview" />);
    expect(await screen.findByRole("heading", { name: "The last 7 days" })).toBeInTheDocument();
    expect(await screen.findByText("Nothing happened here in the last 7 days.")).toBeVisible();
    expect(api.projectRules).not.toHaveBeenCalled();
    view.unmount();

    renderWithQuery(<ProjectPage id={1} tab="tasks" />);
    expect(await screen.findByRole("heading", { name: "Your tasks" })).toBeInTheDocument();
    await waitFor(() => expect(document.title).toBe("Maple & Moss: Tasks · Grace"));
  });
});
