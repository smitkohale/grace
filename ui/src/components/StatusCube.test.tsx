import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { StatusCube } from "./StatusCube";

describe("StatusCube", () => {
  it("always pairs the shape with a word (DESIGN §6)", () => {
    const statuses = [
      ["reached", "Reached"],
      ["cut_short", "Cut short"],
      ["changed", "Changed"],
      ["lost", "Lost"],
      ["not_checked", "Not checked yet"],
      ["not_on_record", "Couldn't check"],
    ] as const;
    for (const [status, label] of statuses) {
      const { container, unmount } = render(<StatusCube status={status} />);
      expect(screen.getByText(label)).toBeInTheDocument();
      expect(container.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
      expect(container.querySelector(`[data-status="${status}"]`)).not.toBeNull();
      unmount();
    }
  });

  it("can name the tool for screen readers", () => {
    render(<StatusCube status="lost" tool="Claude Code" />);
    expect(screen.getByText("Claude Code:")).toHaveClass("sr-only");
  });
});
