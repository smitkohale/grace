import { screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { renderAt } from "../test/render";
import { AppShell } from "./AppShell";

it.each([
  ["/home", "Home"],
  ["/projects/7/continue/codex", "Projects"],
  ["/handoffs/7K2F", "Projects"],
  ["/sessions/3/line/9", "Sessions"],
  ["/scoreboard/30/all", "Suggest an AI"],
])("marks where you are in the menu at %s", (path, name) => {
  renderAt(path, <AppShell>…</AppShell>);
  const marked = screen.getAllByRole("link").filter((link) => link.hasAttribute("aria-current"));
  expect(marked.map((link) => link.textContent)).toEqual([name]);
});
