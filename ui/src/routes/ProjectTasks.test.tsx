import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type TaskList, type UserTask } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { ProjectTasks } from "./ProjectTasks";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      tasks: vi.fn(),
      addTask: vi.fn(),
      setTaskDone: vi.fn(),
      deleteTask: vi.fn(),
      restoreTask: vi.fn(),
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

const call: UserTask = {
  id: 1,
  project_path: "C:/p",
  text: "Call the café",
  created_at: "2026-12-16T10:00:00.000Z",
  done_at: null,
};
const order: UserTask = { ...call, id: 2, text: "Order tea", done_at: "2026-12-16T11:00:00.000Z" };
const at = (line_no: number) => ({ session_ref: 3, line_no, turn: 1 });
const list: TaskList = {
  yours: [call, order],
  sessions: [
    {
      session_ref: 3,
      session_id: "s-3",
      tool: "claude_code",
      title: "Fix the sprite sheet",
      last_active_at: null,
      tasks: [
        { text: "Read the code", status: "completed", at: at(7) },
        { text: "Fix the loader", status: "in_progress", at: at(9) },
        { text: "Add a test", status: "pending", at: at(8) },
      ],
    },
  ],
};

beforeEach(() => {
  vi.mocked(api.tasks).mockResolvedValue(list);
  vi.mocked(api.addTask).mockResolvedValue(call);
  vi.mocked(api.setTaskDone).mockResolvedValue(call);
  vi.mocked(api.deleteTask).mockResolvedValue(call);
  vi.mocked(api.restoreTask).mockResolvedValue(call);
});

describe("Tasks tab", () => {
  it("ticks your tasks off, and back on", async () => {
    renderWithQuery(<ProjectTasks id={7} />);
    const open = await screen.findByRole("checkbox", { name: "Call the café" });
    expect(open).not.toBeChecked();
    fireEvent.click(open);
    await waitFor(() => expect(api.setTaskDone).toHaveBeenCalledWith(7, 1, true));

    const done = screen.getByRole("checkbox", { name: "Order tea" });
    expect(done).toBeChecked();
    fireEvent.click(done);
    await waitFor(() => expect(api.setTaskDone).toHaveBeenCalledWith(7, 2, false));
  });

  it("adds a task, and says when it couldn't", async () => {
    renderWithQuery(<ProjectTasks id={7} />);
    const input = await screen.findByRole("textbox", { name: "Add a task" });
    fireEvent.change(input, { target: { value: "Buy ribbon" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    await waitFor(() => expect(api.addTask).toHaveBeenCalledWith(7, "Buy ribbon"));
    await waitFor(() => expect(input).toHaveValue(""));

    vi.mocked(api.addTask).mockRejectedValueOnce(
      new ApiError(400, JSON.stringify({ error: "Write the task first." })),
    );
    fireEvent.change(input, { target: { value: "?" } });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Write the task first.");
    expect(input).toHaveValue("?");
  });

  it("deletes a task and can undo it", async () => {
    renderWithQuery(<ProjectTasks id={7} />);
    fireEvent.click(await screen.findByRole("button", { name: "Delete “Call the café”" }));
    await waitFor(() => expect(api.deleteTask).toHaveBeenCalledWith(7, 1));
    expect(await screen.findByText("Deleted “Call the café”.")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    await waitFor(() => expect(api.restoreTask).toHaveBeenCalledWith(7, 1));
    await waitFor(() =>
      expect(screen.queryByText("Deleted “Call the café”.")).not.toBeInTheDocument(),
    );
  });

  it("shows each session's list, open tasks first, linked to where they changed", async () => {
    renderWithQuery(<ProjectTasks id={7} />);
    const session = within(await screen.findByRole("region", { name: "Fix the sprite sheet" }));
    expect(session.getByRole("link", { name: "Fix the loader" })).toHaveAttribute(
      "href",
      "/sessions/3/line/9",
    );
    const rows = session.getAllByRole("listitem").map((row) => row.textContent);
    expect(rows).toEqual(["In progressFix the loader", "To doAdd a test", "DoneRead the code"]);
    expect(session.getByText("1 done")).toBeInTheDocument();
  });

  it("says what will show up here when there's nothing yet", async () => {
    vi.mocked(api.tasks).mockResolvedValue({ yours: [], sessions: [] });
    renderWithQuery(<ProjectTasks id={7} />);
    expect(
      await screen.findByText(
        "No task lists yet. When an AI keeps one while it works, you'll see it here.",
      ),
    ).toBeInTheDocument();
  });
});
