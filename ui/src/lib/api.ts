// Client for Grace's local API. In the desktop app the address and token come
// from the app itself; under `grace serve` the token arrives in the URL fragment.

export type ToolId = "claude_code" | "codex" | "antigravity" | "ollama" | "cursor";

export interface ToolStatus {
  tool: ToolId;
  name: string;
  found: boolean;
  version: string | null;
  data_dir: string | null;
  sessions: number | null;
  executable: string | null;
  readable_now: boolean;
  notes: string[];
}

export interface DoctorReport {
  grace_home: string;
  grace_home_exists: boolean;
  tools: ToolStatus[];
}

export interface Config {
  onboarding_done: boolean;
  redact_emails: boolean;
  tools: Record<string, { enabled: boolean }>;
}

export interface ScanReport {
  sessions_found: number;
  parsed: number;
  skipped: number;
  removed: number;
  events_added: number;
  unknown: Record<string, number>;
  errors: string[];
  duration_ms: number;
}

export interface ScanJob {
  running: boolean;
  done: number;
  total: number;
  current: string | null;
  last: ScanReport | null;
  error: string | null;
}

export interface SessionRow {
  id: number;
  tool: ToolId;
  session_id: string;
  title: string | null;
  project_path: string | null;
  project_name: string | null;
  started_at: string | null;
  last_active_at: string | null;
  turns: number;
  compactions: number;
  event_count: number;
  version: string | null;
  entrypoint: string | null;
  models: string[];
  source_file: string;
  first_prompt: string | null;
  last_prompt: string | null;
}

export type EventKind =
  | "user_message"
  | "assistant_message"
  | "tool_call"
  | "tool_result"
  | "request_snapshot"
  | "instruction_load"
  | "compaction"
  | "resume"
  | "model_switch"
  | "handoff"
  | "task_update"
  | "hook_run"
  | "unknown";

export type BoundaryKind = "session_start" | "compaction" | "resume" | "model_switch" | "handoff";

export interface EventRow {
  seq: number;
  kind: EventKind;
  label: string;
  line_no: number;
  turn: number | null;
  timestamp: string | null;
  model: string | null;
  summary: string;
  detail: Record<string, unknown>;
}

export interface BoundaryRow {
  kind: BoundaryKind;
  event_seq: number;
  line_no: number;
  timestamp: string | null;
  detail: Record<string, unknown>;
}

export interface SessionDetail {
  session: SessionRow;
  boundaries: BoundaryRow[];
  events: EventRow[];
  next_after: number | null;
}

export class ApiError extends Error {
  constructor(
    readonly status: number,
    message: string,
  ) {
    super(message);
  }
}

const TOKEN_KEY = "grace-token";

/** Moves `#token=…` from the address bar into session storage. */
export function captureTokenFromHash(): void {
  const match = window.location.hash.match(/token=([0-9A-Za-z_-]+)/);
  if (match?.[1]) {
    sessionStorage.setItem(TOKEN_KEY, match[1]);
    window.history.replaceState(null, "", `${window.location.pathname}#/`);
  }
}

interface ApiInfo {
  baseUrl: string;
  token: string;
}

let info: Promise<ApiInfo> | null = null;

async function resolveInfo(): Promise<ApiInfo> {
  if ("__TAURI_INTERNALS__" in window) {
    const { invoke } = await import("@tauri-apps/api/core");
    const fromApp = await invoke<{ base_url: string; token: string }>("api_info");
    return { baseUrl: fromApp.base_url, token: fromApp.token };
  }
  return { baseUrl: "", token: sessionStorage.getItem(TOKEN_KEY) ?? "" };
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  info ??= resolveInfo();
  const { baseUrl, token } = await info;
  const response = await fetch(`${baseUrl}${path}`, {
    ...init,
    headers: {
      Authorization: `Bearer ${token}`,
      "Content-Type": "application/json",
      ...init?.headers,
    },
  });
  if (!response.ok) {
    throw new ApiError(response.status, await response.text());
  }
  return (await response.json()) as T;
}

export interface SessionsParams {
  q?: string;
  project?: string;
  limit?: number;
}

export const api = {
  doctor: () => request<DoctorReport>("/api/doctor"),
  config: () => request<Config>("/api/config"),
  saveConfig: (patch: Partial<Config>) =>
    request<Config>("/api/config", { method: "PUT", body: JSON.stringify(patch) }),
  startScan: () => request<{ started: boolean }>("/api/scan", { method: "POST" }),
  scanStatus: () => request<ScanJob>("/api/scan"),
  sessions: (params: SessionsParams = {}) => {
    const query = new URLSearchParams();
    if (params.q) query.set("q", params.q);
    if (params.project) query.set("project", params.project);
    if (params.limit) query.set("limit", String(params.limit));
    return request<SessionRow[]>(`/api/sessions?${query}`);
  },
  session: (id: number, after?: number) =>
    request<SessionDetail>(`/api/sessions/${id}${after === undefined ? "" : `?after=${after}`}`),
  projects: () => request<ProjectSummary[]>("/api/projects"),
  projectRules: (id: number) => request<ProjectRules>(`/api/projects/${id}/rules`),
  setupRules: (id: number, rules: NewRule[]) =>
    request<Rule[]>(`/api/projects/${id}/rules/setup`, {
      method: "POST",
      body: JSON.stringify({ rules }),
    }),
  addRule: (id: number, rule: NewRule) =>
    request<Rule>(`/api/projects/${id}/rules`, { method: "POST", body: JSON.stringify(rule) }),
  updateRule: (id: number, ruleId: string, edit: { text?: string; pinned?: boolean }) =>
    request<Rule>(`/api/projects/${id}/rules/${ruleId}`, {
      method: "PUT",
      body: JSON.stringify(edit),
    }),
  projectManifest: (id: number) => request<SessionCheck>(`/api/projects/${id}/manifest`),
  connectPreview: (id: number) =>
    request<{ changes: PlannedChange[] }>(`/api/projects/${id}/connect`),
  connect: (id: number, files: string[]) =>
    request<Change[]>(`/api/projects/${id}/connect`, {
      method: "POST",
      body: JSON.stringify({ files }),
    }),
  changes: () => request<Change[]>("/api/changes"),
  undoChange: (id: number) => request<Change>(`/api/changes/${id}/undo`, { method: "POST" }),
};

export interface ProjectSummary {
  id: number;
  name: string;
  path: string;
  /** The folder is on this computer. */
  exists: boolean;
  has_rules: boolean;
  rules: number;
  sessions: number;
  last_active_at: string | null;
}

export interface Rule {
  id: string;
  text: string;
  pinned: boolean;
  applies_to: string[];
}

export interface NewRule {
  id?: string | null;
  text: string;
  pinned?: boolean;
}

export interface Decision {
  id: string;
  date: string | null;
  text: string;
}

export interface ProjectRules {
  has_rules: boolean;
  keep_path: string;
  rules: Rule[];
  decisions: Decision[];
  /** Before setup: rules found in AGENTS.md and CLAUDE.md. */
  suggested: { id: string | null; text: string }[];
}

export type DeliveryStatus = "reached" | "cut_short" | "changed" | "lost";

export interface Delivery {
  rule_id: string;
  pinned: boolean;
  status: DeliveryStatus;
  line_no: number;
}

export interface Check {
  boundary_idx: number;
  kind: BoundaryKind;
  line_no: number;
  request_line: number | null;
  files_loaded: string[];
  deliveries: Delivery[];
}

export interface Manifest {
  session_ref: number;
  checks: Check[];
  shadowing: string | null;
}

export interface SessionCheck {
  session: { id: number; session_id: string; title: string | null; last_active_at: string | null };
  manifest: Manifest;
}

export interface PlannedChange {
  file: string;
  path: string;
  summary: string;
  before: string | null;
  after: string;
}

export interface Change {
  id: number;
  made_at: string;
  path: string;
  summary: string;
  created_file: boolean;
  undone_at: string | null;
}

/** The plain-words message from an API error, when it has one. */
export function errorMessage(error: unknown, fallback: string): string {
  if (error instanceof ApiError) {
    try {
      const body = JSON.parse(error.message) as { error?: unknown };
      if (typeof body.error === "string") return body.error;
    } catch {
      // Not JSON: fall through.
    }
  }
  return fallback;
}
