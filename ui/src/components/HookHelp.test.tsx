import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type HookState } from "../lib/api";
import { queryClient, renderWithQuery } from "../test/render";
import { HookHelp } from "./HookHelp";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      hooks: vi.fn(),
      openCodexHooks: vi.fn(),
      undoGroup: vi.fn(async () => []),
    },
  };
});

const codexIs = (state: HookState) =>
  vi.mocked(api.hooks).mockResolvedValue({
    blocks: [
      { tool: "claude_code", state: "on" },
      { tool: "codex", state },
    ],
    note: [],
  });
const change = {
  file: "hooks.json",
  path: "C:/Users/Test User/.codex/hooks.json",
  summary: "Add Grace's hook to Codex",
  before: null,
  after: "{}\n",
  optional: false,
};
const repair = {
  preview: vi.fn(async () => ({ on: true, summary: "", changes: [change] })),
  apply: vi.fn(async () => ({ group_id: 4, changes: [] })),
};
const steps = () => screen.getAllByRole("listitem").map((item) => item.textContent);

beforeEach(() => {
  vi.clearAllMocks();
});

describe("What's left to do before an AI runs Grace's hooks", () => {
  it("says to press Trust in Codex, opens the page, and sees that it's done", async () => {
    codexIs("waiting");
    vi.mocked(api.openCodexHooks).mockResolvedValue({ app: "vs_code" });
    const client = queryClient();
    renderWithQuery(<HookHelp projectId={1} use="blocks" />, client);
    expect(
      await screen.findByText("Press Trust in Codex, so it can ask me first"),
    ).toBeInTheDocument();
    expect(steps()).toEqual([
      "In Codex, open Settings, then Hooks (where Codex lets other apps help), then User config.",
      "Press Trust beside “Checking your rules with Grace”.",
      "Start a new chat. One that's open already goes on without it.",
    ]);
    fireEvent.click(screen.getByRole("button", { name: "Open Codex's settings" }));
    expect(
      await screen.findByText(
        "I opened VS Code. If VS Code asks whether Codex may open a link, choose Open.",
      ),
    ).toBeInTheDocument();

    codexIs("on");
    await client.invalidateQueries({ queryKey: ["project", 1] });
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Codex runs your blocks now, in every new chat.",
    );
    expect(screen.queryByText("Press Trust in Codex, so it can ask me first")).toBeNull();
  });

  it("says when there's no app to open, or it didn't open", async () => {
    codexIs("switched_off");
    vi.mocked(api.openCodexHooks).mockResolvedValue({ app: null });
    renderWithQuery(<HookHelp projectId={1} use="blocks" />);
    expect(await screen.findByText("Blocks are switched off in Codex")).toBeInTheDocument();
    expect(steps()[1]).toBe("Switch on “Checking your rules with Grace”.");
    fireEvent.click(screen.getByRole("button", { name: "Open Codex's settings" }));
    expect(
      await screen.findByText("I didn't find an app to open. Open Codex yourself."),
    ).toBeInTheDocument();
    const why = "Grace couldn't open VS Code.";
    vi.mocked(api.openCodexHooks).mockRejectedValue(
      new ApiError(500, JSON.stringify({ error: why })),
    );
    fireEvent.click(screen.getByRole("button", { name: "Open Codex's settings" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(why);
  });

  it("shows the change before it adds the blocks to Codex, and undoes it", async () => {
    codexIs("off");
    renderWithQuery(<HookHelp projectId={1} use="blocks" repair={repair} />);
    expect(await screen.findByText("Blocks don't work in Codex yet")).toBeInTheDocument();
    expect(await screen.findByText("Add Grace's hook to Codex")).toBeInTheDocument();
    expect(repair.apply).not.toHaveBeenCalled();
    codexIs("waiting");
    fireEvent.click(screen.getByRole("button", { name: "Add them to Codex" }));
    expect(
      await screen.findByText("Press Trust in Codex, so it can ask me first"),
    ).toBeInTheDocument();
    expect(repair.apply).toHaveBeenCalledTimes(1);
    codexIs("off");
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(4));
    expect(await screen.findByText("Blocks don't work in Codex yet")).toBeInTheDocument();
  });

  it("says nothing when all is well, or for something it can't repair here", async () => {
    codexIs("on");
    const { container, unmount } = renderWithQuery(<HookHelp projectId={1} use="blocks" />);
    await waitFor(() => expect(api.hooks).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
    unmount();
    codexIs("off");
    const second = renderWithQuery(<HookHelp projectId={1} use="blocks" />);
    await waitFor(() => expect(api.hooks).toHaveBeenCalledTimes(2));
    expect(second.container).toBeEmptyDOMElement();
  });
});
