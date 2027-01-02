import { screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { api, type Reader } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { NotInAntigravity } from "./NotInAntigravity";

const antigravity: Reader = {
  tool: "antigravity",
  name: "Antigravity",
  found: true,
  folder: "C:/Users/Test User/.gemini/antigravity",
  on: true,
  offer: false,
  compressed: 0,
};

it("says what doesn't work only to people who use it with Grace", async () => {
  const tools = vi.spyOn(api, "tools").mockResolvedValue([antigravity]);
  const { unmount } = renderWithQuery(<NotInAntigravity about="safeStop" />);
  expect(await screen.findByText(/can't make checkpoints by myself in Antigravity/)).toBeVisible();
  unmount();

  for (const more of [{ on: false }, { found: false }]) {
    tools.mockClear();
    tools.mockResolvedValue([{ ...antigravity, ...more }]);
    const shown = renderWithQuery(<NotInAntigravity about="rules" />);
    await waitFor(() => expect(tools).toHaveBeenCalled());
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(shown.container).toBeEmptyDOMElement();
    shown.unmount();
  }
});
