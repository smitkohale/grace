import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type Reader } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { Connections } from "./Connections";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      changes: vi.fn(),
      undoChange: vi.fn(),
      changeGroups: vi.fn(),
      undoGroup: vi.fn(async () => []),
      tools: vi.fn(),
      saveConfig: vi.fn(),
      startScan: vi.fn(async () => ({ started: true })),
      askers: vi.fn(),
      askPreview: vi.fn(),
      setAsk: vi.fn(),
      ais: vi.fn(async () => ({ chosen: null, set_up: [], presets: [], ollama: null })),
    },
  };
});

// Each has tests of its own.
vi.mock("../lib/outside", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../lib/outside")>()),
  outside: {
    profile: vi.fn(async () => null),
    ollama: vi.fn(async () => ({ pages: [], cloud: {}, waiting: [] })),
    extension: vi.fn(async () => ({ code: null, browsers: [] })),
  },
}));

const claude: Reader = {
  tool: "claude_code",
  name: "Claude Code",
  found: true,
  folder: "C:/Users/Test User/.claude/projects",
  on: true,
  offer: false,
  compressed: 0,
};
const codex: Reader = {
  ...claude,
  tool: "codex",
  name: "Codex",
  folder: "C:/Users/Test User/.codex/sessions",
  on: false,
  compressed: 2,
};

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.tools).mockResolvedValue([claude, codex]);
  vi.mocked(api.askers).mockResolvedValue([
    { tool: "claude_code", name: "Claude Code", on: true },
    { tool: "codex", name: "Codex", on: false },
  ]);
  vi.mocked(api.changeGroups).mockResolvedValue([]);
  vi.mocked(api.changes).mockResolvedValue([
    {
      id: 2,
      made_at: "2026-12-03T10:00:00Z",
      path: "C:/p/AGENTS.md",
      summary: "Add a rules block with 2 rules to AGENTS.md",
      created_file: false,
      undone_at: null,
    },
    {
      id: 1,
      made_at: "2026-12-02T10:00:00Z",
      path: "C:/p/CLAUDE.md",
      summary: "Add `@AGENTS.md` to CLAUDE.md",
      created_file: false,
      undone_at: "2026-12-02T11:00:00Z",
    },
  ]);
});

describe("What Grace reads", () => {
  it("has a switch for each AI, with the folder and what it can't read", async () => {
    renderWithQuery(<Connections />);
    const reads = within(await screen.findByRole("region", { name: "What I read" }));
    expect(await reads.findByRole("switch", { name: "Read Claude Code chats" })).toBeChecked();
    expect(reads.getByRole("switch", { name: "Read Codex chats" })).not.toBeChecked();
    expect(reads.getByText(claude.folder)).toBeInTheDocument();
    expect(reads.getByText(codex.folder)).toBeInTheDocument();
    expect(
      reads.getByText("2 older chats are compressed, so I can't read them yet."),
    ).toBeInTheDocument();
  });

  it("reads one from now on, and stops when it's turned off", async () => {
    vi.mocked(api.saveConfig).mockImplementation(async ({ tools }) => {
      vi.mocked(api.tools).mockResolvedValue([claude, { ...codex, on: !!tools?.codex?.enabled }]);
      return { onboarding_done: true, redact_emails: false, tools: {} };
    });
    renderWithQuery(<Connections />);
    const reading = await screen.findByRole("switch", { name: "Read Codex chats" });
    fireEvent.click(reading);
    await waitFor(() => expect(reading).toBeChecked());
    expect(api.saveConfig).toHaveBeenCalledWith({ tools: { codex: { enabled: true } } });
    await waitFor(() => expect(api.startScan).toHaveBeenCalledTimes(1));
    fireEvent.click(reading);
    await waitFor(() => expect(reading).not.toBeChecked());
    expect(api.saveConfig).toHaveBeenLastCalledWith({ tools: { codex: { enabled: false } } });
    expect(api.startScan).toHaveBeenCalledTimes(1);
  });

  it("says when an AI isn't here, and when a switch couldn't be saved", async () => {
    vi.mocked(api.tools).mockResolvedValue([claude, { ...codex, found: false, compressed: 0 }]);
    vi.mocked(api.saveConfig).mockRejectedValue(new TypeError("Failed to fetch"));
    renderWithQuery(<Connections />);
    expect(await screen.findByText("Not found")).toBeInTheDocument();
    expect(screen.queryByRole("switch", { name: "Read Codex chats" })).toBeNull();
    fireEvent.click(screen.getByRole("switch", { name: "Read Claude Code chats" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't save that. Your data is safe. Try again.",
    );
    expect(screen.getByRole("switch", { name: "Read Claude Code chats" })).toBeChecked();
  });
});

describe("Who can ask Grace", () => {
  it("shows what letting an AI ask changes, and undoes it", async () => {
    vi.mocked(api.askPreview).mockResolvedValue({
      on: true,
      summary: "Let Codex look up your rules.",
      changes: [
        {
          file: "config.toml",
          path: "C:/Users/Test User/.codex/config.toml",
          summary: "Add Grace to Codex's settings, so it can look things up there",
          before: "",
          after: "[mcp_servers.grace]",
          optional: false,
        },
      ],
    });
    vi.mocked(api.setAsk).mockResolvedValue({ group_id: 5, changes: [] });
    renderWithQuery(<Connections />);
    const asking = within(
      await screen.findByRole("region", { name: "AIs that can look things up in Grace" }),
    );
    expect(
      await asking.findByRole("switch", { name: "Let Claude Code look things up in Grace" }),
    ).toBeChecked();
    const codexs = asking.getByRole("switch", { name: "Let Codex look things up in Grace" });
    expect(codexs).not.toBeChecked();
    fireEvent.click(codexs);
    expect(await asking.findByText("[mcp_servers.grace]")).toBeInTheDocument();
    expect(api.askPreview).toHaveBeenCalledWith("codex", true);
    expect(api.setAsk).not.toHaveBeenCalled();
    fireEvent.click(asking.getByRole("button", { name: "Turn on" }));
    expect(await asking.findByRole("status")).toHaveTextContent(
      "Codex can look things up in Grace from your next chat on.",
    );
    expect(api.setAsk).toHaveBeenCalledWith("codex", true);
    expect(api.askers).toHaveBeenCalledTimes(2);
    fireEvent.click(asking.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(5));
  });

  it("isn't there without an AI, and says when it couldn't check", async () => {
    vi.mocked(api.askers).mockResolvedValue([]);
    const { unmount } = renderWithQuery(<Connections />);
    await waitFor(() =>
      expect(
        screen.queryByRole("region", { name: "AIs that can look things up in Grace" }),
      ).toBeNull(),
    );
    unmount();
    vi.mocked(api.askers).mockRejectedValue(new TypeError("Failed to fetch"));
    renderWithQuery(<Connections />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't check which AIs can look things up in Grace. Your data is safe.",
    );
  });
});

describe("Connections", () => {
  it("lists every change, with Undo where it can still be undone", async () => {
    renderWithQuery(<Connections />);
    expect(
      await screen.findByText("Add a rules block with 2 rules to AGENTS.md"),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Undo: Add a rules block with 2 rules to AGENTS.md" }),
    ).toBeEnabled();
    expect(screen.getByText("Undone")).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: /Undo/ })).toHaveLength(1);
  });

  it("undoes a change", async () => {
    vi.mocked(api.undoChange).mockResolvedValue({
      id: 2,
      made_at: "",
      path: "",
      summary: "",
      created_file: false,
      undone_at: "now",
    });
    renderWithQuery(<Connections />);
    fireEvent.click(await screen.findByRole("button", { name: /Undo: Add a rules block/ }));
    await waitFor(() => expect(api.undoChange).toHaveBeenCalledWith(2));
  });

  it("shows a fix as one entry with one Undo", async () => {
    const fix = [
      {
        id: 6,
        made_at: "2026-12-10T10:00:00Z",
        path: "C:/p/.claude/settings.local.json",
        summary: "Add Grace's hook for commands to Claude Code's settings",
        created_file: true,
        undone_at: null,
        group_id: 3,
      },
      {
        id: 5,
        made_at: "2026-12-10T10:00:00Z",
        path: "C:/p/.grace/keep.toml",
        summary: "Turn on R1's block in keep.toml",
        created_file: false,
        undone_at: null,
        group_id: 3,
      },
    ];
    vi.mocked(api.changes).mockResolvedValue([
      ...fix,
      {
        id: 2,
        made_at: "2026-12-03T10:00:00Z",
        path: "C:/p/AGENTS.md",
        summary: "Add a rules block with 2 rules to AGENTS.md",
        created_file: false,
        undone_at: null,
      },
    ]);
    vi.mocked(api.changeGroups).mockResolvedValue([
      {
        id: 3,
        made_at: "2026-12-10T10:00:00Z",
        summary: "Block steps that break R1 before Claude Code does them.",
        undone_at: null,
        changes: fix,
      },
    ]);
    renderWithQuery(<Connections />);
    const undo = await screen.findByRole("button", {
      name: "Undo: Block steps that break R1 before Claude Code does them.",
    });
    expect(screen.getByText("2 files")).toBeInTheDocument();
    expect(screen.getByText("Turn on R1's block in keep.toml")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Undo: Turn on R1's block/ })).toBeNull();
    const buttons = screen.getAllByRole("button", { name: /^Undo/ });
    expect(buttons).toHaveLength(2);
    expect(buttons[0]).toBe(undo);
    fireEvent.click(undo);
    await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(3));
    expect(api.undoChange).not.toHaveBeenCalled();
  });

  it("says when a fix was undone", async () => {
    vi.mocked(api.changes).mockResolvedValue([]);
    vi.mocked(api.changeGroups).mockResolvedValue([
      {
        id: 3,
        made_at: "2026-12-10T10:00:00Z",
        summary: "Block steps that break R1 before Claude Code does them.",
        undone_at: "2026-12-10T11:00:00Z",
        changes: [
          {
            id: 5,
            made_at: "2026-12-10T10:00:00Z",
            path: "C:/p/.grace/keep.toml",
            summary: "Turn on R1's block in keep.toml",
            created_file: false,
            undone_at: "2026-12-10T11:00:00Z",
            group_id: 3,
          },
        ],
      },
    ]);
    renderWithQuery(<Connections />);
    expect(
      await screen.findByText("Block steps that break R1 before Claude Code does them."),
    ).toBeInTheDocument();
    expect(screen.getByText("Undone")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Undo/ })).toBeNull();
  });

  it("explains a refused undo in Grace's words", async () => {
    vi.mocked(api.undoChange).mockRejectedValue(
      new ApiError(
        409,
        JSON.stringify({
          error:
            "AGENTS.md changed after Grace edited it, so Grace won't overwrite it. Your edits are safe.",
        }),
      ),
    );
    renderWithQuery(<Connections />);
    fireEvent.click(await screen.findByRole("button", { name: /Undo: Add a rules block/ }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Your edits are safe.");
  });
});
