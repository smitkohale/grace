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
  /** One line per session that couldn't be read. */
  errors: string[];
  /** Tools none of whose sessions could be read. */
  unread: { tool: ToolId; why: string }[];
  duration_ms: number;
}

export interface ScanJob {
  running: boolean;
  done: number;
  total: number;
  current: string | null;
  last: ScanReport | null;
  /** What looking for broken rules after the last scan turned up. */
  found?: { breaks: number; errors: string[] } | null;
  /** Why the last scan didn't finish, if it didn't. */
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

/** A part of Grace that other people made, from scripts/licenses.mjs. */
export interface LicensedPart {
  kind: "fonts" | "window" | "engine" | "inside";
  name: string;
  version: string;
  license: string;
  note?: string;
  /** Where its source code is, when its license asks us to say so. */
  source?: string;
  /** Which of `texts` are its license. */
  texts: number[];
}

export interface Licenses {
  packages: LicensedPart[];
  texts: string[];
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
  health: () => request<{ version: string }>("/api/health"),
  /** A file of the page itself. Not from a cache, which could be an older Grace's. */
  licenses: async () => {
    const response = await fetch("./licenses.json", { cache: "no-store" });
    if (!response.ok) throw new ApiError(response.status, await response.text());
    return (await response.json()) as Licenses;
  },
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
  /** A page of a session: after an event, or from a transcript line on. */
  session: (id: number, page: { after?: number; fromLine?: number } = {}) => {
    const query =
      page.after !== undefined
        ? `?after=${page.after}`
        : page.fromLine !== undefined
          ? `?from_line=${page.fromLine}`
          : "";
    return request<SessionDetail>(`/api/sessions/${id}${query}`);
  },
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
  changeGroups: () => request<ChangeGroup[]>("/api/change-groups"),
  undoGroup: (id: number) => request<Change[]>(`/api/change-groups/${id}/undo`, { method: "POST" }),
  incidents: (project?: number) =>
    request<IncidentRow[]>(`/api/incidents${project === undefined ? "" : `?project=${project}`}`),
  incident: (id: number) => request<Incident>(`/api/incidents/${id}`),
  evidence: (id: number) => request<EvidenceLine[]>(`/api/incidents/${id}/evidence`),
  fixPreview: (id: number) => request<FixPlan>(`/api/incidents/${id}/fix`),
  applyFix: (id: number, choice: { files: string[]; decision_text?: string | null }) =>
    request<AppliedFix>(`/api/incidents/${id}/fix`, {
      method: "POST",
      body: JSON.stringify(choice),
    }),
  saveReport: (id: number) => request<Change>(`/api/incidents/${id}/report`, { method: "POST" }),
  flag: (session: number, flag: { turn: number; rule_id: string; note?: string | null }) =>
    request<Incident>(`/api/sessions/${session}/flags`, {
      method: "POST",
      body: JSON.stringify(flag),
    }),
  setCheck: (project: number, ruleId: string, check: CheckKind | null) =>
    request<Rule>(`/api/projects/${project}/rules/${ruleId}/check`, {
      method: "PUT",
      body: JSON.stringify({ check }),
    }),
  blockPreview: (project: number, ruleId: string, on: boolean) =>
    request<SwitchPlan>(`/api/projects/${project}/rules/${ruleId}/block?on=${on}`),
  home: (todayFrom: number) => request<HomeData>(`/api/home?today_from=${todayFrom}`),
  overview: (project: number) => request<Overview>(`/api/projects/${project}/overview`),
  tasks: (project: number) => request<TaskList>(`/api/projects/${project}/tasks`),
  addTask: (project: number, text: string) =>
    request<UserTask>(`/api/projects/${project}/tasks`, {
      method: "POST",
      body: JSON.stringify({ text }),
    }),
  setTaskDone: (project: number, task: number, done: boolean) =>
    request<UserTask>(`/api/projects/${project}/tasks/${task}`, {
      method: "PATCH",
      body: JSON.stringify({ done }),
    }),
  deleteTask: (project: number, task: number) =>
    request<UserTask>(`/api/projects/${project}/tasks/${task}`, { method: "DELETE" }),
  restoreTask: (project: number, task: number) =>
    request<UserTask>(`/api/projects/${project}/tasks/${task}/restore`, { method: "POST" }),
  uncommitted: (project: number) =>
    request<Uncommitted | null>(`/api/projects/${project}/uncommitted`),
  brief: (project: number) => request<Brief>(`/api/projects/${project}/brief`),
  briefPreview: (project: number, on: boolean) =>
    request<SwitchPlan>(`/api/projects/${project}/brief/preview?on=${on}`),
  setBrief: (project: number, on: boolean, files: string[]) =>
    request<AppliedSwitch>(`/api/projects/${project}/brief`, {
      method: "POST",
      body: JSON.stringify({ on, files }),
    }),
  setBlock: (project: number, ruleId: string, on: boolean, files: string[]) =>
    request<AppliedSwitch>(`/api/projects/${project}/rules/${ruleId}/block`, {
      method: "POST",
      body: JSON.stringify({ on, files }),
    }),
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

/** What counts as breaking a rule, when Grace can tell without AI (M2). */
export type CheckKind =
  | { type: "bash_forbid"; pattern: string }
  | { type: "path_forbid"; glob: string }
  | { type: "text_forbid"; pattern: string }
  | { type: "require_before"; first: string; then: string };

/** A rule's check; with `block`, Grace's hook refuses calls that break it. */
export type RuleCheck = CheckKind & { block: boolean };

export interface Rule {
  id: string;
  text: string;
  pinned: boolean;
  applies_to: string[];
  check?: RuleCheck | null;
  /** On the Rules tab: Grace's suggestion, for a rule without a check. */
  suggested_check?: CheckKind | null;
  /** Calls Grace's hook refused for this rule in the last 7 days. */
  blocked_this_week?: number;
  /** The newest problem with this rule that isn't fixed. */
  open_incident?: number | null;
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
  /** Made only when chosen, such as adding a line to .gitignore. */
  optional?: boolean;
}

export interface Change {
  id: number;
  made_at: string;
  path: string;
  summary: string;
  created_file: boolean;
  undone_at: string | null;
  /** The group it was made in, such as one Fix it. */
  group_id?: number | null;
}

/** Changes made together, such as one Fix it, and undone together. */
export interface ChangeGroup {
  id: number;
  made_at: string;
  summary: string;
  undone_at: string | null;
  changes: Change[];
}

export type VerdictKind =
  | "never_loaded"
  | "lost_at_context_change"
  | "lost_in_handoff"
  | "cut_short"
  | "overridden"
  | "safety_check_didnt_fire"
  | "ignored";

export type Confidence = "high" | "medium" | "low";

/** A transcript line a verdict rests on. */
export interface Citation {
  what: string;
  file: string;
  session_id: string;
  line: number;
  turn: number | null;
}

export interface Verdict {
  kind: VerdictKind;
  reason: string | null;
  confidence: Confidence;
  confidence_reasons: string[];
  changed_wording: boolean;
  sentence: string;
  explanation: string;
  citations: Citation[];
  conflict: Citation | null;
}

export interface IncidentRow {
  id: number;
  project_name: string;
  project_path: string;
  rule_id: string;
  rule_text: string;
  /** The first break's verdict. */
  verdict: VerdictKind;
  state: "open" | "fixed";
  opened_at: string;
  breaks: number;
}

export interface BreakRow {
  id: number;
  found_by: "check" | "flag";
  line_no: number;
  turn: number | null;
  ts: string | null;
  tool: string | null;
  matched: string | null;
  note: string | null;
  verdict: Verdict;
}

export interface TimelineItem {
  kind: BoundaryKind | "break";
  line_no: number;
  turn: number | null;
  /** What became of the rule at a context change, once a request shows it. */
  delivery: DeliveryStatus | null;
}

/** A problem as Why it broke shows it; the headline fields are its first break's. */
export interface Incident {
  row: IncidentRow;
  session_ref: number | null;
  session_id: string;
  source_file: string;
  breaks: BreakRow[];
  timeline: TimelineItem[];
  fix_group: number | null;
  project_id: number | null;
  label: string;
  sentence: string;
  explanation: string;
  confidence: Confidence;
  confidence_reasons: string[];
  citations: Citation[];
}

export interface EvidenceLine {
  label: string;
  file: string;
  line: number;
  turn: number | null;
  text: string;
}

export type FixKind =
  | "connect"
  | "pin_and_resend"
  | "decision"
  | "repair_hook"
  | "block"
  | "advice";

export interface FixPlan {
  kind: FixKind;
  summary: string;
  changes: PlannedChange[];
  advice: string | null;
  decision_text: string | null;
}

export interface SelfTestResult {
  rule_id: string;
  tool: string;
  sample: string;
  refused: boolean;
  message: string;
}

export interface AppliedFix {
  group_id: number;
  changes: Change[];
  self_test: SelfTestResult[] | null;
}

/** What a switch that changes files would do: a rule's block or a project's brief. */
export interface SwitchPlan {
  on: boolean;
  summary: string;
  /** Empty when it's already so. */
  changes: PlannedChange[];
}

export interface AppliedSwitch {
  group_id: number | null;
  changes: Change[];
  /** The brief only: why a new session wouldn't get it, when Grace tried it. */
  problem?: string | null;
}

/** Where you left off, for new Claude Code sessions in a project (M3). */
export interface Brief {
  on: boolean;
  /** What a session starting now would get; null before the first session. */
  text: string | null;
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

// ----- Where you left off (M3) -----

/** The transcript line something came from. */
export interface Cite {
  session_ref: number;
  line_no: number;
  turn: number | null;
}

export type TaskStatus = "pending" | "in_progress" | "completed";

/** A task someone added in Grace. */
export interface UserTask {
  id: number;
  project_path: string;
  text: string;
  created_at: string;
  done_at: string | null;
}

export type FileChange = "added" | "modified" | "deleted" | "renamed" | "untracked";

export interface Uncommitted {
  files: { path: string; change: FileChange }[];
}

export type NextStep =
  | { kind: "problem"; incident_id: number; rule_id: string; rule_text: string }
  | { kind: "task"; text: string; at: Cite }
  | { kind: "uncommitted"; files: number }
  | { kind: "last_asked"; text: string; at: Cite }
  | { kind: "open_session"; session_ref: number };

export interface ResumeCard {
  project: { id: number; name: string; path: string };
  last_session: {
    session_ref: number;
    session_id: string;
    tool: ToolId;
    title: string | null;
    started_at: string | null;
    last_active_at: string | null;
    duration_ms: number | null;
    turns: number;
  };
  last_asked: { text: string; at: Cite } | null;
  files_changed: {
    total: number;
    recent: { path: string; edits: number; at: Cite }[];
  };
  open_tasks: { text: string; status: TaskStatus; at: Cite }[];
  your_tasks: UserTask[];
  open_problems: { incident_id: number; rule_id: string; rule_text: string; opened_at: string }[];
  uncommitted: Uncommitted | null;
  next_step: NextStep;
}

/** One thing Home says needs a look. */
export type NeedsALook =
  | {
      kind: "problem";
      incident_id: number;
      rule_id: string;
      rule_text: string;
      project_id: number;
      project: string;
    }
  | {
      /** Pinned rules that didn't reach the AI after the latest context change. */
      kind: "lost";
      rules: { rule_id: string; rule_text: string }[];
      project_id: number;
      project: string;
      change: BoundaryKind;
      at: Cite;
    };

export interface HomeData {
  needs_a_look: NeedsALook[];
  all_reached_today: boolean;
  cards: ResumeCard[];
}

export interface TaskList {
  yours: UserTask[];
  sessions: {
    session_ref: number;
    session_id: string;
    tool: ToolId;
    title: string | null;
    last_active_at: string | null;
    tasks: { text: string; status: TaskStatus; at: Cite }[];
  }[];
}

export type Happened =
  | {
      kind: "session";
      session_ref: number;
      tool: ToolId;
      title: string | null;
      last_prompt: string | null;
    }
  | { kind: "context_change"; change: BoundaryKind; source: Cite }
  | { kind: "problem"; incident_id: number; rule_id: string; rule_text: string }
  | { kind: "decision"; id: string; text: string }
  | { kind: "task_added"; task_id: number; text: string }
  /** An agent finished it, at `source`; with none, you finished one of yours. */
  | { kind: "task_done"; text: string; source: Cite | null };

/** `at` is a time, or only a day (`2026-12-15`) for a decision. */
export type OverviewItem = { at: string } & Happened;

export interface Overview {
  project: { id: number; name: string; path: string };
  from: string;
  items: OverviewItem[];
}
