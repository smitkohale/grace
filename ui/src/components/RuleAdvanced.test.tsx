import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type Rule } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { RuleAdvanced } from "./RuleAdvanced";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      setCheck: vi.fn(),
      blockPreview: vi.fn(),
      setBlock: vi.fn(),
      undoGroup: vi.fn(async () => []),
    },
  };
});

const r1: Rule = { id: "R1", text: "Use pnpm, never npm.", pinned: false, applies_to: [] };
const watched: Rule = {
  ...r1,
  check: { type: "bash_forbid", pattern: String.raw`\bnpm\s+install\b`, block: false },
};

beforeEach(() => {
  vi.mocked(api.setCheck).mockResolvedValue(watched);
  vi.mocked(api.blockPreview).mockResolvedValue({
    on: true,
    summary: "Block steps that break R1 before Claude Code does them.",
    changes: [
      {
        file: "keep.toml",
        path: "C:/p/.grace/keep.toml",
        summary: "Turn on R1's block in keep.toml",
        before: "version = 1\n",
        after: "version = 1\n",
        optional: false,
      },
      {
        file: "settings.local.json",
        path: "C:/p/.claude/settings.local.json",
        summary: "Add Grace's hook for commands to Claude Code's settings",
        before: null,
        after: "{}\n",
        optional: false,
      },
    ],
  });
  vi.mocked(api.setBlock).mockResolvedValue({ group_id: 5, changes: [] });
});

function open(rule: Rule, onChanged = () => {}) {
  renderWithQuery(<RuleAdvanced projectId={1} rule={rule} onChanged={onChanged} />);
  fireEvent.click(screen.getByText("Advanced"));
}

describe("RuleAdvanced", () => {
  it("says the rule's check in plain words", () => {
    open(watched);
    expect(screen.getByText("The AI runs a command with “npm install”")).toBeInTheDocument();
    expect(screen.getByRole("switch", { name: "Block steps that break R1" })).not.toBeChecked();
  });

  it("offers Grace's suggestion, and uses it on request", async () => {
    const onChanged = vi.fn();
    open(
      { ...r1, suggested_check: { type: "bash_forbid", pattern: String.raw`\bnpm\b` } },
      onChanged,
    );
    expect(screen.getByText("No automatic check yet.")).toBeInTheDocument();
    expect(screen.getByText("Suggested: The AI runs a command with “npm”")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Use this" }));
    await waitFor(() =>
      expect(api.setCheck).toHaveBeenCalledWith(1, "R1", {
        type: "bash_forbid",
        pattern: String.raw`\bnpm\b`,
      }),
    );
    await waitFor(() => expect(onChanged).toHaveBeenCalled());
  });

  it("adds a check from plain words", async () => {
    open(r1);
    fireEvent.click(screen.getByRole("button", { name: "Add a check" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Words" }), {
      target: { value: "npm install" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save check" }));
    await waitFor(() =>
      expect(api.setCheck).toHaveBeenCalledWith(1, "R1", {
        type: "bash_forbid",
        pattern: String.raw`\bnpm\s+install\b`,
      }),
    );
  });

  it("adds a folder check, covering everything inside it", async () => {
    open(r1);
    fireEvent.click(screen.getByRole("button", { name: "Add a check" }));
    fireEvent.change(screen.getByRole("combobox", { name: "What counts as breaking it" }), {
      target: { value: "path_forbid" },
    });
    fireEvent.change(screen.getByRole("textbox", { name: "Folder or files" }), {
      target: { value: "migrations/" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save check" }));
    await waitFor(() =>
      expect(api.setCheck).toHaveBeenCalledWith(1, "R1", {
        type: "path_forbid",
        glob: "migrations/**",
      }),
    );
  });

  it("adds a run-this-first check", async () => {
    open(r1);
    fireEvent.click(screen.getByRole("button", { name: "Add a check" }));
    fireEvent.change(screen.getByRole("combobox", { name: "What counts as breaking it" }), {
      target: { value: "require_before" },
    });
    fireEvent.change(screen.getByRole("textbox", { name: "This one comes first" }), {
      target: { value: "pnpm test" },
    });
    fireEvent.change(screen.getByRole("textbox", { name: "Then this one" }), {
      target: { value: "git commit" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save check" }));
    await waitFor(() =>
      expect(api.setCheck).toHaveBeenCalledWith(1, "R1", {
        type: "require_before",
        first: String.raw`\bpnpm\s+test\b`,
        // biome-ignore lint/suspicious/noThenProperty: the engine's name for the second command
        then: String.raw`\bgit\s+commit\b`,
      }),
    );
  });

  it("keeps a pattern as it is when the words weren't changed", async () => {
    open({ ...r1, check: { type: "bash_forbid", pattern: "^rm -rf", block: false } });
    expect(
      screen.getByText("The AI runs a command with “^rm -rf” (using a pattern)"),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Change check" }));
    expect(screen.getByRole("textbox", { name: "Words" })).toHaveValue("^rm -rf");
    fireEvent.click(screen.getByRole("button", { name: "Save check" }));
    await waitFor(() =>
      expect(api.setCheck).toHaveBeenCalledWith(1, "R1", {
        type: "bash_forbid",
        pattern: "^rm -rf",
      }),
    );
  });

  it("removes a check", async () => {
    open(watched);
    fireEvent.click(screen.getByRole("button", { name: "Remove check" }));
    await waitFor(() => expect(api.setCheck).toHaveBeenCalledWith(1, "R1", null));
  });

  it("explains a check Grace can't save", async () => {
    vi.mocked(api.setCheck).mockRejectedValue(
      new ApiError(400, JSON.stringify({ error: "R1's check has a pattern Grace can't read." })),
    );
    open(r1);
    fireEvent.click(screen.getByRole("button", { name: "Add a check" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Words" }), {
      target: { value: "npm" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save check" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "R1's check has a pattern Grace can't read.",
    );
  });

  it("turns the block on after showing the changes and getting a yes, with Undo", async () => {
    const onChanged = vi.fn();
    open(watched, onChanged);
    fireEvent.click(screen.getByRole("switch", { name: "Block steps that break R1" }));
    await waitFor(() => expect(api.blockPreview).toHaveBeenCalledWith(1, "R1", true));
    expect(
      await screen.findByText("Block steps that break R1 before Claude Code does them."),
    ).toBeInTheDocument();
    expect(screen.getByText("Turn on R1's block in keep.toml")).toBeInTheDocument();
    expect(api.setBlock).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
    await waitFor(() => expect(api.setBlock).toHaveBeenCalledWith(1, "R1", true, []));
    expect(await screen.findByText("Done. I'll block steps that break R1.")).toBeInTheDocument();
    expect(onChanged).toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(5));
    expect(await screen.findByText("Undone.")).toBeInTheDocument();
  });

  it("changes nothing when the block preview is cancelled", async () => {
    open(watched);
    fireEvent.click(screen.getByRole("switch", { name: "Block steps that break R1" }));
    fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(
      screen.queryByText("Block steps that break R1 before Claude Code does them."),
    ).not.toBeInTheDocument();
    expect(api.setBlock).not.toHaveBeenCalled();
  });

  it("offers the block for a suggested check too, but not without one", () => {
    open({ ...r1, suggested_check: { type: "bash_forbid", pattern: String.raw`\bnpm\b` } });
    expect(screen.getByRole("switch", { name: "Block steps that break R1" })).toBeInTheDocument();
  });

  it("has no block switch for a rule Grace can't check", () => {
    open(r1);
    expect(
      screen.queryByRole("switch", { name: "Block steps that break R1" }),
    ).not.toBeInTheDocument();
  });
});
