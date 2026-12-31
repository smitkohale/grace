import { fireEvent, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../lib/api";
import { renderWithQuery } from "../test/render";
import { About } from "./About";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, api: { ...actual.api, health: vi.fn(), licenses: vi.fn() } };
});
vi.mock("../mascot/GraceMascot", () => ({ GraceMascot: () => <div data-testid="grace" /> }));

beforeEach(() => {
  vi.mocked(api.health).mockResolvedValue({ version: "1.2.3" });
  vi.mocked(api.licenses).mockResolvedValue({
    packages: [
      { kind: "fonts", name: "Inter", version: "5.3.0", license: "OFL-1.1", texts: [0] },
      {
        kind: "engine",
        name: "cssparser",
        version: "0.36.0",
        license: "MPL-2.0",
        source: "https://crates.io/crates/cssparser/0.36.0",
        texts: [1],
      },
      {
        kind: "engine",
        name: "objc2",
        version: "0.6.5",
        license: "MIT",
        note: "Copyright: its authors.",
        texts: [2, 3],
      },
    ],
    texts: ["Font terms", "Mozilla terms", "MIT terms", "More terms"],
  });
});

describe("About", () => {
  it("says which version this is, and Grace's own license", async () => {
    renderWithQuery(<About />);
    expect(await screen.findByText("Version 1.2.3")).toBeInTheDocument();
    expect(screen.getByText(/under the Apache-2\.0 license/)).toBeInTheDocument();
  });

  it("opens each part's license text", async () => {
    renderWithQuery(<About />);
    fireEvent.click(await screen.findByText("The engine (2)"));
    fireEvent.click(await screen.findByText(/^objc2 0\.6\.5/));
    expect(await screen.findByText("MIT terms")).toBeInTheDocument();
    expect(screen.getByText("More terms")).toBeInTheDocument();
    expect(screen.getByText("Copyright: its authors.")).toBeInTheDocument();
    expect(screen.queryByText("Font terms")).not.toBeInTheDocument();
  });

  it("says where an MPL part's source code is", async () => {
    renderWithQuery(<About />);
    fireEvent.click(await screen.findByText("The engine (2)"));
    fireEvent.click(await screen.findByText(/^cssparser 0\.36\.0/));
    expect(
      await screen.findByText(
        /source code is at https:\/\/crates\.io\/crates\/cssparser\/0\.36\.0/,
      ),
    ).toBeInTheDocument();
  });

  it("offers another try when the list doesn't load", async () => {
    vi.mocked(api.licenses).mockRejectedValueOnce(new Error("gone"));
    renderWithQuery(<About />);
    expect(await screen.findByRole("alert")).toHaveTextContent("I couldn't load the licenses.");
    fireEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Fonts (1)")).toBeInTheDocument();
  });
});
