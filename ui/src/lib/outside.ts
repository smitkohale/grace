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

export interface OllamaNow {
  on: boolean;
  /** Web pages that may use Ollama through Grace. */
  pages: string[];
  /** What the person said about each cloud model. */
  cloud: Record<string, boolean>;
  running: boolean;
  /** Why it doesn't run though it's on. */
  trouble: string | null;
  address: string;
  /** Cloud models that an app's request is held for right now. */
  waiting: string[];
}

/** One request to Ollama, and how much of it the model got. */
export interface OllamaRequest {
  at: string;
  path: string;
  model: string;
  size: { low: number; high: number };
  window: { tokens: number; source: string } | null;
  /** The largest window the model was made for. */
  largest: number | null;
  fit: "fits" | "may_not_fit" | "too_long" | "unknown";
  /** The app asked Ollama to refuse a prompt that's too long, not to cut it. */
  refuses: boolean;
  rules_at_risk: { id: string; text: string; certain: boolean }[];
}

export interface PairedBrowser {
  id: number;
  name: string;
  paired_at: string;
}

export interface ExtensionNow {
  address: string;
  listening: boolean;
  trouble: string | null;
  code: { digits: string; expires_at: string } | null;
  browsers: PairedBrowser[];
}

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
  ollama: () => request<OllamaNow>("/api/ollama"),
  setOllama: (change: { on?: boolean; pages?: string[] }) =>
    request<OllamaNow>("/api/ollama", { method: "PUT", body: body(change) }),
  /** `null` takes an answer back. */
  answerCloud: (model: string, allow: boolean | null) =>
    request<OllamaNow>("/api/ollama/cloud", { method: "PUT", body: body({ model, allow }) }),
  requests: (session: number) => request<OllamaRequest[]>(`/api/sessions/${session}/requests`),
  deleteChat: (session: number) => request<void>(`/api/sessions/${session}`, { method: "DELETE" }),
  extension: () => request<ExtensionNow>("/api/extension"),
  showCode: () => request<ExtensionNow>("/api/extension/code", { method: "POST" }),
  hideCode: () => request<ExtensionNow>("/api/extension/code", { method: "DELETE" }),
  unpair: (id: number) =>
    request<ExtensionNow>(`/api/extension/browsers/${id}`, { method: "DELETE" }),
};
