import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError } from "../lib/api";
import { type ExtensionNow, outside } from "../lib/outside";
import { renderWithQuery } from "../test/render";
import { BrowserPairing } from "./BrowserPairing";

vi.mock("../lib/outside", async (original) => {
  const actual = await original<typeof import("../lib/outside")>();
  return {
    ...actual,
    outside: { extension: vi.fn(), showCode: vi.fn(), hideCode: vi.fn(), unpair: vi.fn() },
  };
});

const none: ExtensionNow = {
  address: "http://127.0.0.1:24723",
  listening: false,
  trouble: null,
  code: null,
  browsers: [],
};
const edge = { id: 1, name: "Edge on Windows", paired_at: new Date().toISOString() };
const chrome = { id: 2, name: "Chrome on Windows", paired_at: new Date().toISOString() };
const code = { digits: "042517", expires_at: new Date(Date.now() + 300_000).toISOString() };
let now = none;

beforeEach(() => {
  vi.clearAllMocks();
  now = none;
  vi.mocked(outside.extension).mockImplementation(async () => now);
  const set = (next: Partial<ExtensionNow>) => async () => {
    now = { ...now, ...next };
    return now;
  };
  vi.mocked(outside.showCode).mockImplementation(set({ code, listening: true }));
  vi.mocked(outside.hideCode).mockImplementation(set({ code: null }));
  vi.mocked(outside.unpair).mockImplementation(async (id) => {
    now = { ...now, browsers: now.browsers.filter((browser) => browser.id !== id) };
    return now;
  });
});

const pair = async () => fireEvent.click(await screen.findByRole("button", { name: /^Pair a/ }));

it("shows a code until a browser has used it", async () => {
  now = { ...none, browsers: [edge] };
  renderWithQuery(<BrowserPairing />);
  await pair();
  // Read out digit by digit.
  expect(await screen.findByText("Pairing code: 0 4 2 5 1 7")).toHaveRole("status");
  expect(screen.getByRole("button", { name: "Cancel" })).toHaveFocus();
  expect(screen.getByText("042 517")).toBeInTheDocument();
  expect(screen.getByText(/^It works once, until/)).toBeInTheDocument();
  now = { ...now, code: null, browsers: [chrome, edge] };
  expect(await screen.findByText("Chrome on Windows is paired.")).toHaveRole("status");
  expect(screen.queryByText("042 517")).not.toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Unpair Chrome on Windows" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Pair a browser" })).toHaveFocus();
});

it("says when the code ended without a browser", async () => {
  renderWithQuery(<BrowserPairing />);
  await pair();
  await screen.findByText("042 517");
  now = { ...now, code: null };
  expect(await screen.findByText(/^That code doesn't work any more/)).toHaveRole("status");
  expect(screen.getByRole("button", { name: "Pair a browser" })).toBeInTheDocument();
});

it("takes the code back when it's cancelled or the page is left", async () => {
  const { unmount } = renderWithQuery(<BrowserPairing />);
  await pair();
  fireEvent.click(await screen.findByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(screen.queryByText("042 517")).not.toBeInTheDocument());
  expect(outside.hideCode).toHaveBeenCalledTimes(1);
  expect(screen.queryByText(/^That code doesn't/)).not.toBeInTheDocument();
  await pair();
  await screen.findByText("042 517");
  unmount();
  expect(outside.hideCode).toHaveBeenCalledTimes(2);
});

it("unpairs a browser", async () => {
  now = { ...none, browsers: [edge] };
  renderWithQuery(<BrowserPairing />);
  fireEvent.click(await screen.findByRole("button", { name: "Unpair Edge on Windows" }));
  expect(await screen.findByText(/^Edge on Windows is unpaired/)).toHaveRole("status");
  expect(screen.getByText("No browser is paired.")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Pair a browser" })).toHaveFocus();
});

it("says why it can't pair", async () => {
  const why = "Another program is using the address.";
  vi.mocked(outside.showCode).mockRejectedValue(new ApiError(409, JSON.stringify({ error: why })));
  renderWithQuery(<BrowserPairing />);
  await pair();
  expect(await screen.findByRole("alert")).toHaveTextContent(why);
});

it("says when a paired browser can't reach Grace", async () => {
  now = { ...none, browsers: [edge], trouble: "Another program is using the address." };
  renderWithQuery(<BrowserPairing />);
  expect(await screen.findByRole("alert")).toHaveTextContent(now.trouble ?? "");
});
