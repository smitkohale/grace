import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { ConnectPanel } from "./ConnectPanel";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    api: { ...actual.api, connectPreview: vi.fn(), connect: vi.fn(async () => []) },
  };
});

beforeEach(() => {
  vi.mocked(api.connectPreview).mockResolvedValue({
    changes: [
      {
        file: "AGENTS.md",
        path: "C:pAGENTS.md",
        summary: "Add a rules block with 2 rules to AGENTS.md",
        before: "# Agents\n",
        after: "# Agents\n\n<!-- grace:begin -->\n- [R1] Use pnpm.\n<!-- grace:end -->\n",
        optional: true,
      },
      {
        file: "CLAUDE.md",
        path: "C:pCLAUDE.md",
        summary: "Add `@AGENTS.md` to CLAUDE.md, so Claude Code also loads AGENTS.md",
        before: "# Notes\n",
        after: "# Notes\n\n@AGENTS.md\n",
        optional: true,
      },
    ],
  });
});

describe("ConnectPanel (setup step 4)", () => {
  it("lists each change in plain words, with the exact text on request", async () => {
    renderWithQuery(<ConnectPanel projectId={1} onDone={() => {}} />);
    expect(
      await screen.findByText("Add a rules block with 2 rules to AGENTS.md"),
    ).toBeInTheDocument();
    expect(screen.getAllByText("Show exact changes")).toHaveLength(2);
    expect(screen.getByText(/- \[R1\] Use pnpm\./)).toBeInTheDocument();
  });

  it("changes only the ticked files, then finishes", async () => {
    const onDone = vi.fn();
    renderWithQuery(<ConnectPanel projectId={1} onDone={onDone} />);
    fireEvent.click(await screen.findByRole("checkbox", { name: "Change CLAUDE.md" }));
    fireEvent.click(screen.getByRole("button", { name: "Add my rules" }));
    await waitFor(() => expect(api.connect).toHaveBeenCalledWith(1, ["AGENTS.md"]));
    await waitFor(() => expect(onDone).toHaveBeenCalled());
  });

  it("lets people say not now without changing anything", async () => {
    const onDone = vi.fn();
    renderWithQuery(<ConnectPanel projectId={1} onDone={onDone} />);
    fireEvent.click(await screen.findByRole("button", { name: "Not now" }));
    expect(onDone).toHaveBeenCalled();
    expect(api.connect).not.toHaveBeenCalled();
  });
});
