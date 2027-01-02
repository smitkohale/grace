import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type ProjectSummary, type Reader, type SessionCheck } from "../lib/api";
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
      tools: vi.fn(),
      connectPreview: vi.fn(),
      hooks: vi.fn(),
      blockPreview: vi.fn(),
      setBlock: vi.fn(),
      updateRule: vi.fn(async () => ({
        id: "R1",
        text: "Use pnpm, never npm.",
        pinned: true,
        applies_to: [],
      })),
      addRule: vi.fn(),
      overview: vi.fn(),
      tasks: vi.fn(),
      memory: vi.fn(async () => ({ findings: [], unread: [] })),
      quickNow: vi.fn(async () => ({ now: null, offer: null })),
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

const maple: ProjectSummary = {
  id: 1,
  name: "Maple & Moss",
  path: "C:/p",
  exists: true,
  has_rules: true,
  rules: 2,
  sessions: 1,
  last_active_at: null,
  last_tool: "claude_code",
};
const claude: Reader = {
  tool: "claude_code",
  name: "Claude Code",
  found: true,
  folder: "C:/Users/Test User/.claude/projects",
  on: true,
  offer: false,
  compressed: 0,
};
/** Codex's last session, where one rule can't be checked. */
const inCodex: SessionCheck = {
  session: {
    id: 9,
    session_id: "4444",
    tool: "codex",
    title: "Price the teas",
    last_active_at: null,
  },
  manifest: {
    session_ref: 9,
    shadowing: "AGENTS.override.md hides AGENTS.md.",
    checks: [
      {
        boundary_idx: 0,
        kind: "session_start",
        line_no: 2,
        request_line: 9,
        files_loaded: [],
        deliveries: [
          { rule_id: "R1", pinned: false, status: "lost", line_no: 9 },
          { rule_id: "R2", pinned: true, status: "not_on_record", line_no: 9 },
        ],
        missing: "The chat it continues isn't on this computer.",
      },
    ],
  },
};

beforeEach(() => {
  vi.mocked(api.hooks).mockResolvedValue({ blocks: [], note: [] });
  vi.mocked(api.projects).mockResolvedValue([maple]);
  vi.mocked(api.tools).mockResolvedValue([claude, { ...claude, tool: "codex", name: "Codex" }]);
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
  vi.mocked(api.projectManifest).mockResolvedValue([
    {
      session: {
        id: 7,
        session_id: "3333",
        tool: "claude_code",
        title: "Wire up the build",
        last_active_at: null,
      },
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
    },
  ]);
  vi.mocked(api.connectPreview).mockResolvedValue({ changes: [] });
});

describe("Project page, Rules tab", () => {
  it("shows whether each rule reached Claude Code when its chat last changed", async () => {
    renderWithQuery(<ProjectPage id={1} />);
    const r2 = await screen.findByRole("listitem", { name: /R2/ });
    expect(
      screen.getByText(
        "Reached means the AI got the rule. It doesn't show whether it followed it.",
      ),
    ).toBeVisible();
    expect(await within(r2).findByText("Lost")).toBeInTheDocument();
    expect(
      within(screen.getByRole("listitem", { name: /R1/ })).getByText("Reached"),
    ).toBeInTheDocument();
    expect(screen.getByText("Checked in “Wire up the build”")).toBeInTheDocument();
    expect(
      screen.getAllByText("Chat summarised at line 11. First request after it: line 17.").length,
    ).toBeGreaterThan(0);
  });

  it("has a cube for each AI with a chat here, and says which is which", async () => {
    const both = await vi.mocked(api.projectManifest)(1);
    vi.mocked(api.projectManifest).mockResolvedValue([inCodex, ...both]);
    renderWithQuery(<ProjectPage id={1} />);
    const r2 = within(await screen.findByRole("listitem", { name: /R2/ }));
    expect(await r2.findByText("Couldn't tell")).toBeInTheDocument();
    const cubes = r2.getAllByRole("listitem").map((cube) => cube.textContent);
    expect(cubes).toEqual(["Codex:Couldn't tellCodex", "Claude Code:LostClaude Code"]);
    const evidence = r2.getByText("Show evidence").closest("details");
    expect(evidence).toHaveTextContent(
      "Codex: Chat started at line 2. First answer after it: line 9.",
    );
    expect(evidence).toHaveTextContent("The chat it continues isn't on this computer.");
    expect(evidence).toHaveTextContent(
      "Claude Code: Chat summarised at line 11. First request after it: line 17.",
    );
    expect(screen.getByRole("link", { name: "Checked Codex in “Price the teas”" })).toHaveAttribute(
      "href",
      "/sessions/9",
    );
    expect(
      screen.getByRole("link", { name: "Checked Claude Code in “Wire up the build”" }),
    ).toHaveAttribute("href", "/sessions/7");
    expect(screen.getByText("AGENTS.override.md hides AGENTS.md.")).toBeInTheDocument();
  });

  it("marks a rule as important", async () => {
    renderWithQuery(<ProjectPage id={1} />);
    fireEvent.click(
      await screen.findByRole("switch", { name: "Important: tell me when R1 gets lost" }),
    );
    await waitFor(() => expect(api.updateRule).toHaveBeenCalledWith(1, "R1", { pinned: true }));
  });

  it("explains CLAUDE.md shadowing and offers the changes", async () => {
    vi.mocked(api.projectManifest).mockResolvedValueOnce([
      {
        session: {
          id: 7,
          session_id: "3333",
          tool: "claude_code",
          title: "Wire up the build",
          last_active_at: null,
        },
        manifest: {
          session_ref: 7,
          checks: [],
          shadowing: "Claude Code loaded CLAUDE.md, so it skipped AGENTS.md.",
        },
      },
    ]);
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
        "Claude Code's instructions file (CLAUDE.md) doesn't point to your rules yet.",
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/AGENTS\.md\) doesn't have your latest rules yet/)).toBeNull();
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
    expect(within(r1).getByText("Blocked 3 steps this week")).toBeInTheDocument();
    expect(within(r1).getByRole("link", { name: "Why R1 broke" })).toHaveAttribute(
      "href",
      "/problems/12",
    );
    const r2 = screen.getByRole("listitem", { name: /R2/ });
    expect(within(r2).queryByText(/Blocked/)).toBeNull();
    expect(within(r2).queryByRole("link", { name: /broke/ })).toBeNull();
  });

  it("says that a block doesn't work in Codex yet, and leads to what's left to do", async () => {
    const check = { type: "bash_forbid" as const, pattern: String.raw`\bnpm\b`, block: true };
    vi.mocked(api.projectRules).mockResolvedValue({
      has_rules: true,
      keep_path: "C:/p/.grace/keep.toml",
      rules: [
        { id: "R1", text: "Use pnpm, never npm.", pinned: false, applies_to: [], check },
        { id: "R2", text: "Never edit files in migrations/.", pinned: true, applies_to: [] },
      ],
      decisions: [],
      suggested: [],
    });
    vi.mocked(api.hooks).mockResolvedValue({
      blocks: [
        { tool: "claude_code", state: "on" },
        { tool: "codex", state: "off" },
      ],
      note: [],
    });
    vi.mocked(api.blockPreview).mockResolvedValue({ on: true, summary: "", changes: [] });
    vi.mocked(api.setBlock).mockResolvedValue({ group_id: 5, changes: [] });
    renderWithQuery(<ProjectPage id={1} />);
    const left = await screen.findByRole("region", { name: "Left to do" });
    expect(within(left).getByText("Blocks don't work in Codex yet")).toBeInTheDocument();
    const r1 = within(screen.getByRole("listitem", { name: /R1/ }));
    fireEvent.click(r1.getByText("Advanced"));
    expect(r1.getByText("It doesn't work in Codex yet.")).toBeInTheDocument();
    fireEvent.click(r1.getByRole("button", { name: "See what's left to do" }));
    expect(left).toHaveFocus();
    const r2 = within(screen.getByRole("listitem", { name: /R2/ }));
    expect(r2.queryByText("It doesn't work in Codex yet.")).toBeNull();
    // Turning R1's block on again adds only what's missing.
    expect(api.blockPreview).toHaveBeenCalledWith(1, "R1", true);
    const add = within(left).getByRole("button", { name: "Add them to Codex" });
    await waitFor(() => expect(add).toBeEnabled());
    fireEvent.click(add);
    await waitFor(() => expect(api.setBlock).toHaveBeenCalledWith(1, "R1", true, []));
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
    vi.mocked(api.projectManifest).mockResolvedValueOnce([]);
    renderWithQuery(<ProjectPage id={1} />);
    const r1 = await screen.findByRole("listitem", { name: /R1/ });
    expect(within(r1).getByText("Not checked yet")).toBeInTheDocument();
    expect(
      await screen.findByText(
        "I haven't checked a chat for this project yet. Start one in Claude Code or Codex here and I'll check it.",
      ),
    ).toBeInTheDocument();
  });
});

describe("Project page, tabs", () => {
  it("carries on in your other AI, unless the folder is gone", async () => {
    const { unmount } = renderWithQuery(<ProjectPage id={1} />);
    expect(
      await screen.findByRole("button", { name: "Continue in Codex: Maple & Moss" }),
    ).toBeEnabled();
    unmount();
    vi.mocked(api.projects).mockResolvedValue([{ ...maple, exists: false }]);
    renderWithQuery(<ProjectPage id={1} />);
    expect(await screen.findByRole("heading", { name: "Maple & Moss" })).toBeInTheDocument();
    await waitFor(() => expect(api.tools).toHaveBeenCalled());
    expect(screen.queryByRole("button", { name: /^Continue/ })).toBeNull();
  });

  it("says why it offers only a web chat when there's no other AI here", async () => {
    vi.mocked(api.tools).mockResolvedValue([
      claude,
      { ...claude, tool: "codex", name: "Codex", found: false },
      { ...claude, tool: "antigravity", name: "Antigravity", found: false },
    ]);
    renderWithQuery(<ProjectPage id={1} />);
    expect(
      await screen.findByText(
        "I didn't find Codex or Antigravity on this computer. You can still continue in a web chat:",
      ),
    ).toBeVisible();
    expect(screen.queryByRole("button", { name: /^Continue/ })).toBeNull();
  });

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
      { name: "Save points", href: "/projects/1/safe-stop", current: null },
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
