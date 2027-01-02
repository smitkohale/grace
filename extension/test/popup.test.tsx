import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, test, vi } from "vitest";
import { App, type Outside } from "../entrypoints/popup/App.tsx";
import { GraceError, type Trouble } from "../lib/grace.ts";

const chat = {
  site: "claude" as const,
  chat_id: "abc",
  url: "https://claude.ai/chat/abc",
  title: "Spring menu",
  messages: [
    { role: "user" as const, text: "Hi" },
    { role: "assistant" as const, text: "Hello" },
  ],
};
const fail = (kind: Trouble) => () => Promise.reject(new GraceError(kind));

/** Everything outside the popup, paired and on claude.ai, and all going well. */
function setUp() {
  const grace = {
    projects: vi.fn(async () => [
      { id: 1, name: "Maple & Moss" },
      { id: 2, name: "Harbour Notes" },
    ]),
    pack: vi.fn(async (project: number) => `Context of ${project}`),
    save: vi.fn(async () => "save-1"),
    undoSave: vi.fn(async () => {}),
    unpair: vi.fn(async () => {}),
  };
  const kept: { token?: string; project?: number | null } = { token: "t" };
  const outside = {
    pair: vi.fn(async () => "new-token"),
    connect: vi.fn(() => grace),
    recall: vi.fn(async () => ({ ...kept })),
    remember: vi.fn(async (more: object) => void Object.assign(kept, more)),
    forget: vi.fn(async () => {
      delete kept.token;
      delete kept.project;
    }),
    openTab: vi.fn<Outside["openTab"]>(async () => ({ id: 7, site: "claude" })),
    insert: vi.fn<Outside["insert"]>(async () => ({ done: true })),
    read: vi.fn<Outside["read"]>(async () => ({ chat })),
    copy: vi.fn(async () => {}),
  } satisfies Outside;
  return { grace, outside, kept };
}

let { grace, outside, kept } = setUp();
beforeEach(() => {
  ({ grace, outside, kept } = setUp());
});

const button = (name: string) => screen.findByRole("button", { name });
const press = async (name: string) => fireEvent.click(await button(name));
async function pick(name: string) {
  const list = await screen.findByLabelText("Project");
  const option = screen.getByRole<HTMLOptionElement>("option", { name });
  fireEvent.change(list, { target: { value: option.value } });
}

test("pairs with the code, spaces and all, and carries on", async () => {
  kept.token = undefined;
  render(<App outside={outside} />);
  fireEvent.change(await screen.findByLabelText("Code from Grace"), {
    target: { value: "123 456" },
  });
  await press("Agree and pair");
  await button("Add my project info");
  expect(outside.pair).toHaveBeenCalledWith("123456");
  expect(kept.token).toBe("new-token");
});

// The store asks for this before anything is collected (docs/store/rules.md).
test("says what it reads and where that goes, and asks for a yes, before pairing", async () => {
  kept.token = undefined;
  render(<App outside={outside} />);
  const agree = await button("Agree and pair");
  const about = screen.getByRole("region", { name: "What I read, and where it goes" });
  expect(about).toHaveTextContent("only when you press its button");
  expect(about).toHaveTextContent("its messages, title and address");
  expect(about).toHaveTextContent("the Grace app on this computer, and nowhere else");
  expect(about).toHaveTextContent("Grace keeps the chat and can quote it in your project info");
  expect(agree).toHaveAccessibleDescription(expect.stringContaining("and nowhere else"));
  expect(outside.pair).not.toHaveBeenCalled();
  expect(outside.openTab).not.toHaveBeenCalled();
  expect(outside.read).not.toHaveBeenCalled();
});

test("asks for six digits before asking Grace", async () => {
  kept.token = undefined;
  render(<App outside={outside} />);
  fireEvent.change(await screen.findByLabelText("Code from Grace"), { target: { value: "123" } });
  await press("Agree and pair");
  expect(await screen.findByRole("alert")).toHaveTextContent("six digits");
  expect(outside.pair).not.toHaveBeenCalled();
});

test("a wrong code is explained, and can be tried again", async () => {
  kept.token = undefined;
  outside.pair.mockImplementationOnce(fail("bad-code"));
  render(<App outside={outside} />);
  fireEvent.change(await screen.findByLabelText("Code from Grace"), {
    target: { value: "123456" },
  });
  await press("Agree and pair");
  expect(await screen.findByRole("alert")).toHaveTextContent("That code didn't work");
  await press("Agree and pair");
  await button("Add my project info");
});

test("adds the info of the chosen project, and says that it isn't sent", async () => {
  render(<App outside={outside} />);
  await button("Add my project info");
  await pick("Harbour Notes");
  await press("Add my project info");
  expect(await screen.findByText(/send it yourself/)).toBeInTheDocument();
  expect(grace.pack).toHaveBeenCalledWith(2, "claude");
  expect(outside.insert).toHaveBeenCalledWith({ id: 7, site: "claude" }, "Context of 2");
  expect(kept.project).toBe(2);
});

test("starts with the project chosen last time", async () => {
  kept.project = 2;
  render(<App outside={outside} />);
  expect(await screen.findByLabelText("Project")).toHaveDisplayValue("Harbour Notes");
});

test("a project that's gone since gives way to the latest", async () => {
  kept.project = 99;
  render(<App outside={outside} />);
  expect(await screen.findByLabelText("Project")).toHaveDisplayValue("Maple & Moss");
});

test("inserts exactly what it showed", async () => {
  render(<App outside={outside} />);
  await press("See what goes in");
  expect(await screen.findByText("Context of 1")).toBeInTheDocument();
  grace.pack.mockResolvedValue("Something newer");
  await press("Add my project info");
  await screen.findByText(/send it yourself/);
  expect(outside.insert).toHaveBeenCalledWith(expect.anything(), "Context of 1");
});

test("another project's info isn't left on show", async () => {
  render(<App outside={outside} />);
  await press("See what goes in");
  await screen.findByText("Context of 1");
  await pick("Harbour Notes");
  expect(screen.queryByText("Context of 1")).not.toBeInTheDocument();
});

test("when the box isn't found, offers to copy instead", async () => {
  outside.insert.mockResolvedValue({ problem: "no-box" });
  render(<App outside={outside} />);
  await press("Add my project info");
  expect(await screen.findByRole("alert")).toHaveTextContent("can't find the chat box");
  await press("Copy it instead");
  expect(await screen.findByText(/Paste it into the chat box/)).toBeInTheDocument();
  expect(outside.copy).toHaveBeenCalledWith("Context of 1");
});

test("saves the chat, says how much, and takes it back", async () => {
  render(<App outside={outside} />);
  await press("Save this chat");
  expect(await screen.findByText(/Saved 2 messages to Maple & Moss/)).toBeInTheDocument();
  expect(grace.save).toHaveBeenCalledWith(chat, 1);
  await press("Undo");
  expect(await screen.findByText(/took that save back/)).toBeInTheDocument();
  expect(grace.undoSave).toHaveBeenCalledWith("save-1");
});

test("an undo that didn't work can be tried again", async () => {
  grace.undoSave.mockImplementationOnce(fail("unreachable"));
  render(<App outside={outside} />);
  await press("Save this chat");
  await press("Undo");
  expect(await screen.findByRole("alert")).toHaveTextContent("can't reach Grace");
  await press("Undo");
  expect(await screen.findByText(/took that save back/)).toBeInTheDocument();
});

test("a chat can belong to no project, which has no info to add", async () => {
  render(<App outside={outside} />);
  await button("Add my project info");
  await pick("No project");
  expect(screen.queryByRole("button", { name: "Add my project info" })).not.toBeInTheDocument();
  await press("Save this chat");
  await screen.findByText(/Saved 2 messages to Grace/);
  expect(grace.save).toHaveBeenCalledWith(chat, null);
});

test.each([
  ["empty", "nothing to save yet"],
  ["unknown-page", "I don't recognise this page"],
  ["one-side", "only one side of this chat"],
  ["no-page", "Reload it"],
] as const)("when the page is %s, saves nothing and says why", async (problem, words) => {
  outside.read.mockResolvedValue({ problem });
  render(<App outside={outside} />);
  await press("Save this chat");
  expect(await screen.findByRole("alert")).toHaveTextContent(words);
  expect(grace.save).not.toHaveBeenCalled();
});

test("a save without an answer isn't called saved, or lost", async () => {
  grace.save.mockImplementation(fail("timeout"));
  render(<App outside={outside} />);
  await press("Save this chat");
  expect(await screen.findByRole("alert")).toHaveTextContent("can't tell whether");
});

test("two quick presses save once", async () => {
  render(<App outside={outside} />);
  const save = await button("Save this chat");
  fireEvent.click(save);
  fireEvent.click(save);
  await screen.findByText(/Saved 2 messages/);
  expect(grace.save).toHaveBeenCalledTimes(1);
});

test("while it works on one thing, the buttons show that they wait", async () => {
  let finish = (_id: string) => {};
  grace.save.mockImplementation(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  render(<App outside={outside} />);
  await press("Save this chat");
  const insert = await button("Add my project info");
  expect(insert).toHaveAttribute("aria-disabled", "true");
  await waitFor(() => expect(grace.save).toHaveBeenCalled());
  finish("save-1");
  await screen.findByText(/Saved 2 messages/);
  expect(insert).toHaveAttribute("aria-disabled", "false");
});

test("on any other page, says where it works", async () => {
  outside.openTab.mockResolvedValue(null);
  render(<App outside={outside} />);
  expect(await screen.findByText(/Open a chat on ChatGPT, Claude or Gemini/)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: "Save this chat" })).not.toBeInTheDocument();
});

test("when Grace isn't open, says so and tries again", async () => {
  grace.projects.mockImplementationOnce(fail("unreachable"));
  render(<App outside={outside} />);
  expect(await screen.findByRole("alert")).toHaveTextContent("Open the Grace app");
  await press("Try again");
  await button("Add my project info");
});

test("an older Grace is told apart from a missing project", async () => {
  grace.projects.mockImplementationOnce(fail("gone"));
  render(<App outside={outside} />);
  expect(await screen.findByRole("alert")).toHaveTextContent("too old");
});

test("when Grace forgot this browser, asks to pair again", async () => {
  grace.projects.mockImplementationOnce(fail("unpaired"));
  render(<App outside={outside} />);
  expect(await screen.findByRole("alert")).toHaveTextContent("Pair it again");
  await screen.findByLabelText("Code from Grace");
  expect(kept.token).toBeUndefined();
});

test("unpairs, also when Grace can't be reached", async () => {
  grace.unpair.mockImplementation(fail("unreachable"));
  render(<App outside={outside} />);
  await press("Unpair this browser");
  await screen.findByLabelText("Code from Grace");
  await waitFor(() => expect(kept.token).toBeUndefined());
  // Grace still lists it, and only she can end that now.
  expect(screen.getByRole("alert")).toHaveTextContent("open Settings in the Grace app");
});
