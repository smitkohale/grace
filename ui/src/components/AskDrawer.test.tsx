import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { type Ais, api, type ChatMessage, type Found, type ProjectSummary } from "../lib/api";
import { renderAt } from "../test/render";
import { AppShell } from "./AppShell";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  const names = ["chat", "askGrace", "sendQuestion", "stopAnswer", "setChatChange", "clearChat"];
  const more = ["ais", "pickAi", "saveAi", "projects"];
  const mocked = Object.fromEntries([...names, ...more].map((name) => [name, vi.fn()]));
  return { ...actual, api: { ...actual.api, ...mocked } };
});

const decision: Found = {
  kind: "decision",
  text: "We chose pnpm because npm installs were slow.",
  project_name: "Maple & Moss",
  project_path: "/work/maple",
  tool: null,
  at: "2026-12-12",
  session_ref: null,
  line_no: null,
  turn: null,
  file: "/work/maple/.grace/keep.toml",
  id: "D1",
};
const asked: Found = {
  ...decision,
  kind: "asked",
  text: "Switch to pnpm",
  tool: "codex",
  session_ref: 4,
  line_no: 12,
};
const message: ChatMessage = {
  id: 1,
  asked_at: "2027-01-01T10:00:00Z",
  project_path: null,
  question: "Why no npm?",
  notes: [decision, asked],
  state: "found",
  provider: null,
  model: null,
  preview: null,
  answer: null,
  by_grace: false,
  cited: [],
  cut: false,
  trouble: null,
  changes: [],
};
const ais: Ais = {
  chosen: null,
  set_up: [
    {
      id: "groq",
      name: "Groq",
      kind: "open_ai",
      address: "https://api.groq.com/openai/v1",
      model: "big",
    },
  ],
  presets: [],
  ollama: [
    { id: "small:2b", cloud: false, bytes: 1 },
    { id: "huge:cloud", cloud: true, bytes: 1 },
  ],
};

function open(messages: ChatMessage[], path = "/home") {
  vi.mocked(api.chat).mockResolvedValue({ messages });
  const location = renderAt(path, <AppShell>…</AppShell>);
  fireEvent.keyDown(window, { key: "k", ctrlKey: true });
  return location;
}

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.ais).mockResolvedValue(ais);
  vi.mocked(api.projects).mockResolvedValue([
    { id: 7, name: "Maple & Moss", path: "/work/maple" } as ProjectSummary,
  ]);
  return () => {
    const close = screen.queryByRole("button", { name: "Close Ask Grace" });
    if (close) fireEvent.click(close);
  };
});

describe("Ask Grace", () => {
  it("opens with the keyboard, asks about the project on screen, and closes with Escape", async () => {
    open([], "/projects/7/tasks");
    vi.mocked(api.askGrace).mockResolvedValue(message);
    const field = screen.getByRole("textbox", { name: "Your question" });
    expect(field).toHaveFocus();
    fireEvent.change(field, { target: { value: "Why no npm?" } });
    fireEvent.keyDown(field, { key: "Enter" });
    expect(await screen.findByText("What I found")).toBeInTheDocument();
    expect(api.askGrace).toHaveBeenCalledWith("Why no npm?", 7);
    expect(field).toHaveValue("");
    fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByRole("complementary", { name: "Ask Grace" })).toBeNull();
    expect(screen.getByRole("button", { name: "Ask Grace" })).toHaveFocus();
  });

  it("links each source to where it is", async () => {
    open([message]);
    await waitFor(() =>
      expect(screen.getByRole("link", { name: "Open: Source 1" })).toHaveAttribute(
        "href",
        "/projects/7",
      ),
    );
    expect(screen.getByRole("link", { name: "Open: Source 2" })).toHaveAttribute(
      "href",
      "/sessions/4/line/12",
    );
  });

  it("labels an AI's answer, and links only numbers of real notes", async () => {
    const answer = "Slow installs [1, 2]. See [9], <img src=x> and [a link](https://evil.example).";
    open([{ ...message, state: "answered", model: "small:2b", answer, cited: [1, 2] }]);
    expect(await screen.findByText("Model opinion")).toBeInTheDocument();
    expect(await screen.findByRole("link", { name: "Source 1" })).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Source 2" })).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "Source 9" })).toBeNull();
    expect(screen.queryByRole("img", { name: "" })).toBeNull();
    expect(screen.queryByRole("link", { name: "a link" })).toBeNull();
  });

  it("shows exactly what goes to a cloud, and sends it only when pressed", async () => {
    const preview = {
      to: "Groq",
      address: "https://api.groq.com/openai/v1/chat/completions",
      cloud: true,
      note: null,
      notes: 2,
      earlier: 1,
      hidden: 1,
      body: '{ "model": "big" }',
    };
    const ready: ChatMessage = { ...message, state: "ready", model: "big", preview };
    open([ready]);
    expect(await screen.findByText("Going to Groq (cloud)")).toBeInTheDocument();
    expect(
      screen.getByText(
        "Your question, what was said just before it, and 2 notes. 1 secret or email address hidden.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByLabelText("See it all")).toHaveValue('{ "model": "big" }');
    const send = screen.getByRole("button", { name: "Send" });
    // An old one never takes the keyboard from what's being typed.
    expect(screen.getByRole("textbox", { name: "Your question" })).toHaveFocus();
    expect(api.sendQuestion).not.toHaveBeenCalled();
    vi.mocked(api.sendQuestion).mockResolvedValue({ ...ready, state: "sent" });
    fireEvent.click(send);
    expect(await screen.findByRole("button", { name: "Stop" })).toBeInTheDocument();
    expect(api.sendQuestion).toHaveBeenCalledWith(1);
    expect(screen.getByRole("textbox", { name: "Your question" })).toHaveFocus();
  });

  it("shows a new preview without putting the keyboard on Send", async () => {
    const preview = {
      to: "Groq",
      address: "https://api.groq.com/openai/v1/chat/completions",
      cloud: true,
      note: null,
      notes: 2,
      earlier: 0,
      hidden: 0,
      body: "{}",
    };
    open([]);
    vi.mocked(api.askGrace).mockResolvedValue({ ...message, state: "ready", preview });
    const field = await screen.findByRole("textbox", { name: "Your question" });
    fireEvent.change(field, { target: { value: "Why no npm?" } });
    fireEvent.keyDown(field, { key: "Enter" });
    const heading = await screen.findByRole("heading", { name: "Going to Groq (cloud)" });
    await waitFor(() => expect(heading).toHaveFocus());
    expect(screen.getByText(/^Not sent yet/)).toBeInTheDocument();
  });

  it("changes a task only when pressed, with Undo", async () => {
    const change = {
      kind: "add" as const,
      project_name: "Maple & Moss",
      text: "Order tiles",
      from: null,
      task_id: null,
      done: false,
    };
    const answered: ChatMessage = {
      ...message,
      state: "answered",
      answer: null,
      changes: [change],
    };
    open([answered]);
    const button = await screen.findByRole("button", {
      name: "Add a task to Maple & Moss: “Order tiles”",
    });
    expect(screen.queryByText(/names no source/)).toBeNull();
    expect(api.setChatChange).not.toHaveBeenCalled();
    vi.mocked(api.setChatChange).mockResolvedValue({
      ...answered,
      changes: [{ ...change, task_id: 3, done: true }],
    });
    fireEvent.click(button);
    fireEvent.click(await screen.findByRole("button", { name: "Undo" }));
    await waitFor(() => expect(api.setChatChange).toHaveBeenLastCalledWith(1, 0, false));
  });

  it("says which AIs are on this computer and which aren't", async () => {
    open([]);
    const picker = screen.getByRole("combobox", { name: "Who answers" });
    await within(picker).findByRole("option", { name: "small:2b (on this computer)" });
    const names = within(picker)
      .getAllByRole("option")
      .map((option) => option.textContent);
    expect(names).toEqual([
      "No AI: just what I find",
      "small:2b (on this computer)",
      "Ollama: huge:cloud (cloud)",
      "Groq: big (cloud)",
    ]);
    expect(screen.getByText("(cloud): runs on the company's computers, not yours.")).toBeVisible();
    vi.mocked(api.saveAi).mockResolvedValue({ ...ais, chosen: "ollama" });
    fireEvent.change(picker, { target: { value: "ollama/small:2b" } });
    await waitFor(() => expect(api.saveAi).toHaveBeenCalledWith("ollama", { model: "small:2b" }));
  });

  it("clears the chat after asking once more", async () => {
    open([message]);
    vi.mocked(api.clearChat).mockResolvedValue({ messages: [] });
    fireEvent.click(await screen.findByRole("button", { name: "Clear this chat" }));
    expect(api.clearChat).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Clear it" }));
    expect(await screen.findByText(/Ask me what you decided/)).toBeInTheDocument();
  });
});
