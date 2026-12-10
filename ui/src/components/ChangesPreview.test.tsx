import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { PlannedChange } from "../lib/api";
import { ChangesPreview, chosenOptional } from "./ChangesPreview";

const changes: PlannedChange[] = [
  {
    file: "keep.toml",
    path: "C:/p/.grace/keep.toml",
    summary: "Turn on R1's block in keep.toml",
    before: "version = 1\n",
    after: "version = 1\n# block = true\n",
    optional: false,
  },
  {
    file: "settings.local.json",
    path: "C:/p/.claude/settings.local.json",
    summary: "Add Grace's hook for commands to Claude Code's settings",
    before: null,
    after: '{\n  "hooks": {}\n}\n',
    optional: false,
  },
  {
    file: ".gitignore",
    path: "C:/p/.gitignore",
    summary: "Add .claude/settings.local.json to .gitignore",
    before: "target/\n",
    after: "target/\n.claude/settings.local.json\n",
    optional: true,
  },
];

describe("ChangesPreview", () => {
  it("shows each change in plain words, with the exact text on request", () => {
    render(<ChangesPreview changes={changes} skipped={[]} onSkippedChange={() => {}} />);
    expect(screen.getByText("Turn on R1's block in keep.toml")).toBeInTheDocument();
    expect(screen.getByText("C:/p/.claude/settings.local.json · New file")).toBeInTheDocument();
    expect(screen.getAllByText("Show exact changes")).toHaveLength(3);
    expect(screen.getByText(/# block = true/)).toBeInTheDocument();
  });

  it("offers a choice only for the changes that can be left out", () => {
    const onSkippedChange = vi.fn();
    render(<ChangesPreview changes={changes} skipped={[]} onSkippedChange={onSkippedChange} />);
    expect(screen.getAllByRole("checkbox")).toHaveLength(1);
    const gitignore = screen.getByRole("checkbox", { name: "Change .gitignore" });
    expect(gitignore).toBeChecked();
    fireEvent.click(gitignore);
    expect(onSkippedChange).toHaveBeenCalledWith([".gitignore"]);
  });

  it("ticks a skipped change again", () => {
    const onSkippedChange = vi.fn();
    render(
      <ChangesPreview
        changes={changes}
        skipped={[".gitignore"]}
        onSkippedChange={onSkippedChange}
      />,
    );
    const gitignore = screen.getByRole("checkbox", { name: "Change .gitignore" });
    expect(gitignore).not.toBeChecked();
    fireEvent.click(gitignore);
    expect(onSkippedChange).toHaveBeenCalledWith([]);
  });

  it("lists the optional files still ticked", () => {
    expect(chosenOptional(changes, [])).toEqual([".gitignore"]);
    expect(chosenOptional(changes, [".gitignore"])).toEqual([]);
  });
});
