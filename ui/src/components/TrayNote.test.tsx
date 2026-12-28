import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { TrayNote } from "./TrayNote";

const desktop = () => Object.assign(window, { __TAURI_INTERNALS__: {} });

describe("TrayNote", () => {
  beforeEach(() => localStorage.clear());
  afterEach(() => {
    delete (window as { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
    vi.restoreAllMocks();
  });

  it("tells Windows users where the tray icon hides", () => {
    desktop();
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Windows NT 10.0)");
    render(<TrayNote />);
    expect(screen.getByText(/click \^ next to the clock/)).toBeInTheDocument();
  });

  it("names the menu bar on a Mac", () => {
    desktop();
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Macintosh)");
    render(<TrayNote />);
    expect(screen.getByText(/menu bar/)).toBeInTheDocument();
  });

  it("sends Linux users to the icon's menu, since a click only opens that", () => {
    desktop();
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (X11; Linux x86_64)");
    render(<TrayNote />);
    expect(screen.getByText(/system tray, then Open Grace\./)).toBeInTheDocument();
  });

  it("goes away for good once dismissed", () => {
    desktop();
    const { unmount } = render(<TrayNote />);
    fireEvent.click(screen.getByRole("button", { name: "Got it" }));
    expect(screen.queryByRole("note")).not.toBeInTheDocument();
    unmount();
    render(<TrayNote />);
    expect(screen.queryByRole("note")).not.toBeInTheDocument();
  });

  it("isn't shown in a browser, where there's no tray", () => {
    render(<TrayNote />);
    expect(screen.queryByRole("note")).not.toBeInTheDocument();
  });
});
