import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api, type ProjectSummary } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { YourRules } from "./YourRules";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: {
      ...actual.api,
      projects: vi.fn(),
      projectRules: vi.fn(),
      setupRules: vi.fn(async () => []),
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

const navigate = vi.fn();
vi.mock("wouter", async (importOriginal) => {
  const actual = await importOriginal<typeof import("wouter")>();
  return { ...actual, useLocation: () => ["/welcome/rules", navigate] };
});

const project = (over: Partial<ProjectSummary>): ProjectSummary => ({
  id: 1,
  name: "Maple & Moss",
  path: "C:UsersTest UserProjectsMaple & Moss",
  exists: true,
  has_rules: false,
  rules: 0,
  sessions: 2,
  last_active_at: "2026-11-25T09:01:01.000Z",
  last_tool: "claude_code",
  ...over,
});

beforeEach(() => {
  vi.mocked(api.projects).mockResolvedValue([
    project({}),
    project({ id: 2, name: "Old thing", path: "D:/old", exists: false }),
  ]);
  vi.mocked(api.projectRules).mockResolvedValue({
    has_rules: false,
    keep_path: "",
    rules: [],
    decisions: [],
    suggested: [
      { id: "R1", text: "Use pnpm, never npm." },
      { id: "R2", text: "Never edit files in migrations/." },
    ],
  });
  navigate.mockClear();
});

describe("Your rules (setup step 3)", () => {
  it("offers the projects that are on this computer", async () => {
    renderWithQuery(<YourRules />);
    expect(await screen.findByRole("radio", { name: /Maple & Moss/ })).toBeChecked();
    expect(screen.getByRole("radio", { name: /Old thing/ })).toBeDisabled();
  });

  it("saves the ticked rules, the important and the added ones, then moves on to Connect", async () => {
    renderWithQuery(<YourRules />);
    const r2 = await screen.findByRole("checkbox", {
      name: "R2 Never edit files in migrations/.",
    });
    expect(r2).toBeChecked();
    fireEvent.click(screen.getByRole("checkbox", { name: "R1 Use pnpm, never npm." }));
    fireEvent.click(screen.getByRole("switch", { name: "Important: tell me when R2 gets lost" }));
    fireEvent.change(screen.getByRole("textbox", { name: "Add a rule in plain words" }), {
      target: { value: "Write tests first." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add" }));
    fireEvent.click(screen.getByRole("button", { name: "Save rules" }));

    await waitFor(() =>
      expect(api.setupRules).toHaveBeenCalledWith(1, [
        { id: "R2", text: "Never edit files in migrations/.", pinned: true },
        { id: null, text: "Write tests first.", pinned: false },
      ]),
    );
    await waitFor(() => expect(navigate).toHaveBeenCalledWith("/welcome/connect/1"));
  });
});
