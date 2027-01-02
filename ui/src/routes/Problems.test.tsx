import { screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type IncidentRow } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { Problems } from "./Problems";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      incidents: vi.fn(),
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
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

const rows: IncidentRow[] = [
  {
    id: 2,
    tool: "claude_code",
    project_name: "Maple & Moss",
    project_path: "C:/p",
    rule_id: "R1",
    rule_text: "Use pnpm, never npm.",
    verdict: "ignored",
    state: "open",
    opened_at: new Date(Date.now() - 5 * 60_000).toISOString(),
    breaks: 3,
  },
  {
    id: 1,
    tool: "claude_code",
    project_name: "Maple & Moss",
    project_path: "C:/p",
    rule_id: "R2",
    rule_text: "Never edit files in migrations/.",
    verdict: "lost_at_context_change",
    state: "fixed",
    opened_at: new Date(Date.now() - 2 * 86_400_000).toISOString(),
    breaks: 1,
  },
];

beforeEach(() => {
  vi.mocked(api.incidents).mockResolvedValue(rows);
});

describe("Problems", () => {
  it("lists problems newest first, each with its rule, project, verdict and time", async () => {
    renderWithQuery(<Problems />);
    const links = await screen.findAllByRole("link");
    expect(links).toHaveLength(2);
    expect(links[0]).toHaveAttribute("href", "/problems/2");
    expect(links[0]).toHaveAccessibleName(
      "R1: Use pnpm, never npm. Maple & Moss. Ignored. 5 minutes ago",
    );
    expect(links[1]).toHaveAccessibleName(
      "R2: Never edit files in migrations/. Maple & Moss. Lost when the chat changed. Fixed. 2 days ago",
    );
    expect(screen.getByText("Ignored")).toBeInTheDocument();
    expect(screen.getByText("Broke 3 times")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("2 problems");
  });

  it("has a friendly empty state with Grace", async () => {
    vi.mocked(api.incidents).mockResolvedValue([]);
    renderWithQuery(<Problems />);
    expect(
      await screen.findByText(
        "No problems found. When an AI breaks one of your rules, I'll show you why here.",
      ),
    ).toBeInTheDocument();
    expect(screen.getByTestId("grace")).toBeInTheDocument();
  });

  it("shows problems found by the scan it starts", async () => {
    vi.mocked(api.incidents).mockResolvedValueOnce([]).mockResolvedValue(rows);
    renderWithQuery(<Problems />);
    expect(await screen.findAllByRole("link")).toHaveLength(2);
  });

  it("explains a failed load in Grace's words", async () => {
    vi.mocked(api.incidents).mockRejectedValue(new Error("boom"));
    renderWithQuery(<Problems />);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I couldn't load your problems. Your data is safe. Try again.",
    );
  });
});
