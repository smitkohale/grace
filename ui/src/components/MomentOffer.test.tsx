import { screen, waitFor } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import type { Incident } from "../lib/api";
import { type MomentNow, momentApi } from "../lib/moment";
import { renderAt } from "../test/render";
import { MomentOffer } from "./MomentOffer";

vi.mock("../lib/moment", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/moment")>();
  actual.momentApi.now = vi.fn();
  return actual;
});

const problem = (tool: string, session_ref: number | null) =>
  ({ row: { id: 3, rule_id: "R1", tool }, session_ref }) as unknown as Incident;
const idle: MomentNow = { running: null, last: null, problem: null };

beforeEach(() => void vi.mocked(momentApi.now).mockReset().mockResolvedValue(idle));

it("leads to the page", async () => {
  renderAt("/", <MomentOffer incident={problem("claude_code", 9)} />);
  expect(await screen.findByRole("link", { name: "Find the moment" })).toHaveAttribute(
    "href",
    "/problems/3/moment",
  );
});

it("shows while it looks", async () => {
  const running = { answers: 1, spent: 1, stopping: false, most_answers: 9, cap: 9 };
  vi.mocked(momentApi.now).mockResolvedValue({ ...idle, running });
  renderAt("/", <MomentOffer incident={problem("claude_code", 9)} />);
  expect(await screen.findByRole("link", { name: "See how far I am" })).toBeInTheDocument();
});

it.each([
  ["codex", 9],
  ["antigravity", 9],
  ["claude_code", null],
])("isn't there for a chat that can't be replayed: %s, %s", async (tool, session) => {
  renderAt("/", <MomentOffer incident={problem(tool, session)} />);
  await waitFor(() => expect(screen.queryByRole("link")).toBeNull());
  expect(momentApi.now).not.toHaveBeenCalled();
});
