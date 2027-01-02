import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { api, type Suggestion, type Suggestions } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { Suggest } from "./Suggest";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, suggest: vi.fn() } };
});

const cloud: Suggestion = {
  facts: {
    id: "big",
    name: "Big One",
    provider: "Maker",
    good_at: ["coding"],
    why: "Made for code.",
    free: null,
    input: 4,
    output: 20,
    context: 1_000_000,
    ollama: null,
    download_gb: null,
    source: "https://maker.example/models",
    last_verified: "2026-09-01",
  },
  old: true,
  needs_gb: null,
  estimated: false,
  matches: ["coding"],
  reads_long_text: false,
  yours: {
    tool: "claude_code",
    name: "Claude Code",
    sessions: 40,
    enough: true,
    arrived: { count: 212, total: 220 },
    broke: { count: 3, total: 40 },
    lost: { count: 0, total: 0 },
  },
};
const small: Suggestion = {
  ...cloud,
  facts: {
    ...cloud.facts,
    id: "small",
    name: "Small One",
    input: null,
    output: null,
    free: "Free: it runs on your computer.",
    ollama: "small:3b",
    download_gb: 2.2,
    last_verified: "2027-01-01",
  },
  old: false,
  needs_gb: 5,
  estimated: true,
  yours: null,
};
const found: Suggestions = {
  job: { private: false },
  computer: { memory_gb: 7.7, graphics: null, graphics_gb: null },
  picks: [cloud, small],
  too_big: 3,
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.suggest).mockResolvedValue(found);
});

function ask() {
  renderWithQuery(<Suggest />);
  const job = screen.getByLabelText("What do you want to do?");
  fireEvent.change(job, { target: { value: "Fix a bug" } });
  fireEvent.click(screen.getByRole("button", { name: "Suggest" }));
}

it("shows both parts on every suggestion, with where the facts are from", async () => {
  ask();
  const cards = await screen.findAllByRole("listitem");
  expect(cards).toHaveLength(2);
  for (const card of cards) {
    expect(within(card).getByRole("heading", { name: "Why" })).toBeInTheDocument();
    expect(within(card).getByRole("heading", { name: "From your projects" })).toBeInTheDocument();
    expect(within(card).getByText("maker.example/models")).toBeInTheDocument();
  }
  const [first, second] = cards as [HTMLElement, HTMLElement];
  const price = "$4.00 in and $20.00 out for a million tokens, with an API key";
  expect(within(first).getByText(price)).toBeInTheDocument();
  expect(within(first).getByText("212 of 220")).toBeInTheDocument();
  expect(within(first).getByText("3 of 40")).toBeInTheDocument();
  expect(within(first).getByText("no hand-offs yet")).toBeInTheDocument();
  expect(within(first).getByText(/more than 60 days ago/)).toBeInTheDocument();
  expect(within(second).getByText("Not enough yet")).toBeInTheDocument();
  // From the numbers to the sessions behind them.
  const behind = within(first).getByRole("link", { name: "See the sessions behind this" });
  expect(behind).toHaveAttribute("href", "/scoreboard");
  expect(within(second).queryByRole("link")).toBeNull();
  expect(within(second).getByText("5 GB of memory (my estimate)")).toBeInTheDocument();
  expect(screen.getByText(/3 AIs need more memory than the 8 GB/)).toBeInTheDocument();
});

it("leads to the Scoreboard before anything is asked", () => {
  renderWithQuery(<Suggest />);
  const link = screen.getByRole("link", { name: "See how your AIs have kept your rules" });
  expect(link).toHaveAttribute("href", "/scoreboard");
});

it("asks again when a switch changes", async () => {
  ask();
  await screen.findAllByRole("listitem");
  fireEvent.click(screen.getByRole("switch", { name: "Free only" }));
  const wanted = { job: "Fix a bug", free: true, local: false };
  await waitFor(() => expect(vi.mocked(api.suggest).mock.lastCall?.[0]).toEqual(wanted));
});

it("asks again when a switch changes before the first answer", async () => {
  vi.mocked(api.suggest).mockReturnValueOnce(new Promise(() => {}));
  ask();
  await waitFor(() => expect(api.suggest).toHaveBeenCalledTimes(1));
  fireEvent.click(screen.getByRole("switch", { name: "Free only" }));
  await waitFor(() => expect(api.suggest).toHaveBeenCalledTimes(2));
  expect(await screen.findAllByRole("listitem")).toHaveLength(2);
});

it("says so when it only looked on this computer", async () => {
  vi.mocked(api.suggest).mockResolvedValue({ ...found, job: { private: true }, picks: [] });
  ask();
  expect(await screen.findByText(/^That sounded private/)).toBeInTheDocument();
  expect(screen.queryByText(/Turn a switch off/)).toBeNull();
});
