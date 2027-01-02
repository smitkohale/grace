import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ApiError,
  type Arrival,
  type Arrived,
  api,
  type Carried,
  type Count,
  type HandoffView,
  type Reader,
} from "../lib/api";
import { copyText } from "../lib/copy";
import type { Sent } from "../lib/useCarryOn";
import { queryClient, renderAt } from "../test/render";
import { HandoffPage } from "./HandoffPage";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      handoff: vi.fn(),
      openHandoff: vi.fn(),
      startScan: vi.fn(),
      scanStatus: vi.fn(),
      tools: vi.fn(),
      saveConfig: vi.fn(),
      changeGroups: vi.fn(),
      undoGroup: vi.fn(),
    },
  };
});
vi.mock("../lib/copy", () => ({ copyText: vi.fn(), pasteKeys: () => "Ctrl+V" }));
vi.mock("../mascot/GraceMascot", () => ({
  GraceMascot: ({ state }: { state: string }) => <div data-testid="grace">{state}</div>,
}));

const R1: Carried = { id: "R1", text: "Use pnpm, never npm.", loads: true };
const R2: Carried = { id: "R2", text: "Never edit files in migrations/.", loads: true };
const D1: Carried = { id: "D1", text: "Prices are in rupees.", loads: true };

const waiting: HandoffView = {
  mark: "7K2F",
  project_path: "C:/p/maple",
  from_tool: "claude_code",
  from_session_id: "s-3",
  to_tool: "codex",
  created_at: "2026-12-30T10:00:00.000Z",
  note: "Please carry on with my work in Maple & Moss.\nGrace hand-off 7K2F",
  rules: [R1, R2],
  decisions: [D1],
  group_id: null,
  project: { id: 7, name: "Maple & Moss", path: "C:/p/maple" },
  reads: true,
  arrivals: [],
};

const reached = (one: Carried): Arrived => ({ ...one, status: "reached", why: null });
const lost = (one: Carried, why: string | null = null): Arrived => ({
  ...one,
  status: "lost",
  why,
});
function count(all: Arrived[]): Count {
  const how = (status: string) => all.filter((one) => one.status === status).length;
  return { arrived: how("reached"), unsure: how("not_on_record"), of: all.length };
}
/** A chat with the note, once Codex has answered. */
function answered(rules: Arrived[], decisions: Arrived[], more: Partial<Arrival> = {}): Arrival {
  return {
    session_ref: 12,
    tool: "codex",
    line_no: 9,
    at: "2026-12-30T10:01:00.000Z",
    elsewhere: null,
    note: "whole",
    request_line: 14,
    rules,
    decisions,
    got: { rules: count(rules), decisions: count(decisions) },
    ...more,
  };
}
const allArrived = answered([reached(R1), reached(R2)], [reached(D1)]);

const reader: Reader = {
  tool: "codex",
  name: "Codex",
  found: true,
  folder: "C:/Users/Test User/.codex/sessions",
  on: false,
  offer: true,
  compressed: 0,
};

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.startScan).mockResolvedValue({ started: true });
  vi.mocked(api.scanStatus).mockResolvedValue({
    running: false,
    done: 0,
    total: 0,
    current: null,
    last: null,
    error: null,
  });
  vi.mocked(api.tools).mockResolvedValue([reader]);
  vi.mocked(api.handoff).mockResolvedValue(waiting);
  vi.mocked(copyText).mockResolvedValue(true);
});

afterEach(() => {
  vi.useRealTimers();
});

const opened: Sent = {
  copied: true,
  opening: false,
  app: "vs_code",
  filled: true,
  problem: null,
};

/** The page, after Continue did this or, without it, on its own. */
function show(sent?: Partial<Sent>) {
  const client = queryClient();
  if (sent) client.setQueryData(["handoff-sent", "7K2F"], { ...opened, ...sent });
  renderAt("/handoffs/7K2F", <HandoffPage mark="7K2F" />, client);
  return client;
}
/** What the page says first, also to a screen reader. */
const status = (text: string) =>
  waitFor(() => expect(screen.getByRole("status")).toHaveTextContent(text));
const steps = () =>
  within(screen.getByRole("list", { name: "What to do now" }))
    .getAllByRole("listitem")
    .map((step) => step.textContent);

describe("A hand-off that's on its way", () => {
  it("leaves pressing Enter to the person", async () => {
    show({});
    await status("Press Enter in Codex");
    expect(screen.getByText("I opened VS Code with your note in it.")).toBeInTheDocument();
    expect(steps()).toEqual([
      "If VS Code asks whether Codex may open a link, choose Open.",
      "If the message box is empty, paste the note with Ctrl+V.",
      "Press Enter.",
    ]);
    expect(screen.getByTestId("grace")).toHaveTextContent("carrying");
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Moving to Codex");
    expect(document.title).toBe("Moving to Codex: Maple & Moss · Grace");
    expect(screen.getByRole("link", { name: "Maple & Moss" })).toHaveAttribute(
      "href",
      "/projects/7/overview",
    );
    expect(screen.getByText(/Grace hand-off 7K2F/)).toBeInTheDocument();
  });

  it("says that the app is opening", async () => {
    show({ opening: true, app: null, filled: false });
    await status("Opening Codex…");
    expect(screen.getByRole("button", { name: "Copy the note" })).toBeEnabled();
  });

  it("has the note pasted when it couldn't go with the link", async () => {
    show({ app: "codex", filled: false });
    await status("Paste your note in Codex");
    expect(screen.getByText("I opened the Codex app. Your note is copied.")).toBeInTheDocument();
    expect(steps()).toEqual([
      "Start a new Codex chat in this project's folder.",
      "Paste the note with Ctrl+V.",
      "Press Enter.",
    ]);
    expect(screen.getByText("C:/p/maple")).toBeInTheDocument();
  });

  it("does without an app that it knows", async () => {
    show({ app: null, filled: false });
    await status("Paste your note in Codex");
    expect(screen.getByText("Your note is copied.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /^Open/ })).toBeNull();
  });

  it("says what went wrong with opening the app, and how to go on", async () => {
    const problem = "Grace couldn't open VS Code. Open it yourself, and paste the note.";
    show({ app: null, filled: false, problem });
    expect(await screen.findByRole("alert")).toHaveTextContent(problem);
    expect(steps()).toContain("Paste the note with Ctrl+V.");
    expect(screen.getByRole("button", { name: "Open Codex" })).toBeEnabled();
  });

  it("has the note copied here when that failed before", async () => {
    show({ copied: false });
    await status("Press Enter in Codex");
    expect(steps()).toContain(
      "If the message box is empty, copy the note here and paste it there.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Copy the note" }));
    expect(await screen.findByText("Copied.")).toBeInTheDocument();
    expect(copyText).toHaveBeenCalledWith(waiting.note);
    expect(steps()).toContain("If the message box is empty, paste the note with Ctrl+V.");
  });

  it("claims nothing on a page that's opened later", async () => {
    show();
    await status("Paste your note in Codex");
    expect(screen.queryByText(/I opened|is copied/)).toBeNull();
    expect(steps()).toEqual([
      "Start a new Codex chat in this project's folder.",
      "Copy the note here and paste it there.",
      "Press Enter.",
    ]);
    vi.mocked(api.openHandoff).mockResolvedValue({ app: "vs_code", filled: true });
    fireEvent.click(screen.getByRole("button", { name: "Open Codex" }));
    await status("Press Enter in Codex");
    expect(copyText).toHaveBeenCalledWith(waiting.note);
    expect(screen.getByRole("button", { name: "Open VS Code again" })).toBeEnabled();
  });

  it("shows the note to copy by hand when the clipboard says no", async () => {
    vi.mocked(copyText).mockResolvedValue(false);
    show({ copied: false });
    await status("Press Enter in Codex");
    const note = screen.getByText("Show the note").closest("details");
    expect(note).not.toHaveAttribute("open");
    fireEvent.click(screen.getByRole("button", { name: "Copy the note" }));
    expect(
      await screen.findByText("I couldn't copy it. Select the note below and copy it yourself."),
    ).toBeInTheDocument();
    expect(note).toHaveAttribute("open");
  });

  it("looks for the note every few seconds, until Codex has answered", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    show({});
    await status("Press Enter in Codex");
    await waitFor(() => expect(api.startScan).toHaveBeenCalledTimes(1));
    vi.mocked(api.handoff).mockResolvedValue({
      ...waiting,
      arrivals: [{ ...allArrived, request_line: null, got: null }],
    });
    await act(() => vi.advanceTimersByTimeAsync(4_500));
    await status("Your note is in Codex. I'll check your rules once it answers.");
    expect(screen.getByTestId("grace")).toHaveTextContent("carrying");
    vi.mocked(api.handoff).mockResolvedValue({ ...waiting, arrivals: [allArrived] });
    await act(() => vi.advanceTimersByTimeAsync(4_500));
    await status("Codex received 2 of 2 rules, 1 of 1 decision and your note.");
    const scans = vi.mocked(api.startScan).mock.calls.length;
    await act(() => vi.advanceTimersByTimeAsync(60_000));
    expect(api.startScan).toHaveBeenCalledTimes(scans);
  });

  it("looks less often after five minutes, and not behind another window", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    show({});
    await status("Press Enter in Codex");
    const scansIn = async (ms: number) => {
      const before = vi.mocked(api.startScan).mock.calls.length;
      await act(() => vi.advanceTimersByTimeAsync(ms));
      return vi.mocked(api.startScan).mock.calls.length - before;
    };
    expect(await scansIn(5 * 60_000)).toBeGreaterThan(50);
    expect(await scansIn(5 * 60_000)).toBeLessThan(12);
    const visible = vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    expect(await scansIn(5 * 60_000)).toBe(0);
    visible.mockRestore();
  });
});

describe("What arrived", () => {
  const view = (...arrivals: Arrival[]): HandoffView => ({ ...waiting, arrivals });
  const rules = () =>
    within(screen.getByRole("list", { name: "Your rules and decisions" }))
      .getAllByRole("listitem")
      .map((rule) => rule.textContent);

  it("names every rule and decision, and the line that shows it", async () => {
    vi.mocked(api.handoff).mockResolvedValue(view(allArrived));
    show({});
    await status("Codex received 2 of 2 rules, 1 of 1 decision and your note.");
    expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent("Moved to Codex");
    expect(document.title).toBe("Moved to Codex: Maple & Moss · Grace");
    expect(rules()).toEqual([
      "ReachedR1Use pnpm, never npm.",
      "ReachedR2Never edit files in migrations/.",
      "ReachedD1Prices are in rupees.",
    ]);
    expect(screen.getByRole("link", { name: "Show the line I checked" })).toHaveAttribute(
      "href",
      "/sessions/12/line/14",
    );
    expect(screen.getByTestId("grace")).toHaveTextContent("idle");
    expect(screen.queryByRole("list", { name: "What to do now" })).toBeNull();
    expect(screen.queryByRole("link", { name: /Continue again/ })).toBeNull();
  });

  it("says why a rule didn't make it, and what to do about it", async () => {
    const why = "R2 wasn't in the AGENTS.md that Codex loaded.";
    vi.mocked(api.handoff).mockResolvedValue(
      view(answered([reached(R1), lost(R2, why)], [reached(D1)])),
    );
    show();
    await status("Codex received 1 of 2 rules, 1 of 1 decision and your note.");
    expect(
      screen.getByText(
        "R2 didn't make it to Codex. A chat keeps the rules it started with, so continue again in a new one.",
      ),
    ).toBeInTheDocument();
    expect(rules()[1]).toBe(`LostR2Never edit files in migrations/.${why}`);
    expect(screen.getByRole("link", { name: "Continue again in Codex" })).toHaveAttribute(
      "href",
      "/projects/7/continue/codex/from/claude_code",
    );
  });

  it("raises no alarm for what the person left behind", async () => {
    const left: Carried = { ...R2, loads: false };
    vi.mocked(api.handoff).mockResolvedValue(view(answered([reached(R1), lost(left)], [])));
    show();
    await status("Codex received 1 of 2 rules and your note.");
    expect(screen.getByText("You went on without R2.")).toBeInTheDocument();
    expect(screen.queryByText(/didn't make it/)).toBeNull();
    expect(screen.queryByRole("link", { name: /Continue again/ })).toBeNull();
  });

  it("counts apart what nobody can check", async () => {
    const why = "The chat it continues isn't on this computer.";
    const unsure = (one: Carried): Arrived => ({ ...one, status: "not_on_record", why });
    vi.mocked(api.handoff).mockResolvedValue(
      view(answered([reached(R1), unsure(R2)], [unsure(D1)], { note: "edited" })),
    );
    show();
    await status("Codex received at least 1 of 2 rules and your note, as you edited it.");
    expect(rules()[1]).toBe(`Couldn't tellR2Never edit files in migrations/.${why}`);
  });

  it("says that it went to another folder, and with which AI", async () => {
    vi.mocked(api.handoff).mockResolvedValue(
      view(
        answered([lost(R1), lost(R2)], [lost(D1)], {
          tool: "claude_code",
          elsewhere: "C:/p/other",
          note: "part",
        }),
      ),
    );
    show();
    await status("Claude Code received 0 of 2 rules, 0 of 1 decision and part of your note.");
    expect(
      screen.getByText(
        "You sent it in another folder, so Claude Code has the rules of that folder:",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText("C:/p/other")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Continue again in Codex" })).toBeInTheDocument();
  });

  it("goes by the last chat with an answer when it was sent twice", async () => {
    const first = answered([reached(R1), lost(R2)], [reached(D1)], { session_ref: 11 });
    const last = answered([], [], { session_ref: 13, request_line: null, got: null });
    vi.mocked(api.handoff).mockResolvedValue(view(first, allArrived, last));
    show();
    await status("Codex received 2 of 2 rules, 1 of 1 decision and your note.");
    const others = screen.getByRole("list", { name: "You also sent it here" });
    expect(
      within(others)
        .getAllByRole("link")
        .map((link) => link.getAttribute("href")),
    ).toEqual(["/sessions/11/line/9", "/sessions/13/line/9"]);
    expect(others).toHaveTextContent("Codex received 1 of 2 rules, 1 of 1 decision and your note.");
  });

  it("speaks only of the note in a project without rules", async () => {
    vi.mocked(api.handoff).mockResolvedValue({
      ...view(answered([], [])),
      rules: [],
      decisions: [],
    });
    show();
    await status("Codex received your note.");
    expect(screen.queryByRole("heading", { name: "Your rules and decisions" })).toBeNull();
  });
});

describe("Around a hand-off", () => {
  it("takes back the rules it added", async () => {
    vi.mocked(api.handoff).mockResolvedValue({ ...waiting, group_id: 5 });
    const change = {
      id: 9,
      made_at: "2026-12-30T10:00:00.000Z",
      path: "C:/p/maple/AGENTS.md",
      summary: "Put your rules in AGENTS.md",
      created_file: true,
      undone_at: null,
      group_id: 5,
    };
    const group = {
      id: 5,
      made_at: change.made_at,
      summary: "Put your rules where Codex loads them.",
      undone_at: null,
      changes: [change],
    };
    vi.mocked(api.changeGroups).mockResolvedValue([{ ...group, id: 4 }, group]);
    vi.mocked(api.undoGroup).mockResolvedValue([change]);
    show({});
    const made = await screen.findByRole("region", { name: "What I changed" });
    expect(made).toHaveTextContent("Put your rules where Codex loads them.");
    expect(made).toHaveTextContent("C:/p/maple/AGENTS.md");
    vi.mocked(api.changeGroups).mockResolvedValue([{ ...group, undone_at: change.made_at }]);
    fireEvent.click(within(made).getByRole("button", { name: /^Undo/ }));
    expect(await within(made).findByText("Undone")).toBeInTheDocument();
    expect(api.undoGroup).toHaveBeenCalledWith(5);
  });

  it("offers to read Codex's sessions, since it can't check without", async () => {
    vi.mocked(api.handoff).mockResolvedValue({ ...waiting, reads: false });
    vi.mocked(api.saveConfig).mockImplementation(async () => {
      vi.mocked(api.handoff).mockResolvedValue({ ...waiting, arrivals: [allArrived] });
      return { onboarding_done: true, redact_emails: false, tools: {} };
    });
    show({});
    expect(
      await screen.findByText(
        "I'm not reading Codex's chats, so I can't check what arrives. Shall I?",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText(reader.folder)).toBeInTheDocument();
    expect(screen.queryByText(/I'm watching for your note/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Read its chats" }));
    await status("Codex received 2 of 2 rules, 1 of 1 decision and your note.");
    expect(api.saveConfig).toHaveBeenCalledWith({ tools: { codex: { enabled: true } } });
  });

  it("doesn't know a note from another computer", async () => {
    vi.mocked(api.handoff).mockRejectedValue(new ApiError(404, "{}"));
    show();
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "I don't know this move. Its note may come from Grace on another computer.",
    );
    expect(screen.queryByTestId("grace")).toBeNull();
  });
});
