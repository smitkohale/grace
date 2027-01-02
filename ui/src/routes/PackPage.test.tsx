import { fireEvent, screen, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError, api, type ProjectSummary } from "../lib/api";
import { copyText } from "../lib/copy";
import { outside, type Pack } from "../lib/outside";
import { renderAt } from "../test/render";
import { PackPage } from "./PackPage";

vi.mock("../lib/api", async (original) => {
  const actual = await original<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, projects: vi.fn() } };
});
vi.mock("../lib/outside", async (original) => {
  const actual = await original<typeof import("../lib/outside")>();
  return { ...actual, outside: { pack: vi.fn() } };
});
vi.mock("../lib/copy", () => ({ copyText: vi.fn(), pasteKeys: () => "Ctrl+V" }));

const pack: Pack = {
  target: "chatgpt",
  text: "Please help me with my project.",
  tokens: 1234,
  budget: 2000,
  left_out: { rules: [], decisions: [], profile: [], left_off: [] },
};
const short: Pack = {
  ...pack,
  left_out: {
    rules: [{ id: "R7", text: "Name plants in Latin." }],
    decisions: [],
    profile: [],
    left_off: ["Files changed: menu.md"],
  },
};

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.projects).mockResolvedValue([
    { id: 3, name: "Maple & Moss" } as unknown as ProjectSummary,
  ]);
  vi.mocked(outside.pack).mockResolvedValue(pack);
  vi.mocked(copyText).mockResolvedValue(true);
});

const show = () => renderAt("/projects/3/pack", <PackPage id={3} />);

it("shows the text before it's copied, for the chat that's picked", async () => {
  show();
  expect(await screen.findByText(pack.text)).toBeInTheDocument();
  expect(
    screen.getByText("Everything fits: about 1,234 tokens. A token is a piece of a word."),
  ).toBeInTheDocument();
  expect(copyText).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("radio", { name: "Claude" }));
  expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Continue in Claude");
  expect(outside.pack).toHaveBeenLastCalledWith(3, "claude", undefined);
  fireEvent.click(await screen.findByRole("button", { name: "Copy for Claude" }));
  expect(await screen.findByText(/^Copied\. Open a new chat in Claude, press Ctrl\+V/)).toHaveRole(
    "status",
  );
  expect(copyText).toHaveBeenCalledWith(pack.text);
  expect(document.title).toBe("Continue in Claude: Maple & Moss · Grace");

  // What was said about one chat isn't said about the next.
  fireEvent.click(screen.getByRole("radio", { name: "Another chat" }));
  expect(screen.queryByText(/^Copied/)).not.toBeInTheDocument();
});

it("names what was left out, and can include it", async () => {
  vi.mocked(outside.pack).mockImplementation(async (_, __, budget) => (budget ? pack : short));
  show();
  const left = within(await screen.findByRole("region", { name: "Left out to keep it short" }));
  expect(left.getByText("Name plants in Latin.")).toBeInTheDocument();
  expect(left.getByText("Files changed: menu.md")).toBeInTheDocument();
  expect(left.queryByText("Decisions")).not.toBeInTheDocument();
  expect(
    screen.getByText("About 1,234 of at most 2,000 tokens. A token is a piece of a word."),
  ).toBeInTheDocument();
  fireEvent.click(left.getByRole("button", { name: "Include everything" }));
  const usual = await screen.findByRole("button", { name: "Back to the usual size" });
  expect(screen.queryByRole("region", { name: /^Left out/ })).not.toBeInTheDocument();
  fireEvent.click(usual);
  expect(await screen.findByRole("region", { name: /^Left out/ })).toBeInTheDocument();
});

it("says so when it couldn't copy", async () => {
  vi.mocked(copyText).mockResolvedValue(false);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Copy for ChatGPT" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Select the text below");
});

it("says why there's no text", async () => {
  const why = "Maple & Moss's folder isn't there any more.";
  vi.mocked(outside.pack).mockRejectedValue(new ApiError(400, JSON.stringify({ error: why })));
  show();
  expect(await screen.findByRole("alert")).toHaveTextContent(why);
  expect(screen.queryByRole("button", { name: /^Copy/ })).not.toBeInTheDocument();
  vi.mocked(outside.pack).mockResolvedValue(pack);
  fireEvent.click(screen.getByRole("button", { name: "Try again" }));
  expect(await screen.findByText(pack.text)).toBeInTheDocument();
});
