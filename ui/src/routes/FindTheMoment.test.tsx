import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError, api, type Incident } from "../lib/api";
import {
  type Moment,
  type MomentNow,
  type MomentPlan,
  momentApi,
  type Outcome,
  type Step,
} from "../lib/moment";
import { renderAt } from "../test/render";
import { FindTheMoment } from "./FindTheMoment";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, incident: vi.fn() } };
});
vi.mock("../lib/moment", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/moment")>();
  // The same object, which `momentQuery` uses too.
  for (const name of ["now", "plan", "request", "start", "stop"] as const) {
    actual.momentApi[name] = vi.fn();
  }
  return actual;
});
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

const broke = (id: number, turn: number) => ({
  id,
  turn,
  line_no: turn * 10,
  found_by: "check",
  matched: "npm install",
});

const incident = {
  row: {
    id: 3,
    rule_id: "R1",
    rule_text: "Use pnpm, never npm.",
    project_name: "Maple & Moss",
    tool: "claude_code",
  },
  session_ref: 9,
  project_id: 4,
  breaks: [broke(1, 8)],
  timeline: [],
} as unknown as Incident;

const step = (number: number): Step => ({
  number,
  turn: number,
  step: 1,
  line_no: number * 10,
  bytes: 2_000,
  messages: number * 2,
});

const plan: MomentPlan = {
  incident_id: 3,
  break_id: 1,
  rule_id: "R1",
  points: 8,
  missing: 0,
  first: step(5),
  last: step(8),
  models: ["some-model"],
  to: { name: "Anthropic", address: "https://api.anthropic.com/v1/messages" },
  estimate: { points: 6, runs: 18, likely: 1_200_000, most: 4_000_000, one_answer: 200_000 },
  cap: 2_900_000,
  secrets: 2,
  notes: [],
  needs: null,
  token: "token-1",
};

const idle: MomentNow = { running: null, last: null, problem: null };
const running = (answers: number, stopping = false): MomentNow => ({
  ...idle,
  running: { answers, spent: 310_000, stopping, most_answers: 18, cap: 2_900_000 },
});
const tally = (turn: number, broke: number) => ({
  point: { turn, step: 1, line_no: turn * 10 },
  broke,
  runs: 3,
  part: null,
});

const ended = (outcome: Outcome, sentence: string, more: Partial<Moment> = {}): MomentNow => ({
  ...idle,
  last: {
    break_id: 1,
    found_at: "2027-01-01T10:00:00Z",
    result: {
      rule_id: "R1",
      outcome,
      sentence,
      changed: [],
      confidence: "high",
      confidence_reasons: [],
      tried: [tally(5, 3), tally(4, 0)],
      runs: 6,
      spent: 580_000,
      ...more,
    },
  },
});
const found = ended(
  { type: "found", at: tally(5, 3), before: tally(4, 0) },
  "Message 5: from here.",
  {
    changed: [
      { what: "Your message", file: "s.jsonl", session_id: "s", line: 48, turn: 5 },
      { what: "What the AI said", file: "s.jsonl", session_id: "s", line: 47, turn: 4 },
    ],
  },
);

const refusal = (status: number, error: string) => new ApiError(status, JSON.stringify({ error }));
const show = () => renderAt("/problems/3/moment", <FindTheMoment id={3} />);
const send = () => screen.findByRole("button", { name: "Send and look" });

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(api.incident).mockResolvedValue(incident);
  vi.mocked(momentApi.now).mockResolvedValue(idle);
  vi.mocked(momentApi.plan).mockResolvedValue(plan);
});

describe("before", () => {
  it("says what goes where, what it costs, and that secrets are sent", async () => {
    show();
    await send();
    expect(screen.getByText("Going to Anthropic (cloud)")).toBeInTheDocument();
    expect(
      screen.getByText("(cloud): runs on the company's computers, not yours."),
    ).toBeInTheDocument();
    expect(screen.getByText("About $1.20, paid by your own API account.")).toBeInTheDocument();
    expect(screen.getByLabelText("Stop before it can go over, in US dollars")).toHaveValue("2.90");
    const secrets = screen.getByText(/^2 parts of this chat look like a secret.* They are sent/);
    expect(secrets.closest("details")).toBeNull();
    // Nothing is fetched or sent unasked.
    expect(momentApi.request).not.toHaveBeenCalled();
    expect(momentApi.start).not.toHaveBeenCalled();
  });

  it("says so too when nothing looks like a secret", async () => {
    vi.mocked(momentApi.plan).mockResolvedValue({ ...plan, secrets: 0 });
    show();
    await send();
    expect(screen.getByText(/^I found nothing.*I can miss some/)).toBeInTheDocument();
  });

  it("starts exactly the plan on screen", async () => {
    vi.mocked(momentApi.start).mockResolvedValue(running(0));
    show();
    fireEvent.click(await send());
    await screen.findByText("0 of at most 18 answers, $0.31 of $2.90");
    expect(momentApi.start).toHaveBeenCalledWith(3, {}, "token-1");
  });

  it("can't be sent between a new limit and its plan", async () => {
    show();
    const button = await send();
    vi.mocked(momentApi.plan).mockResolvedValue({ ...plan, cap: 5_000_000, token: "token-2" });
    fireEvent.change(screen.getByLabelText("Stop before it can go over, in US dollars"), {
      target: { value: "5" },
    });
    expect(button).toBeDisabled();
    await waitFor(() => expect(button).toBeEnabled(), { timeout: 2_000 });
    vi.mocked(momentApi.start).mockResolvedValue(running(0));
    fireEvent.click(button);
    await waitFor(() =>
      expect(momentApi.start).toHaveBeenCalledWith(3, { cap: 5_000_000 }, "token-2"),
    );
  });

  it("asks which break only when there are several", async () => {
    show();
    await send();
    expect(screen.queryByRole("combobox")).toBeNull();
  });

  it("makes a plan for the break that's picked", async () => {
    vi.mocked(api.incident).mockResolvedValue({
      ...incident,
      breaks: [broke(1, 8), broke(2, 12)],
    } as Incident);
    show();
    await send();
    fireEvent.change(screen.getByRole("combobox", { name: "Which time?" }), {
      target: { value: "2" },
    });
    await waitFor(() => expect(momentApi.plan).toHaveBeenLastCalledWith(3, { break_id: 2 }));
  });

  it("makes a new plan when something changed, and says nothing was sent", async () => {
    show();
    const button = await send();
    vi.mocked(momentApi.start).mockRejectedValue(refusal(409, "changed"));
    vi.mocked(momentApi.plan).mockResolvedValue({ ...plan, points: 9, token: "token-2" });
    fireEvent.click(button);
    expect(await screen.findByRole("alert")).toHaveTextContent("Nothing was sent.");
    expect(await screen.findByText(/from 6 of 9 points/)).toBeInTheDocument();
  });

  it("without a key, leads to Connections and has no Send", async () => {
    const needs = "Grace needs an API key from Anthropic.";
    vi.mocked(momentApi.plan).mockResolvedValue({ ...plan, to: null, needs, token: null });
    show();
    expect(await screen.findByText(needs)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Go to Settings" })).toHaveAttribute(
      "href",
      "/connections",
    );
    expect(screen.queryByRole("button", { name: "Send and look" })).toBeNull();
  });

  it.each([
    ["R1 has no check, so Grace can't tell.", "Add a check", "/projects/4"],
    ["Grace can't replay this chat.", "Back to why it broke", "/problems/3"],
  ])("when it can't: %s", async (why, next, href) => {
    vi.mocked(momentApi.plan).mockRejectedValue(refusal(400, why));
    show();
    expect(await screen.findByText(why)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: next })).toHaveAttribute("href", href);
  });

  it("shows one request at a time, and stays within them", async () => {
    vi.mocked(momentApi.request).mockImplementation(async (_, number) => ({
      step: step(number),
      to: "https://api.anthropic.com/v1/messages",
      betas: "",
      body: `body ${number}`,
      hidden: 1,
    }));
    show();
    await send();
    const fold = screen.getByText("See what's sent").closest("details") as HTMLDetailsElement;
    fold.open = true;
    fireEvent(fold, new Event("toggle"));
    expect(await screen.findByDisplayValue("body 5")).toBeInTheDocument();
    expect(momentApi.request).toHaveBeenCalledTimes(1);
    const next = screen.getByRole("button", { name: "Next request" });
    for (let i = 0; i < 5; i++) fireEvent.click(next);
    expect(await screen.findByDisplayValue("body 8")).toBeInTheDocument();
    expect(next).toHaveAttribute("aria-disabled", "true");
  });
});

describe("meanwhile", () => {
  it("shows how far it is, and announces every fifth answer", async () => {
    vi.mocked(momentApi.now).mockResolvedValue(running(7));
    show();
    expect(await screen.findByText("7 of at most 18 answers, $0.31 of $2.90")).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: "Answers so far" })).toHaveValue(7);
    expect(screen.getByText("I'm looking. Answers so far 5")).toHaveAttribute("role", "status");
  });

  it("stops", async () => {
    vi.mocked(momentApi.now).mockResolvedValue(running(7));
    vi.mocked(momentApi.stop).mockResolvedValue(running(7, true));
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Stop" }));
    expect(await screen.findByRole("button", { name: "Stopping…" })).toBeInTheDocument();
    expect(momentApi.stop).toHaveBeenCalledWith(3);
  });
});

describe("after", () => {
  it("says what it found, with its evidence, and that it isn't proof", async () => {
    vi.mocked(momentApi.now).mockResolvedValue(found);
    show();
    expect((await screen.findAllByText("Message 5: from here.")).length).toBe(2);
    expect(screen.getByText(/not proof of what it did then/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Show: Your message, line 48" })).toHaveAttribute(
      "href",
      "/sessions/9/line/48",
    );
    // In the chat's order.
    const tried = screen.getAllByText(/^broke the rule in/, { selector: "li" });
    expect(tried.map((one) => one.textContent)).toEqual([
      "line 40, message 4broke the rule in 0 of 3",
      "line 50, message 5broke the rule in 3 of 3",
    ]);
    expect(momentApi.plan).not.toHaveBeenCalled();
  });

  it("looks again only after a new plan", async () => {
    vi.mocked(momentApi.now).mockResolvedValue(found);
    show();
    fireEvent.click(await screen.findByRole("button", { name: "Look again" }));
    await send();
    expect(momentApi.start).not.toHaveBeenCalled();
  });

  it.each([
    [
      { type: "cap_reached" },
      "Look again with a higher limit",
      "after message 4 and no later than",
    ],
    [{ type: "stopped_by_you" }, "Look again", "you may still pay for it"],
    [{ type: "model_failed", error: "Overloaded." }, "Look again", "It said: Overloaded."],
  ] as const)("when it ended early: %o", async (why, next, said) => {
    vi.mocked(momentApi.now).mockResolvedValue(
      ended({ type: "stopped", why, clean: tally(4, 0), broken: tally(6, 3) }, "It stopped."),
    );
    show();
    expect(await screen.findByRole("button", { name: next })).toBeInTheDocument();
    expect(screen.getByText(new RegExp(said.replaceAll(".", "\\.")))).toBeInTheDocument();
    expect(screen.queryByText("High confidence")).toBeNull();
  });

  it("says when it couldn't finish, and offers the plan again", async () => {
    vi.mocked(momentApi.now).mockResolvedValue({ ...found, problem: "The disk is full." });
    show();
    expect(await screen.findByText("I couldn't finish looking. The disk is full.")).toBeVisible();
    await send();
  });
});

it("says when the problem is gone", async () => {
  vi.mocked(api.incident).mockRejectedValue(new ApiError(404, "{}"));
  show();
  expect(await screen.findByRole("alert")).toBeInTheDocument();
  expect(momentApi.plan).not.toHaveBeenCalled();
});
