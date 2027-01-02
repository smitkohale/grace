import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError, api, type PlannedChange, type ProjectSummary } from "../lib/api";
import { type BackPreview, safeStop, type WentBack } from "../lib/safeStop";
import { renderWithQuery } from "../test/render";
import { SafeStopBack } from "./SafeStopBack";

const maple = { id: 7, name: "Maple & Moss", has_rules: true } as ProjectSummary;
const preview: BackPreview = {
  checkpoint: {
    id: "cp-1",
    made_ms: Date.parse("2027-01-01T08:00:00Z"),
    reason: "risky_command",
    branch: "main",
  },
  files: [
    { path: "menu.txt", what: "changes" },
    { path: "prices.txt", what: "appears" },
    { path: "notes.txt", what: "goes" },
  ],
  staged: [],
  files_only: false,
  left_alone: [{ path: ".env", why: "credentials" }],
  head_moved: true,
  commits_since: 2,
  seen: "seen-1",
};
const undo = { ...preview.checkpoint, id: "cp-2", reason: "before_restore" as const };
const went: WentBack = { undo, did: preview, kept: null, problem: null };
const refuse = (kind: string, error: string, about?: unknown) =>
  new ApiError(409, JSON.stringify({ error, stop: { kind, about } }));
const show = (at = "cp-1") => renderWithQuery(<SafeStopBack project={7} checkpoint={at} />);

beforeEach(() => {
  vi.restoreAllMocks();
  vi.spyOn(api, "projects").mockResolvedValue([maple]);
  vi.spyOn(api, "connectPreview").mockResolvedValue({ changes: [] });
  vi.spyOn(safeStop, "look").mockResolvedValue(preview);
});

it("says in plain words what would change, and changes nothing without a yes", async () => {
  const goBack = vi.spyOn(safeStop, "goBack").mockResolvedValue(went);
  show();
  expect(await screen.findByText("3 files would change.")).toBeVisible();
  expect(screen.getByRole("heading", { name: "Go back to this save point?" })).toBeVisible();
  expect(screen.getByText("1 file goes away, because it wasn't there then")).toBeVisible();
  expect(screen.getByText("1 file goes back to how it was")).toBeVisible();
  expect(screen.getByText("1 file comes back")).toBeVisible();
  expect(screen.getByText("2 commits made since then stay.")).toBeVisible();
  expect(screen.getByText(", can hold passwords or keys")).toBeInTheDocument();
  expect(screen.getByText(/^Stop the AI in this project first/)).toBeVisible();
  expect(goBack).not.toHaveBeenCalled();

  fireEvent.click(screen.getByRole("button", { name: "Go back" }));
  const done = await screen.findByRole("heading", {
    name: "Done. Your files are as they were then.",
  });
  // With exactly what was on the screen.
  expect(goBack).toHaveBeenCalledWith(7, "cp-1", "seen-1");
  expect(done).toHaveFocus();
  expect(screen.getByText("The AI hears about it with your next message.")).toBeVisible();
  expect(screen.getByRole("link", { name: "Undo" })).toHaveAttribute(
    "href",
    "/projects/7/safe-stop/cp-2",
  );
  expect(screen.queryByRole("button", { name: "Go back" })).toBeNull();
});

it("shows the new preview when the files changed meanwhile, and asks again", async () => {
  const goBack = vi
    .spyOn(safeStop, "goBack")
    .mockRejectedValueOnce(refuse("changed", "The folder changed."))
    .mockResolvedValue(went);
  show();
  await screen.findByText("3 files would change.");
  const files = [...preview.files, { path: "new.txt", what: "goes" as const }];
  vi.mocked(safeStop.look).mockResolvedValue({ ...preview, files, seen: "seen-2" });
  fireEvent.click(screen.getByRole("button", { name: "Go back" }));
  expect(await screen.findByText("4 files would change.")).toBeVisible();
  expect(screen.getByRole("alert")).toHaveTextContent("so I changed nothing");
  expect(goBack).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "Go back" }));
  await waitFor(() => expect(goBack).toHaveBeenLastCalledWith(7, "cp-1", "seen-2"));
});

it("says where the files are when it was cut off partway", async () => {
  const about = { undo: "abc", kept: "C:/p/.git/grace/kept-1", why: "" };
  const error = refuse("halfway", "Some files are still missing.", about);
  vi.spyOn(safeStop, "goBack").mockRejectedValue(error);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Go back" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Some files are still missing.Going back stopped partway. I still have the files: C:/p/.git/grace/kept-1",
  );
});

it("calls undoing by its name", async () => {
  vi.mocked(safeStop.look).mockResolvedValue({ ...preview, checkpoint: undo });
  vi.spyOn(safeStop, "goBack").mockResolvedValue({
    ...went,
    did: { ...preview, checkpoint: undo },
  });
  show("cp-2");
  expect(await screen.findByRole("heading", { name: "Undo going back?" })).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Undo going back" }));
  expect(await screen.findByRole("heading", { name: /^Undone\./ })).toBeVisible();
  expect(screen.getByText(/^If the AI already heard/)).toBeVisible();
});

it("has nothing to press when nothing would change, or it's gone", async () => {
  vi.mocked(safeStop.look).mockResolvedValue({ ...preview, files: [] });
  const { unmount } = show();
  expect(await screen.findByText(/already as they were then/)).toBeVisible();
  expect(screen.queryByRole("button", { name: "Go back" })).toBeNull();
  unmount();
  const gone = "This save point isn't there any more.";
  vi.mocked(safeStop.look).mockRejectedValue(refuse("gone", gone));
  show();
  expect(await screen.findByRole("alert")).toHaveTextContent(gone);
  expect(screen.queryByRole("button")).toBeNull();
});

it("says when the AI won't hear of it, and where the originals are", async () => {
  vi.spyOn(safeStop, "goBack").mockResolvedValue({
    ...went,
    kept: "C:/p/.git/grace/kept-1",
    problem: "Save points are off in this project.",
  });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Go back" }));
  expect(
    await screen.findByText(
      "Tell the AI yourself that you went back. Save points are off in this project.",
    ),
  ).toBeVisible();
  expect(screen.getByText("C:/p/.git/grace/kept-1")).toBeVisible();
});

it("offers to write the rules again when going back took them out of AGENTS.md", async () => {
  const change: PlannedChange = {
    file: "AGENTS.md",
    path: "C:/p/AGENTS.md",
    summary: "Update the rules block in AGENTS.md",
    before: "old",
    after: "new",
    optional: false,
  };
  vi.mocked(api.connectPreview).mockResolvedValue({ changes: [change] });
  const files = [{ path: "AGENTS.md", what: "changes" as const }];
  vi.spyOn(safeStop, "goBack").mockResolvedValue({ ...went, did: { ...preview, files } });
  const made = { id: 31 } as Awaited<ReturnType<typeof api.undoChange>>;
  const connect = vi.spyOn(api, "connect").mockResolvedValue([made]);
  const undoChange = vi.spyOn(api, "undoChange").mockResolvedValue(made);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Go back" }));
  expect(await screen.findByText("Update the rules block in AGENTS.md")).toBeVisible();
  expect(connect).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Write them again" }));
  expect(await screen.findByText("Done. Your AIs get your latest rules again.")).toBeVisible();
  expect(connect).toHaveBeenCalledWith(7, ["AGENTS.md"]);
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  await waitFor(() => expect(undoChange).toHaveBeenCalledWith(31));
});
