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
      undoGroup: vi.fn(async () => []),
    },
  };
});

const NOTE = "Where you left off in Maple & Moss, from Grace.\nLast asked: “Now add a test”";
const SWITCH = { name: "Tell new sessions where you left off" };

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.brief).mockResolvedValue({ on: false, text: NOTE });
  vi.mocked(api.briefPreview).mockResolvedValue({
    on: true,
    summary: "Tell each new Claude Code session in Maple & Moss where you left off.",
    changes: [
      {
        file: "settings.local.json",
        path: "C:/p/.claude/settings.local.json",
        summary: "Add Grace's hook to Claude Code, to tell new sessions where you left off",
        before: null,
        after: "{}\n",
        optional: false,
      },
    ],
  });
  vi.mocked(api.setBrief).mockResolvedValue({ group_id: 8, changes: [], problem: null });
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
      "Add Grace's hook to Claude Code, to tell new sessions where you left off",
    ),
  ).toBeInTheDocument();
  expect(api.setBrief).not.toHaveBeenCalled();

  vi.mocked(api.brief).mockResolvedValue({ on: true, text: NOTE });
  fireEvent.click(screen.getByRole("button", { name: "Turn on" }));
  await waitFor(() => expect(api.setBrief).toHaveBeenCalledWith(7, true, []));
  expect(
    await screen.findByText("Done. The next session in this project starts with the note."),
  ).toBeInTheDocument();
  expect(screen.getByRole("switch", SWITCH)).toBeChecked();

  vi.mocked(api.brief).mockResolvedValue({ on: false, text: NOTE });
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(api.undoGroup).toHaveBeenCalledWith(8));
  expect(await screen.findByText("Undone.")).toBeInTheDocument();
  await waitFor(() => expect(screen.getByRole("switch", SWITCH)).not.toBeChecked());
});

it("says when it's on but the note didn't get through", async () => {
  const why = "Grace couldn't start the hook: access is denied.";
  vi.mocked(api.setBrief).mockResolvedValue({ group_id: 8, changes: [], problem: why });
  renderWithQuery(<BriefSwitch projectId={7} />);
  fireEvent.click(await screen.findByRole("switch", SWITCH));
  await screen.findByText(/^Tell each new Claude Code session/);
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
