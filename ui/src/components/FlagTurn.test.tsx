import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Router } from "wouter";
import { memoryLocation } from "wouter/memory-location";
import { ApiError, api, type Rule } from "../lib/api";
import { FlagTurn } from "./FlagTurn";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, flag: vi.fn() } };
});

const rules: Rule[] = [
  { id: "R1", text: "Use pnpm, never npm.", pinned: false, applies_to: [] },
  { id: "R2", text: "Never edit files in migrations/.", pinned: true, applies_to: [] },
];

beforeEach(() => {
  vi.mocked(api.flag).mockResolvedValue({
    row: { id: 12 },
  } as Awaited<ReturnType<typeof api.flag>>);
});

function show() {
  const location = memoryLocation({ path: "/sessions/4", record: true });
  const client = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={client}>
      <Router hook={location.hook}>
        <FlagTurn sessionId={4} turn={2} rules={rules} />
      </Router>
    </QueryClientProvider>,
  );
  return location;
}

describe("FlagTurn", () => {
  it("asks which rule the turn broke, then shows why", async () => {
    const location = show();
    fireEvent.click(screen.getByRole("button", { name: "This broke a rule: message 2" }));
    expect(screen.getByText("Which rule broke at message 2?")).toBeInTheDocument();
    fireEvent.change(screen.getByRole("combobox", { name: "Rule" }), {
      target: { value: "R2" },
    });
    fireEvent.change(screen.getByRole("textbox", { name: "What went wrong (optional)" }), {
      target: { value: "  it edited 001.sql  " },
    });
    fireEvent.click(screen.getByRole("button", { name: "Show why" }));
    await waitFor(() =>
      expect(api.flag).toHaveBeenCalledWith(4, {
        turn: 2,
        rule_id: "R2",
        note: "it edited 001.sql",
      }),
    );
    await waitFor(() => expect(location.history?.at(-1)).toBe("/problems/12"));
  });

  it("picks the first rule and sends no note when none is given", async () => {
    show();
    fireEvent.click(screen.getByRole("button", { name: "This broke a rule: message 2" }));
    expect(screen.getByRole("combobox", { name: "Rule" })).toHaveValue("R1");
    expect(screen.getByRole("option", { name: "R1: Use pnpm, never npm." })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Show why" }));
    await waitFor(() =>
      expect(api.flag).toHaveBeenCalledWith(4, { turn: 2, rule_id: "R1", note: null }),
    );
  });

  it("closes without recording anything on Cancel", () => {
    show();
    fireEvent.click(screen.getByRole("button", { name: "This broke a rule: message 2" }));
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByText("Which rule broke at message 2?")).not.toBeInTheDocument();
    expect(api.flag).not.toHaveBeenCalled();
  });

  it("explains a refusal in Grace's words", async () => {
    vi.mocked(api.flag).mockRejectedValue(
      new ApiError(400, JSON.stringify({ error: "Set up rules for this project first." })),
    );
    show();
    fireEvent.click(screen.getByRole("button", { name: "This broke a rule: message 2" }));
    fireEvent.click(screen.getByRole("button", { name: "Show why" }));
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Set up rules for this project first.",
    );
  });
});
