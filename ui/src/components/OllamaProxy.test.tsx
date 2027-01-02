import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError } from "../lib/api";
import { copyText } from "../lib/copy";
import { type OllamaNow, outside } from "../lib/outside";
import { renderWithQuery } from "../test/render";
import { OllamaProxy } from "./OllamaProxy";

vi.mock("../lib/copy", () => ({ copyText: vi.fn(async () => true) }));
vi.mock("../lib/outside", async (original) => {
  const actual = await original<typeof import("../lib/outside")>();
  return { ...actual, outside: { ollama: vi.fn(), setOllama: vi.fn(), answerCloud: vi.fn() } };
});

const off: OllamaNow = {
  on: false,
  pages: [],
  cloud: {},
  running: false,
  trouble: null,
  address: "http://127.0.0.1:11435",
  waiting: [],
};
let now = off;
const scroll = vi.fn();
// jsdom has none.
Element.prototype.scrollIntoView = scroll;

beforeEach(() => {
  vi.clearAllMocks();
  now = off;
  vi.mocked(outside.ollama).mockImplementation(async () => now);
  vi.mocked(outside.setOllama).mockImplementation(async (change) => {
    now = { ...now, ...change, running: change.on ?? now.running };
    return now;
  });
  vi.mocked(outside.answerCloud).mockImplementation(async (model, allow) => {
    const { [model]: _, ...rest } = now.cloud;
    now = { ...now, waiting: [], cloud: allow === null ? rest : { ...rest, [model]: allow } };
    return now;
  });
});

const toggle = () => screen.findByRole("switch", { name: "Pass Ollama's chats through Grace" });
const refused = (status: number, error: string) => new ApiError(status, JSON.stringify({ error }));

it("is off at first, and says which address to use once it's on", async () => {
  renderWithQuery(<OllamaProxy />);
  expect(await toggle()).not.toBeChecked();
  expect(screen.queryByText(off.address)).not.toBeInTheDocument();
  fireEvent.click(await toggle());
  expect(await screen.findByText(off.address)).toBeInTheDocument();
  expect(outside.setOllama).toHaveBeenCalledWith({ on: true });
  expect(await toggle()).toBeChecked();
  expect(screen.getByText(/can't reach Ollama while this is off/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Copy the address" }));
  expect(await screen.findByText("Copied.")).toHaveRole("status");
  expect(copyText).toHaveBeenCalledWith(off.address);
});

it("stays off when it can't start, and says why", async () => {
  vi.mocked(outside.setOllama).mockRejectedValue(refused(409, "Another program is using it."));
  renderWithQuery(<OllamaProxy />);
  fireEvent.click(await toggle());
  expect(await screen.findByRole("alert")).toHaveTextContent("Another program is using it.");
  expect(await toggle()).not.toBeChecked();
});

it("says when it's on but doesn't run", async () => {
  now = { ...off, on: true, trouble: "Another program is using it." };
  renderWithQuery(<OllamaProxy />);
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent("It's on, but it isn't working. Another program is using it.");
  expect(screen.queryByText(off.address)).not.toBeInTheDocument();
});

it("asks about a cloud model, and can ask again", async () => {
  now = { ...off, on: true, running: true, waiting: ["big:cloud"] };
  renderWithQuery(<OllamaProxy />);
  const question = await screen.findByRole("group", {
    name: "An app wants to use big:cloud",
  });
  expect(question).toHaveAccessibleDescription(/runs on Ollama's computers/);
  // It comes up by itself, so it's read out, and doesn't take the keyboard.
  expect(question.closest("[aria-live=polite]")).toBeInTheDocument();
  expect(document.body).toHaveFocus();
  fireEvent.click(within(question).getByRole("button", { name: /^Let it go to Ollama/ }));
  const answers = within(await screen.findByRole("list", { name: /^Models that run on Ollama/ }));
  expect(outside.answerCloud).toHaveBeenCalledWith("big:cloud", true);
  expect(answers.getByText("You said yes")).toBeInTheDocument();
  expect(screen.queryByRole("group", { name: /^An app/ })).not.toBeInTheDocument();
  expect(screen.getByRole("heading", { level: 2 })).toHaveFocus();
  fireEvent.click(answers.getByRole("button", { name: "Ask me again about big:cloud" }));
  await waitFor(() => expect(screen.queryByText("You said yes")).not.toBeInTheDocument());
  expect(outside.answerCloud).toHaveBeenLastCalledWith("big:cloud", null);
});

it("comes into view when the page opens with a question, and not later", async () => {
  now = { ...off, on: true, running: true, waiting: ["big:cloud"] };
  const { unmount } = renderWithQuery(<OllamaProxy />);
  await screen.findByRole("group", { name: /^An app/ });
  await waitFor(() => expect(scroll).toHaveBeenCalledTimes(1));
  unmount();
  // The person is busy on the page already: it doesn't move under them.
  now = { ...now, waiting: [] };
  renderWithQuery(<OllamaProxy />);
  await toggle();
  now = { ...now, waiting: ["big:cloud"] };
  await screen.findByRole("group", { name: /^An app/ });
  expect(scroll).toHaveBeenCalledTimes(1);
});

it("keeps it on this computer when the person says so", async () => {
  now = { ...off, on: true, running: true, waiting: ["big:cloud"] };
  renderWithQuery(<OllamaProxy />);
  fireEvent.click(await screen.findByRole("button", { name: /^Keep it here/ }));
  expect(await screen.findByText("You said no")).toBeInTheDocument();
  expect(outside.answerCloud).toHaveBeenCalledWith("big:cloud", false);
});

it("doesn't take a double-click for an answer to the next question", async () => {
  now = { ...off, on: true, running: true, waiting: ["big:cloud", "other:cloud"] };
  vi.mocked(outside.answerCloud).mockImplementation(async (model, allow) => {
    const waiting = now.waiting.filter((one) => one !== model);
    now = { ...now, waiting, cloud: { ...now.cloud, [model]: allow === true } };
    return now;
  });
  renderWithQuery(<OllamaProxy />);
  fireEvent.click(await screen.findByRole("button", { name: /^Let it go to Ollama.*big:cloud/ }));
  await waitFor(() => expect(screen.getAllByRole("group", { name: /^An app/ })).toHaveLength(1));
  const next = screen.getByRole("button", { name: /^Let it go to Ollama.*other:cloud/ });
  fireEvent.click(next);
  expect(outside.answerCloud).toHaveBeenCalledTimes(1);
  // Once there was time to read it, it can be answered.
  await new Promise((done) => setTimeout(done, 700));
  fireEvent.click(next);
  await waitFor(() => expect(outside.answerCloud).toHaveBeenLastCalledWith("other:cloud", true));
});

it("lets a web page in, and takes it off the list", async () => {
  now = { ...off, on: true, running: true };
  renderWithQuery(<OllamaProxy />);
  const field = await screen.findByLabelText("Address of the page");
  vi.mocked(outside.setOllama).mockRejectedValueOnce(refused(400, "That isn't an address."));
  fireEvent.change(field, { target: { value: "x" } });
  fireEvent.click(screen.getByRole("button", { name: "Add" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("That isn't an address.");
  expect(field).toHaveValue("x");
  fireEvent.change(field, { target: { value: "http://localhost:3000" } });
  fireEvent.click(screen.getByRole("button", { name: "Add" }));
  const remove = await screen.findByRole("button", { name: "Remove http://localhost:3000" });
  expect(outside.setOllama).toHaveBeenLastCalledWith({ pages: ["http://localhost:3000"] });
  expect(field).toHaveValue("");
  fireEvent.click(remove);
  await waitFor(() => expect(remove).not.toBeInTheDocument());
  expect(outside.setOllama).toHaveBeenLastCalledWith({ pages: [] });
});
