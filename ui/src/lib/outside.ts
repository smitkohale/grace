// The API for what goes on outside the AIs Grace reads (M6): the text for a
// web chat, the profile in it, Ollama through Grace and the browser extension.
import { request } from "./api";

export type PackTarget = "chatgpt" | "claude" | "gemini" | "generic";

export interface PackEntry {
  id: string;
  text: string;
}

export interface Pack {
  target: PackTarget;
  text: string;
  tokens: number;
  budget: number;
  left_out: {
    rules: PackEntry[];
    decisions: PackEntry[];
    profile: string[];
    left_off: string[];
  };
}

export interface Profile {
  text: string;
  approved_at: string;
}

export const PROFILE_MOST = 2000;

const body = (value: unknown) => JSON.stringify(value);

export const outside = {
  pack: (project: number, to: PackTarget, budget?: number) =>
    request<Pack>(
      `/api/projects/${project}/pack?for=${to}${budget === undefined ? "" : `&budget=${budget}`}`,
    ),
  profile: () => request<Profile | null>("/api/profile"),
  saveProfile: (text: string) =>
    request<{ profile: Profile | null; before: Profile | null }>("/api/profile", {
      method: "PUT",
      body: body({ text }),
    }),
};
