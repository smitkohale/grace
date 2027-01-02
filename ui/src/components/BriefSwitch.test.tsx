import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError, api } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { BriefSwitch } from "./BriefSwitch";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      brief: vi.fn(),
      briefPreview: vi.fn(),
      setBrief: vi.fn(),
      hooks: vi.fn(),
      tools: vi.fn(),
      undoGroup: vi.fn(async () => []),
    },
  };
});

const NOTE = "Where you left off in Maple & Moss, from Grace.\nLast asked: “Now add a test”";
const SWITCH = { name: "Tell new chats where you left off" };

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.tools).mockResolvedValue([]);
  vi.mocked(api.hooks).mockResolvedValue({ blocks: [], note: [] });
  vi.mocked(api.brief).mockResolvedValue({ on: false, text: NOTE });
  vi.mocked(api.briefPreview).mockResolvedValue({
    on: true,
    summary: "Tell each new Claude Code chat in Maple & Moss where you left off.",
    changes: [
      {
        file: "settings.local.json",
        path: "C:/p/.claude/settings.local.json",
        summary: "Add Grace's hook to Claude Code, to tell new chats where you left off",
        before: null,
        after: "{}\n",
        optional: false,
      },
    ],
  });
  vi.mocked(api.setBrief).mockResolvedValue({ group_id: 8, changes: [], problem: null });
});

it("doesn't promise the note to Antigravity, which has a hook of its own", async () => {
  const reader = { found: true, folder: "", on: true, offer: false, compressed: 0 };
  vi.mocked(api.tools).mockResolvedValue([
    { ...reader, tool: "codex", name: "Codex" },
    { ...reader, tool: "antigravity", name: "Antigravity" },
  ]);
  renderWithQuery(<BriefSwitch projectId={7} />);
  expect(await screen.findByText(/^Whe.* Codex chat .*Codex sends the note/)).toBeInTheDocument();
  // She says so, in one line of its own.
  expect(screen.getAllByText(/Antigravity/).map((line) => line.textContent)).toEqual([
    "Antigravity: new chats there don't get the note from this switch.",
  ]);
});

it("is off until you say yes, and shows the exact note first", async () => {
  renderWithQuery(<BriefSwitch projectId={7} />);
  const off = await screen.findByRole("switch", SWITCH);
  expect(off).not.toBeChecked();
  // What it sends, and where, before anyone turns it on.
  expect(screen.getByText(/Claude Code sends the note to its AI/)).toBeInTheDocument();
  expect(screen.getByText("What the note says now")).toBeInTheDocument();
  expect(screen.getByText(/Last asked: “Now add a test”/).textContent).toBe(NOTE);

  fireEvent.click(off);
  await waitFor(() => expect(api.briefPreview).toHaveBeenCalledWith(7, true));
  expect(
    await screen.findByText(
      "Add Grace's hook to Claude Code, to tell new chats where you left off",
    ),
  ).toBeInTheDocument();
  expect(api.setBrief).not.toHaveBeenCalled();

  vi.mocked(api.brief).mockResolvedValue({ on: true, text: NOTE });
  fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
  await waitFor(() => expect(api.setBrief).toHaveBeenCalledWith(7, true, []));
  expect(
    await screen.findByText("Done. The next chat in this project starts with the note."),
  ).toBeInTheDocument();
  expect(screen.getByRole("switch", SWITCH)).toBeChecked();

  vi.mocked(api.brief).mockResolvedValue({ on: false, text: NOTE });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(8));
  expect(await screen.findByText("Undone.")).toBeInTheDocument();
  await waitFor(() => expect(screen.getByRole("switch", SWITCH)).not.toBeChecked());
});

it("names every AI that gets the note, and says when Codex waits for Trust", async () => {
  const reads = { found: true, folder: "", on: true, offer: false, compressed: 0 };
  vi.mocked(api.tools).mockResolvedValue([
    { ...reads, tool: "claude_code", name: "Claude Code" },
    { ...reads, tool: "codex", name: "Codex" },
  ]);
  vi.mocked(api.hooks).mockResolvedValue({
    blocks: [],
    note: [
      { tool: "claude_code", state: "on" },
      { tool: "codex", state: "waiting" },
    ],
  });
  renderWithQuery(<BriefSwitch projectId={7} />);
  expect(
    await screen.findByText(/Claude Code and Codex send the note to their AI/),
  ).toBeInTheDocument();
  // Nothing is left to do for what's off.
  expect(screen.queryByText(/^Press Trust in Codex/)).toBeNull();
  fireEvent.click(await screen.findByRole("switch", SWITCH));
  await screen.findByText(/^Tell each new Claude Code chat/);
  vi.mocked(api.brief).mockResolvedValue({ on: true, text: NOTE });
  fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
  expect(
    await screen.findByText("Press Trust in Codex, so it can ask me for the note"),
  ).toBeInTheDocument();
  expect(screen.getByText("Press Trust beside “Getting your notes from Grace”.")).toBeVisible();
  expect(screen.getByText("It's on. One thing is left to do in Codex.")).toBeInTheDocument();
  expect(screen.queryByText(/^Done\./)).toBeNull();
});

it("says when it's on but the note didn't get through", async () => {
  const why = "Grace couldn't start the hook: access is denied.";
  vi.mocked(api.setBrief).mockResolvedValue({ group_id: 8, changes: [], problem: why });
  renderWithQuery(<BriefSwitch projectId={7} />);
  fireEvent.click(await screen.findByRole("switch", SWITCH));
  await screen.findByText(/^Tell each new Claude Code chat/);
  fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    `It's on, but when I tried it, the note didn't get through. ${why}`,
  );
  expect(screen.queryByText(/^Done\./)).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Undo" })).toBeInTheDocument();
});

it("shows why it can't be turned on", async () => {
  const why = "Grace's command-line program isn't on this computer yet.";
  vi.mocked(api.briefPreview).mockRejectedValue(new ApiError(400, JSON.stringify({ error: why })));
  renderWithQuery(<BriefSwitch projectId={7} />);
  fireEvent.click(await screen.findByRole("switch", SWITCH));
  expect(await screen.findByRole("alert")).toHaveTextContent(why);
  expect(screen.getByRole("button", { name: "Turn on" })).toBeDisabled();
});
