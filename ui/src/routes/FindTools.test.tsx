import { act, fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { Route, Router } from "wouter";
import { memoryLocation } from "wouter/memory-location";
import { api, type Config, type DoctorReport } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { FindTools } from "./FindTools";

const { report } = vi.hoisted(() => {
  const tool = (over: Partial<DoctorReport["tools"][number]>) => ({
    tool: "claude_code" as const,
    name: "Claude Code",
    found: true,
    version: null,
    data_dir: null,
    sessions: null,
    executable: null,
    readable_now: false,
    compressed: 0,
    notes: [],
    ...over,
  });
  const report: DoctorReport = {
    grace_home: "C:\\Users\\Test User\\.grace",
    grace_home_exists: false,
    tools: [
      tool({
        version: "2.1.330",
        sessions: 3,
        data_dir: "C:\\Users\\Test User\\.claude\\projects",
        readable_now: true,
      }),
      tool({
        tool: "codex",
        name: "Codex",
        sessions: 11,
        data_dir: "C:\\Users\\Test User\\.codex\\sessions",
        readable_now: true,
      }),
      tool({ tool: "antigravity", name: "Antigravity" }),
      tool({ tool: "ollama", name: "Ollama", found: false }),
    ],
  };
  return { report };
});

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      doctor: vi.fn(async () => report),
      config: vi.fn(async () => ({ onboarding_done: false, redact_emails: true, tools: {} })),
      saveConfig: vi.fn(async () => ({ onboarding_done: false, redact_emails: true, tools: {} })),
      startScan: vi.fn(async () => ({ started: true })),
    },
  };
});
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

beforeEach(() => vi.clearAllMocks());

const reads = (name: string) => screen.findByRole("switch", { name: `Read ${name} sessions` });
const next = () => fireEvent.click(screen.getByRole("button", { name: "Continue" }));

describe("FindTools", () => {
  it("shows one card per tool, naming the folder Grace reads", async () => {
    renderWithQuery(<FindTools />);
    expect(await screen.findByRole("heading", { name: "Claude Code" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Codex" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Ollama" })).toBeInTheDocument();
    expect(screen.getByText("C:\\Users\\Test User\\.claude\\projects")).toBeInTheDocument();
    expect(screen.getByText("Version 2.1.330 · 3 sessions")).toBeInTheDocument();
  });

  it("reads what it found once people go on", async () => {
    renderWithQuery(<FindTools />);
    expect(await reads("Claude Code")).toBeChecked();
    expect(await reads("Codex")).toBeChecked();
    expect(api.saveConfig).not.toHaveBeenCalled();
    next();
    await waitFor(() => expect(api.startScan).toHaveBeenCalled());
    expect(api.saveConfig).toHaveBeenCalledWith({
      tools: { claude_code: { enabled: true }, codex: { enabled: true } },
    });
  });

  it("lets people turn reading off, one AI at a time", async () => {
    renderWithQuery(<FindTools />);
    fireEvent.click(await reads("Claude Code"));
    expect(await reads("Claude Code")).not.toBeChecked();
    expect(await reads("Codex")).toBeChecked();
    fireEvent.click(await reads("Codex"));
    next();
    await waitFor(() =>
      expect(api.saveConfig).toHaveBeenCalledWith({
        tools: { claude_code: { enabled: false }, codex: { enabled: false } },
      }),
    );
    expect(api.startScan).not.toHaveBeenCalled();
  });

  it("asks about an AI that isn't here yet when it is", async () => {
    const [claude, codex, ...others] = report.tools;
    vi.mocked(api.doctor).mockResolvedValueOnce({
      ...report,
      tools: [claude, { ...codex, found: false }, ...others] as DoctorReport["tools"],
    });
    renderWithQuery(<FindTools />);
    await reads("Claude Code");
    next();
    await waitFor(() =>
      expect(api.saveConfig).toHaveBeenCalledWith({ tools: { claude_code: { enabled: true } } }),
    );
  });

  it("says plainly what isn't found or isn't supported yet", async () => {
    renderWithQuery(<FindTools />);
    expect(await screen.findByText("Not found")).toBeInTheDocument();
    expect(screen.getByText("Found. Supported in a later update.")).toBeInTheDocument();
    expect(screen.getAllByRole("switch")).toHaveLength(2);
  });

  it("stays skipped when Continue finishes after Skip setup", async () => {
    const saved: Config = { onboarding_done: false, redact_emails: true, tools: {} };
    let finishContinue = () => {};
    vi.mocked(api.saveConfig).mockImplementation((change) =>
      "tools" in change
        ? new Promise((resolve) => {
            finishContinue = () => resolve(saved);
          })
        : Promise.resolve(saved),
    );
    const { hook, history } = memoryLocation({ path: "/welcome/tools", record: true });
    renderWithQuery(
      <Router hook={hook}>
        <Route path="/welcome/tools">
          <FindTools />
        </Route>
      </Router>,
    );
    await screen.findByRole("heading", { name: "Claude Code" });
    fireEvent.click(screen.getByRole("button", { name: "Continue" }));
    fireEvent.click(screen.getByRole("button", { name: "Skip setup" }));
    await waitFor(() => expect(history.at(-1)).toBe("/home"));
    await act(async () => {
      finishContinue();
      await new Promise((resolve) => setTimeout(resolve, 50));
    });
    expect(history.at(-1)).toBe("/home");
  });
});
