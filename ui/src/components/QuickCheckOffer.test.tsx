import { screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type QuickGoing } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { QuickCheckOffer } from "./QuickCheckOffer";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, quickNow: vi.fn() } };
});

const ago = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
const chat = { id: 3, session_id: "s-3", title: "Wire up the build" };
const show = (going: QuickGoing) => {
  vi.mocked(api.quickNow).mockResolvedValue(going);
  renderWithQuery(<QuickCheckOffer projectId={7} />);
};

beforeEach(() => vi.clearAllMocks());

describe("QuickCheckOffer", () => {
  it("leads to the check", async () => {
    show({ now: null, offer: null });
    expect(
      screen.getByText("Ask an AI a few questions about these rules. I show the cost first."),
    ).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Quick check" })).toHaveAttribute(
      "href",
      "/projects/7/quick-check",
    );
  });

  it("offers one after a compaction", async () => {
    show({
      now: null,
      offer: { ai: "claude_code", session: chat, compacted_at: ago(20) },
    });
    expect(
      await screen.findByText(
        "Claude Code's chat was summarised 20 minutes ago. Does it still know your rules?",
      ),
    ).toBeInTheDocument();
  });

  it("says when one is running", async () => {
    show({
      now: {
        ai: "codex",
        session: chat,
        started_at: ago(0),
        ended_at: null,
        state: "asking",
        stopping: false,
      },
      offer: null,
    });
    expect(await screen.findByText("Codex is answering a Quick check.")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "See how it's going" })).toBeInTheDocument();
  });
});
