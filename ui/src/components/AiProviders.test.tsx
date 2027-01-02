import { fireEvent, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { type Ais, ApiError, api, type SetUpAi } from "../lib/api";
import { PickBrain } from "../routes/PickBrain";
import { renderAt, renderWithQuery } from "../test/render";
import { AiProviders } from "./AiProviders";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  const names = ["ais", "pickAi", "saveAi", "aiModels", "removeAi"];
  const mocked = Object.fromEntries(names.map((name) => [name, vi.fn()]));
  return { ...actual, api: { ...actual.api, ...mocked } };
});

const groq = {
  id: "groq",
  name: "Groq",
  address: "https://api.groq.com/openai/v1",
  key_page: "https://console.groq.com/keys",
  note: "Has a free tier.",
};
const saved: SetUpAi = { ...groq, kind: "open_ai", model: "big" };
const nothing: Ais = { chosen: null, set_up: [], presets: [groq], ollama: null };

beforeEach(() => {
  vi.resetAllMocks();
  vi.mocked(api.ais).mockResolvedValue(nothing);
});

describe("Who writes Grace's answers", () => {
  it("checks a key, then saves it with a model", async () => {
    renderWithQuery(<AiProviders />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Use a key from an AI company (API key)" }),
    );
    const key = screen.getByLabelText("Key from the company (API key)");
    expect(key).toHaveAttribute("type", "password");
    expect(key).toHaveAccessibleDescription(
      /It isn't the same as a ChatGPT or Claude subscription\. .*never in a file/,
    );
    expect(screen.queryByText(/not yours\.$/)).toBeNull();
    vi.mocked(api.aiModels).mockRejectedValueOnce(
      new ApiError(400, '{"error":"Groq didn\'t accept the key."}'),
    );
    fireEvent.change(key, { target: { value: "wrong" } });
    fireEvent.click(screen.getByRole("button", { name: "Check it" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Groq didn't accept the key.");

    vi.mocked(api.aiModels).mockResolvedValue([{ id: "big", cloud: true, bytes: null }]);
    fireEvent.change(key, { target: { value: "right" } });
    fireEvent.click(screen.getByRole("button", { name: "Check it" }));
    const save = await screen.findByRole("button", { name: "Save and use it" });
    expect(save).toBeDisabled();
    expect(
      screen.getByText("(cloud): runs on the company's computers, not yours."),
    ).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText("Model"), { target: { value: "big" } });
    vi.mocked(api.saveAi).mockResolvedValue({ ...nothing, chosen: "groq", set_up: [saved] });
    fireEvent.click(save);
    expect(await screen.findByText("Answers now")).toBeInTheDocument();
    expect(api.saveAi).toHaveBeenCalledWith("groq", { key: "right", model: "big" });
  });

  it("stops using one, and removes it with its key after asking", async () => {
    const chosen: Ais = { ...nothing, chosen: "groq", set_up: [saved] };
    vi.mocked(api.ais).mockResolvedValue(chosen);
    renderWithQuery(<AiProviders />);
    vi.mocked(api.pickAi).mockResolvedValue({ ...chosen, chosen: null });
    fireEvent.click(await screen.findByRole("button", { name: "Stop using it" }));
    await waitFor(() => expect(api.pickAi).toHaveBeenCalledWith(null));
    fireEvent.click(await screen.findByRole("button", { name: "Remove Groq" }));
    expect(screen.getByText("Remove Groq, and its key from this computer?")).toBeInTheDocument();
    expect(api.removeAi).not.toHaveBeenCalled();
    vi.mocked(api.removeAi).mockResolvedValue(nothing);
    fireEvent.click(screen.getByRole("button", { name: "Remove it" }));
    await waitFor(() => expect(screen.queryByText("Groq")).toBeNull());
  });

  it("says how to get Ollama when it isn't running", async () => {
    renderWithQuery(<AiProviders />);
    fireEvent.click(await screen.findByRole("button", { name: "Use one on this computer" }));
    expect(screen.getByText(/Ollama isn't running/)).toBeInTheDocument();
    vi.mocked(api.ais).mockResolvedValue({
      ...nothing,
      ollama: [{ id: "small:2b", cloud: false, bytes: 2_700_000_000 }],
    });
    fireEvent.click(screen.getByRole("button", { name: "Look again" }));
    expect(await screen.findByRole("option", { name: "small:2b (2.7 GB)" })).toBeInTheDocument();
  });
});

describe("The optional setup question", () => {
  it("has No AI picked, and goes Home", async () => {
    const location = renderAt("/welcome/brain", <PickBrain />);
    expect(screen.getByRole("radio", { name: /No AI/ })).toBeChecked();
    vi.mocked(api.pickAi).mockResolvedValue(nothing);
    fireEvent.click(screen.getByRole("button", { name: "Done" }));
    await waitFor(() => expect(location.history).toContain("/home"));
  });
});
