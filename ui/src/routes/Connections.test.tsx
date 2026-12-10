import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api } from "../lib/api";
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
    },
  };
});

beforeEach(() => {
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
        summary: "Refuse calls that break R1 before Claude Code runs them.",
        undone_at: null,
        changes: fix,
      },
    ]);
    renderWithQuery(<Connections />);
    const undo = await screen.findByRole("button", {
      name: "Undo: Refuse calls that break R1 before Claude Code runs them.",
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
        summary: "Refuse calls that break R1 before Claude Code runs them.",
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
      await screen.findByText("Refuse calls that break R1 before Claude Code runs them."),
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
