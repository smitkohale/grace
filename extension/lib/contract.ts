// What the extension and Grace's local API say to each other, version 1.
// docs/plans/m6-extension.md explains each request.

/** Where Grace listens for the extension, and only for it. */
export const GRACE = "http://127.0.0.1:24723";
export const API = "/api/extension/v1";

export type SiteId = "chatgpt" | "claude" | "gemini";

export interface Project {
  id: number;
  name: string;
}

export interface Message {
  role: "user" | "assistant";
  text: string;
}

/** A conversation, as the page shows it. */
export interface Chat {
  site: SiteId;
  /** The id in the page's address. A temporary chat has none. */
  chat_id: string | null;
  /** Without its query and fragment. */
  url: string;
  title: string;
  messages: Message[];
}

/** POST /pair */
export interface PairRequest {
  code: string;
}
export interface PairReply {
  token: string;
}

/** GET /projects, last worked on first */
export interface ProjectsReply {
  projects: Project[];
}

/** POST /packs */
export interface PackRequest {
  project_id: number;
  for: SiteId;
}
export interface PackReply {
  text: string;
}

/** POST /chats */
export interface SaveRequest extends Chat {
  /** Null when the chat belongs to no project. */
  project_id: number | null;
}
export interface SaveReply {
  /** Names this save, for DELETE /chats/{id}. */
  id: string;
}
