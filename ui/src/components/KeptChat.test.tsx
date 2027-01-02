import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError, type ToolId } from "../lib/api";
import { type OllamaRequest, outside } from "../lib/outside";
import { renderAt } from "../test/render";
import { KeptChat } from "./KeptChat";

vi.mock("../lib/outside", async (original) => {
  const actual = await original<typeof import("../lib/outside")>();
  return { ...actual, outside: { requests: vi.fn(), deleteChat: vi.fn(async () => {}) } };
});

const fits: OllamaRequest = {
  at: "2026-12-30T10:00:00Z",
  path: "/api/chat",
  model: "small:2b",
  size: { low: 1200, high: 1900 },
  window: { tokens: 4096, source: "model" },
  largest: 131072,
  fit: "fits",
  refuses: false,
  rules_at_risk: [],
};
const long: OllamaRequest = {
  ...fits,
  size: { low: 5000, high: 7000 },
  fit: "too_long",
  rules_at_risk: [
    { id: "R1", text: "Use pnpm, never npm.", certain: true },
    { id: "R2", text: "Name plants in Latin.", certain: false },
  ],
};

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(outside.requests).mockResolvedValue([fits, long]);
});

const show = (tool: ToolId = "ollama") =>
  renderAt("/sessions/7", <KeptChat session={{ id: 7, tool }} />);

it("leads with the last request, and names the rules the model doesn't get", async () => {
  show();
  expect(await screen.findByText("It's too long, so Ollama cuts the start.")).toBeInTheDocument();
  expect(screen.getByText("5,000 to 7,000 tokens sent, and the model holds 4,096.")).toBeVisible();
  const cut = screen.getByText("The model doesn't get:").parentElement;
  expect(cut).toHaveTextContent("Use pnpm, never npm.");
  expect(cut).not.toHaveTextContent("Latin");
  expect(screen.getByText("The model may not get:").parentElement).toHaveTextContent("Latin");
  expect(screen.getByText(/raise “context length” in Ollama's settings\.$/)).toBeInTheDocument();
  expect(screen.getByText("1 earlier request")).toBeInTheDocument();
  expect(screen.getByText("The whole chat fits.")).toBeInTheDocument();
});

it("sends the person to the app when that set the size", async () => {
  vi.mocked(outside.requests).mockResolvedValue([
    { ...long, window: { tokens: 4096, source: "request" } },
  ]);
  show();
  expect(await screen.findByText(/in the app that sent this\.$/)).toBeInTheDocument();
});

it("says to start over when no window is large enough, and when Ollama refuses", async () => {
  vi.mocked(outside.requests).mockResolvedValue([{ ...long, largest: 4096, refuses: true }]);
  show();
  expect(await screen.findByText(/^It's too long, so Ollama refuses it/)).toBeInTheDocument();
  expect(screen.getByText(/Start a new one\.$/)).toBeInTheDocument();
  expect(screen.queryByText("The model doesn't get:")).not.toBeInTheDocument();
});

it("asks before it deletes", async () => {
  const location = show();
  fireEvent.click(await screen.findByRole("button", { name: "Delete this chat" }));
  expect(screen.getByRole("group", { name: "Delete this chat for good?" })).toHaveTextContent(
    "can't be undone",
  );
  const keep = screen.getByRole("button", { name: "Keep it" });
  expect(keep).toHaveFocus();
  fireEvent.click(keep);
  expect(outside.deleteChat).not.toHaveBeenCalled();
  const remove = screen.getByRole("button", { name: "Delete this chat" });
  expect(remove).toHaveFocus();
  fireEvent.click(remove);
  fireEvent.click(screen.getByRole("button", { name: "Delete for good" }));
  await waitFor(() => expect(location.history.at(-1)).toBe("/sessions"));
  expect(outside.deleteChat).toHaveBeenCalledWith(7);
});

it("stays when it couldn't delete", async () => {
  vi.mocked(outside.deleteChat).mockRejectedValueOnce(
    new ApiError(500, JSON.stringify({ error: "The file is in use." })),
  );
  const location = show("chatgpt");
  fireEvent.click(await screen.findByRole("button", { name: "Delete this chat" }));
  fireEvent.click(screen.getByRole("button", { name: "Delete for good" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("The file is in use.");
  expect(location.history.at(-1)).toBe("/sessions/7");
});

it("has no requests for a web chat, and nothing for other AIs' sessions", () => {
  show("gemini");
  expect(screen.getByRole("button", { name: "Delete this chat" })).toBeInTheDocument();
  expect(outside.requests).not.toHaveBeenCalled();
  show("claude_code");
  expect(screen.getAllByRole("button")).toHaveLength(1);
});
