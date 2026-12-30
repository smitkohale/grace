import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type Reader } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { ReaderOffer } from "./ReaderOffer";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, saveConfig: vi.fn() } };
});

const codex: Reader = {
  tool: "codex",
  name: "Codex",
  found: true,
  folder: "C:/Users/Test User/.codex/sessions",
  on: false,
  offer: true,
  compressed: 0,
};
const rescan = vi.fn(async () => {});

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.saveConfig).mockResolvedValue({
    onboarding_done: true,
    redact_emails: false,
    tools: {},
  });
});

describe("Offering to read another AI's sessions", () => {
  it("names the folder, and reads it only after a yes", async () => {
    renderWithQuery(<ReaderOffer reader={codex} rescan={rescan} />);
    expect(
      screen.getByText("I found Codex on this computer. Shall I read its sessions too?"),
    ).toBeInTheDocument();
    expect(screen.getByText(codex.folder)).toBeInTheDocument();
    expect(api.saveConfig).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Read its sessions" }));
    await waitFor(() => expect(rescan).toHaveBeenCalledTimes(1));
    expect(api.saveConfig).toHaveBeenCalledWith({ tools: { codex: { enabled: true } } });
    expect(screen.queryByRole("button")).toBeNull();
  });

  it("remembers a no", async () => {
    renderWithQuery(<ReaderOffer reader={codex} rescan={rescan} />);
    fireEvent.click(screen.getByRole("button", { name: "Not now" }));
    await waitFor(() => expect(screen.queryByRole("button")).toBeNull());
    expect(api.saveConfig).toHaveBeenCalledWith({ tools: { codex: { enabled: false } } });
    expect(rescan).not.toHaveBeenCalled();
  });

  it("says when that couldn't be saved", async () => {
    vi.mocked(api.saveConfig).mockRejectedValue(new TypeError("Failed to fetch"));
    renderWithQuery(<ReaderOffer reader={codex} rescan={rescan} />);
    fireEvent.click(screen.getByRole("button", { name: "Read its sessions" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't save that. Your data is safe. Try again.",
    );
    expect(rescan).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Read its sessions" })).toBeEnabled();
  });
});
