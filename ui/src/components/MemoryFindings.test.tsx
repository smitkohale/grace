import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type MemoryFinding, type MemoryRemoval } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { MemoryFindings } from "./MemoryFindings";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      memory: vi.fn(),
      memoryRemoval: vi.fn(),
      takeOutMemory: vi.fn(),
      dismissMemory: vi.fn(),
      undoGroup: vi.fn(async () => []),
    },
  };
});

const npm: MemoryFinding = {
  key: "k-1",
  source: "claude_code",
  rule_id: "R1",
  sureness: "sure",
  says: "Use npm.",
  rule_says: "Use pnpm, never npm.",
  because: "It says to use what R1 says not to.",
  memory: { path: "C:/m/MEMORY.md", line: 3, row: null },
  rule: { path: "C:/p/.grace/keep.toml", line: 4, row: null },
  can_take_out: true,
  dismissed: false,
  came_back: false,
};
const row: MemoryFinding = {
  ...npm,
  key: "k-2",
  source: "claude_mem",
  sureness: "likely",
  says: "We install with npm.",
  memory: { path: "C:/m/claude-mem.db", line: null, row: 7 },
  can_take_out: false,
};
const plan: MemoryRemoval = {
  token: "t-1",
  parts: [{ file: "MEMORY.md", path: "C:/m/MEMORY.md", lines: [3, 3], text: "- Use npm." }],
  note: "Codex may write it again.",
};
const found = (...findings: MemoryFinding[]) =>
  vi.mocked(api.memory).mockResolvedValue({ findings, unread: [] });

beforeEach(() => {
  vi.clearAllMocks();
  found(npm);
  vi.mocked(api.memoryRemoval).mockResolvedValue(plan);
  vi.mocked(api.takeOutMemory).mockResolvedValue({ group_id: 12 });
});

const show = () => renderWithQuery(<MemoryFindings projectId={7} />);
const press = async (name: string) => fireEvent.click(await screen.findByRole("button", { name }));

describe("MemoryFindings", () => {
  it("shows nothing when there's nothing to say", async () => {
    found();
    const { container } = show();
    await waitFor(() => expect(api.memory).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });

  it("says what both say, how sure it is and where", async () => {
    show();
    expect(await screen.findByText("Claude Code's memory says “Use npm.”")).toBeInTheDocument();
    expect(screen.getByText("R1 says “Use pnpm, never npm.”")).toBeInTheDocument();
    expect(screen.getByText("Sure")).toBeInTheDocument();
    expect(screen.getByText("It says to use what R1 says not to.")).toBeInTheDocument();
    expect(screen.getByText("C:/m/MEMORY.md, line 3")).toBeInTheDocument();
  });

  it("shows the lines that go, takes them out after a yes, and undoes it", async () => {
    show();
    await press("Take it out: “Use npm.”");
    expect(await screen.findByText("- Use npm.")).toBeInTheDocument();
    expect(screen.getByText("Codex may write it again.")).toBeInTheDocument();
    expect(api.takeOutMemory).not.toHaveBeenCalled();

    found();
    await press("Take it out");
    const done = await screen.findByText("Done. It's out of Claude Code's memory.");
    expect(api.takeOutMemory).toHaveBeenCalledWith(7, "k-1", "t-1");
    expect(done.parentElement).toHaveFocus();
    expect(screen.queryByText(/memory says/)).not.toBeInTheDocument();

    found(npm);
    await press("Undo");
    expect(await screen.findByText("It's back as it was.")).toBeInTheDocument();
    expect(api.undoGroup).toHaveBeenCalledWith(12);
    expect(screen.getByText(/memory says/)).toBeInTheDocument();
  });

  it("changes nothing on Cancel, and gives the button the focus back", async () => {
    show();
    await press("Take it out: “Use npm.”");
    await press("Cancel");
    const button = await screen.findByRole("button", { name: "Take it out: “Use npm.”" });
    await waitFor(() => expect(button).toHaveFocus());
    expect(api.takeOutMemory).not.toHaveBeenCalled();
  });

  it("shows the memory again when it changed in the meantime", async () => {
    vi.mocked(api.takeOutMemory).mockRejectedValueOnce(new ApiError(409, "changed"));
    show();
    await press("Take it out: “Use npm.”");
    await screen.findByText("- Use npm.");
    const [part] = plan.parts;
    if (!part) throw new Error("no part");
    vi.mocked(api.memoryRemoval).mockResolvedValue({
      ...plan,
      token: "t-2",
      parts: [{ ...part, text: "- Use npm, please." }],
    });
    await press("Take it out");
    expect(await screen.findByText("- Use npm, please.")).toBeInTheDocument();
    expect(screen.getByRole("alert")).toHaveTextContent("I changed nothing");
    await press("Take it out");
    await waitFor(() => expect(api.takeOutMemory).toHaveBeenLastCalledWith(7, "k-1", "t-2"));
  });

  it("puts away what's fine, and shows it again", async () => {
    vi.mocked(api.dismissMemory).mockResolvedValueOnce({
      findings: [{ ...npm, dismissed: true }],
      unread: [],
    });
    show();
    await press("It's fine: “Use npm.”");
    const fold = (await screen.findByText("1 that you said is fine")).closest("details");
    expect(api.dismissMemory).toHaveBeenCalledWith(7, "k-1", "R1", true);
    expect(screen.queryByText("Sure")).not.toBeInTheDocument();
    vi.mocked(api.dismissMemory).mockResolvedValueOnce({ findings: [npm], unread: [] });
    fireEvent.click(
      within(fold as HTMLElement).getByRole("button", {
        name: "Show it again: “Use npm.”",
        hidden: true,
      }),
    );
    expect(await screen.findByText("Sure")).toBeInTheDocument();
  });

  it("says what to do about claude-mem, which Grace can't change", async () => {
    found(row);
    show();
    expect(
      await screen.findByText("I can't change claude-mem's memory. Delete number 7 there."),
    ).toBeInTheDocument();
    expect(screen.getByText("Likely")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Take it out/ })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^It's fine/ })).toBeInTheDocument();
  });

  it("says when it came back, and what it couldn't read", async () => {
    vi.mocked(api.memory).mockResolvedValue({
      findings: [{ ...npm, source: "codex", came_back: true }],
      unread: [{ path: "C:/m/big.md", why: "It's too big." }],
    });
    show();
    expect(
      await screen.findByText(
        "You took this out before, and Codex wrote it down again. Tell Codex to forget it.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText("C:/m/big.md")).toBeInTheDocument();
    expect(screen.getByText(/It's too big\./)).toBeInTheDocument();
  });

  it("says so when it couldn't look", async () => {
    vi.mocked(api.memory).mockRejectedValue(new TypeError("Failed to fetch"));
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent("Nothing was changed.");
  });
});
