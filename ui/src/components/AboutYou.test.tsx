import { fireEvent, screen } from "@testing-library/react";
import { beforeEach, expect, it, vi } from "vitest";
import { ApiError } from "../lib/api";
import { outside } from "../lib/outside";
import { renderWithQuery } from "../test/render";
import { AboutYou } from "./AboutYou";

vi.mock("../lib/outside", async (original) => {
  const actual = await original<typeof import("../lib/outside")>();
  return { ...actual, outside: { profile: vi.fn(), saveProfile: vi.fn() } };
});

const of = (text: string) => ({ text, approved_at: "2026-12-17T10:00:00Z" });
let kept = "";

beforeEach(() => {
  vi.clearAllMocks();
  kept = "I run a plant shop.";
  vi.mocked(outside.profile).mockImplementation(async () => (kept ? of(kept) : null));
  vi.mocked(outside.saveProfile).mockImplementation(async (text) => {
    const before = kept ? of(kept) : null;
    kept = text.replace("sk-1", "[secret]");
    return { profile: kept ? of(kept) : null, before };
  });
});

const field = () => screen.findByRole("textbox", { name: "What those chats may know about you" });
const write = async (text: string) => {
  fireEvent.change(await field(), { target: { value: text } });
  fireEvent.click(screen.getByRole("button", { name: "Save" }));
};

it("saves what you write, and undoes it", async () => {
  renderWithQuery(<AboutYou />);
  expect(await field()).toHaveValue("I run a plant shop.");
  await write("I teach.");
  expect(await screen.findByText(/^Saved\. It's in the next/)).toHaveRole("status");
  expect(outside.saveProfile).toHaveBeenCalledWith("I teach.");
  fireEvent.click(screen.getByRole("button", { name: "Undo" }));
  expect(await screen.findByText("Undone.")).toBeInTheDocument();
  expect(await field()).toHaveValue("I run a plant shop.");
});

it("says when it was emptied, and when a secret was taken out", async () => {
  renderWithQuery(<AboutYou />);
  await write("");
  expect(await screen.findByText(/^Removed\./)).toBeInTheDocument();
  await write("My key is sk-1");
  expect(await screen.findByText(/^Saved, without something/)).toBeInTheDocument();
  expect(await field()).toHaveValue("My key is [secret]");
});

it("keeps your words when saving fails", async () => {
  const why = "That's too long.";
  vi.mocked(outside.saveProfile).mockRejectedValue(
    new ApiError(400, JSON.stringify({ error: why })),
  );
  renderWithQuery(<AboutYou />);
  await write("a".repeat(2001));
  expect(await screen.findByRole("alert")).toHaveTextContent(why);
  expect(await field()).toHaveValue("a".repeat(2001));
  expect(screen.getByText("2,001 of at most 2,000 characters")).toBeInTheDocument();
});
