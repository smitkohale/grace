// Client for Grace's local API. In the desktop app the address and token come
// from the app itself; under `grace serve` the token arrives in the URL fragment.

import type { ScoreboardData } from "./scoreboard";

export type ToolId =
  | "claude_code"
  | "codex"
  | "antigravity"
  | "ollama"
  | "cursor"
  | "chatgpt"
  | "claude"
  | "gemini";

export interface ToolStatus {
  tool: ToolId;
  name: string;
  found: boolean;
  version: string | null;
  data_dir: string | null;
  sessions: number | null;
  executable: string | null;
  readable_now: boolean;
  /** Sessions the tool has compressed, which Grace can't read yet. */
  compressed: number;
  notes: string[];
}

/** A tool whose sessions Grace can read, if the person lets her (M4). */
export interface Reader {
  tool: ToolId;
  name: string;
  found: boolean;
  /** Where its sessions are. */
  folder: string;
  on: boolean;
  /** It's here, and the person hasn't said yet whether Grace may. */
  offer: boolean;
  compressed: number;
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

export type BoundaryKind =
  | "session_start"
  | "compaction"
  | "resume"
  | "model_switch"
  | "instructions_changed"
  | "handoff";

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

export async function request<T>(path: string, init?: RequestInit): Promise<T> {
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
  // "No content" has nothing to read.
  if (response.status === 204) return undefined as T;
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
  /** The last session with each AI, the latest first. */
  projectManifest: (id: number) => request<SessionCheck[]>(`/api/projects/${id}/manifest`),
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
  testIsFine: (id: number) =>
    request<Incident>(`/api/incidents/${id}/test/fine`, { method: "POST" }),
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
  hooks: (project: number) => request<ProjectHooks>(`/api/projects/${project}/hooks`),
  /** Opens Codex's list of hooks. `app` is null when there's none to open. */
  openCodexHooks: () =>
    request<{ app: HandoffApp | null }>("/api/codex/hooks/open", { method: "POST" }),
  tools: () => request<Reader[]>("/api/tools"),
  handoffPlan: (project: number, to: ToolId, from?: ToolId) =>
    request<HandoffPlan>(
      `/api/projects/${project}/handoff?${new URLSearchParams(from ? { to, from } : { to })}`,
    ),
  startHandoff: (project: number, start: { to: ToolId; from?: ToolId; add_rules: boolean }) =>
    request<{ handoff: Handoff; made: AppliedSwitch }>(`/api/projects/${project}/handoff`, {
      method: "POST",
      body: JSON.stringify(start),
    }),
  handoff: (mark: string) => request<HandoffView>(`/api/handoffs/${encodeURIComponent(mark)}`),
  openHandoff: (mark: string) =>
    request<OpenedApp>(`/api/handoffs/${encodeURIComponent(mark)}/open`, { method: "POST" }),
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
  askers: () => request<Asker[]>("/api/ask"),
  askPreview: (tool: ToolId, on: boolean) =>
    request<SwitchPlan>(`/api/ask/${tool}/preview?on=${on}`),
  setAsk: (tool: ToolId, on: boolean) =>
    request<AppliedSwitch>(`/api/ask/${tool}`, { method: "POST", body: JSON.stringify({ on }) }),
  chat: () => request<{ messages: ChatMessage[] }>("/api/chat"),
  askGrace: (question: string, project: number | null) =>
    request<ChatMessage>("/api/chat", {
      method: "POST",
      body: JSON.stringify({ question, project_id: project }),
    }),
  sendQuestion: (id: number) => request<ChatMessage>(`/api/chat/${id}/send`, { method: "POST" }),
  stopAnswer: (id: number) => request<ChatMessage>(`/api/chat/${id}/stop`, { method: "POST" }),
  setChatChange: (id: number, at: number, done: boolean) =>
    request<ChatMessage>(`/api/chat/${id}/changes/${at}`, {
      method: "PUT",
      body: JSON.stringify({ done }),
    }),
  clearChat: () => request<{ messages: ChatMessage[] }>("/api/chat", { method: "DELETE" }),
  suggest: (wanted: { job: string; free: boolean; local: boolean }) =>
    request<Suggestions>("/api/suggest", { method: "POST", body: JSON.stringify(wanted) }),
  scoreboard: (days: number, project: number | null) =>
    request<ScoreboardData>(
      `/api/scoreboard?days=${days}${project === null ? "" : `&project=${project}`}`,
    ),
  ais: () => request<Ais>("/api/ai"),
  pickAi: (id: string | null) =>
    request<Ais>("/api/ai/use", { method: "PUT", body: JSON.stringify({ id }) }),
  aiModels: (id: string, filled: FilledAi) =>
    request<AiModel[]>(`/api/ai/${id}/models`, { method: "POST", body: JSON.stringify(filled) }),
  saveAi: (id: string, filled: FilledAi) =>
    request<Ais>(`/api/ai/${id}`, { method: "PUT", body: JSON.stringify(filled) }),
  removeAi: (id: string) => request<Ais>(`/api/ai/${id}`, { method: "DELETE" }),
  brief: (project: number) => request<Brief>(`/api/projects/${project}/brief`),
  briefPreview: (project: number, on: boolean) =>
    request<SwitchPlan>(`/api/projects/${project}/brief/preview?on=${on}`),
  setBrief: (project: number, on: boolean, files: string[]) =>
    request<AppliedSwitch>(`/api/projects/${project}/brief`, {
      method: "POST",
      body: JSON.stringify({ on, files }),
    }),
  memory: (project: number) => request<MemoryLook>(`/api/projects/${project}/memory`),
  memoryRemoval: (project: number, key: string) =>
    request<MemoryRemoval>(`/api/projects/${project}/memory/${encodeURIComponent(key)}/removal`),
  takeOutMemory: (project: number, key: string, token: string) =>
    request<{ group_id: number }>(
      `/api/projects/${project}/memory/${encodeURIComponent(key)}/removal`,
      { method: "POST", body: JSON.stringify({ token }) },
    ),
  dismissMemory: (project: number, key: string, rule_id: string, dismissed: boolean) =>
    request<MemoryLook>(`/api/projects/${project}/memory/${encodeURIComponent(key)}/dismissed`, {
      method: "PUT",
      body: JSON.stringify({ rule_id, dismissed }),
    }),
  quickPlan: (project: number, wanted: QuickWanted) =>
    request<QuickPlan>(`/api/projects/${project}/quick-check/plan`, {
      method: "POST",
      body: JSON.stringify(wanted),
    }),
  quickAsk: (project: number, wanted: QuickWanted, token: string) =>
    request<QuickNow>(`/api/projects/${project}/quick-check`, {
      method: "POST",
      body: JSON.stringify({ ...wanted, token }),
    }),
  quickNow: (project: number) => request<QuickGoing>(`/api/projects/${project}/quick-check/now`),
  quickStop: (project: number) =>
    request<QuickNow | null>(`/api/projects/${project}/quick-check/stop`, { method: "POST" }),
  quickEarlier: (project: number) =>
    request<QuickEarlier[]>(`/api/projects/${project}/quick-check`),
  setBlock: (project: number, ruleId: string, on: boolean, files: string[]) =>
    request<AppliedSwitch>(`/api/projects/${project}/rules/${ruleId}/block`, {
      method: "POST",
      body: JSON.stringify({ on, files }),
    }),
};

// Memory check and Quick check (M7).

export type MemorySource = "claude_code" | "codex" | "claude_mem";

/** Where something is written. claude-mem's memories have a row, not a line. */
export interface MemoryCite {
  path: string;
  line: number | null;
  row: number | null;
}

/** Something an AI wrote down that goes against a rule or a decision. */
export interface MemoryFinding {
  key: string;
  source: MemorySource;
  rule_id: string;
  sureness: "sure" | "likely";
  /** The memory's own words, and the rule's. */
  says: string;
  rule_says: string;
  because: string;
  memory: MemoryCite;
  rule: MemoryCite;
  can_take_out: boolean;
  dismissed: boolean;
  /** Grace took it out, and the AI wrote it down again. */
  came_back: boolean;
}

export interface MemoryLook {
  findings: MemoryFinding[];
  unread: { path: string; why: string }[];
}

/** What taking a memory out would change. */
export interface MemoryRemoval {
  token: string;
  parts: { file: string; path: string; lines: [number, number]; text: string }[];
  note: string | null;
}

export interface QuickWanted {
  ai?: ToolId;
  new_chat?: boolean;
}

export interface QuickChat {
  id: number;
  session_id: string;
  title: string | null;
}

/** What a check would ask and cost. */
export interface QuickPlan {
  ai: ToolId;
  /** `null` for a new chat. */
  session: QuickChat | null;
  prompt: string;
  cost: { sentence: string };
  token: string;
}

export type QuickMark = "right" | "wrong" | "didnt_know" | "no_answer";

export interface QuickResult {
  ai: ToolId;
  answers: {
    question: { rule_id: string; text: string };
    mark: QuickMark;
    said: string | null;
  }[];
  right: number;
  missed: string[];
  counts: boolean;
  tokens: number | null;
}

/** How a project's latest check is going, or went. */
export type QuickNow = {
  ai: ToolId;
  session: QuickChat | null;
  started_at: string;
  ended_at: string | null;
} & (
  | { state: "asking"; stopping: boolean }
  | { state: "done"; result: QuickResult }
  | { state: "stopped" }
  | { state: "failed"; why: string }
);

export interface QuickGoing {
  now: QuickNow | null;
  /** The latest chat was compacted, and not checked since. */
  offer: { ai: ToolId; session: QuickChat; compacted_at: string } | null;
}

export interface QuickEarlier {
  id: number;
  ai: ToolId;
  session_id: string | null;
  asked_at: string;
  asked: number;
  knew: number;
  missed: string[];
  counts: boolean;
}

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
  /** Which AI the latest session was with. */
  last_tool: ToolId | null;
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

export type DeliveryStatus = "reached" | "cut_short" | "changed" | "lost" | "not_on_record";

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
  /** Why some of what the AI received isn't on record, when a rule wasn't in the rest. */
  missing: string | null;
}

export interface Manifest {
  session_ref: number;
  checks: Check[];
  shadowing: string | null;
}

export interface SessionCheck {
  session: {
    id: number;
    session_id: string;
    tool: ToolId;
    title: string | null;
    last_active_at: string | null;
  };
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
  | "not_on_record"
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
  /** The one that broke the rule. */
  tool: ToolId;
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
  /** `report` when the AI said so itself. */
  found_by: "check" | "flag" | "report";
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
  /** The check saved with its fix, when that no longer holds. */
  failed_test: { file: string; message: string } | null;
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

/** An AI on this computer, and whether it can ask Grace. */
export interface Asker {
  tool: ToolId;
  name: string;
  on: boolean;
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

export type HookState = "off" | "switched_off" | "waiting" | "on";

/** Whether an AI runs one of Grace's hooks. */
export interface HookRun {
  tool: ToolId;
  state: HookState;
}

/** Every AI that Grace reads, for what's on in the project; empty for what's off. */
export interface ProjectHooks {
  blocks: HookRun[];
  note: HookRun[];
}

/** Where you left off, for new sessions in a project (M3). */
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
    }
  | {
      /** The rules that the project's last hand-off lost. */
      kind: "handoff";
      mark: string;
      tool: ToolId;
      rules: { rule_id: string; rule_text: string }[];
      project_id: number;
      project: string;
    }
  | {
      /** An AI's memory that goes against these rules. */
      kind: "memory";
      source: MemorySource;
      rules: string[];
      project_id: number;
      project: string;
    }
  | {
      /** A check saved with a fix that no longer holds. */
      kind: "saved_test";
      incident_id: number;
      rule_id: string;
      file: string;
      project_id: number;
      project: string;
    }
  | { kind: "safe_stop"; project_id: number; project: string; tool: ToolId | null };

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
      duration_ms: number | null;
      files_changed: number;
    }
  | {
      /** A note that Grace wrote arrived in another chat, at `source`. */
      kind: "handoff";
      mark: string;
      from: ToolId;
      to: ToolId;
      source: Cite;
      note: NoteArrived;
      /** `null` until the AI has answered. */
      got: Got | null;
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

// ----- Carrying on in another AI (M4) -----

/** A rule or a decision, and whether the other AI loads it by itself. */
export interface Carried {
  id: string;
  text: string;
  loads: boolean;
}

export type HandoffApp = "codex" | "vs_code" | "claude";

/** What carrying on would do, before anything is written or opened. */
export interface HandoffPlan {
  from: ToolId;
  to: ToolId;
  app: HandoffApp | null;
  rules: Carried[];
  decisions: Carried[];
  /** What Grace would change so that the ones that don't load do. */
  changes: PlannedChange[];
  /** What keeps some out, when only the person can change that. */
  advice: string | null;
}

export interface Handoff {
  mark: string;
  project_path: string;
  from_tool: ToolId;
  from_session_id: string;
  to_tool: ToolId;
  created_at: string;
  note: string;
  rules: Carried[];
  decisions: Carried[];
  /** The changes that brought the rules along, if there were any. */
  group_id: number | null;
}

export type NoteArrived = "whole" | "edited" | "part";

export interface Count {
  arrived: number;
  /** Not in what's on record, and some of what arrived isn't. */
  unsure: number;
  of: number;
}

export interface Got {
  rules: Count;
  decisions: Count;
}

export interface Arrived extends Carried {
  /** `null` until the AI has answered. */
  status: DeliveryStatus | null;
  /** Why it didn't arrive, in a sentence. */
  why: string | null;
}

/** A chat that the note was sent in. */
export interface Arrival {
  session_ref: number;
  tool: ToolId;
  line_no: number;
  at: string | null;
  /** The chat's folder, when that isn't the project's. */
  elsewhere: string | null;
  note: NoteArrived;
  /** The line that shows which rules arrived. */
  request_line: number | null;
  rules: Arrived[];
  decisions: Arrived[];
  /** `null` until the AI has answered. */
  got: Got | null;
}

export interface HandoffView extends Handoff {
  project: { id: number; name: string; path: string };
  /** Grace reads the other AI's sessions, so she can check what arrives. */
  reads: boolean;
  /** The earliest first. */
  arrivals: Arrival[];
}

/** The app that Grace opened, and whether the note went with it. */
export interface OpenedApp {
  app: HandoffApp | null;
  filled: boolean;
}

export type FoundKind =
  | "asked"
  | "answered"
  | "did"
  | "rule"
  | "decision"
  | "task"
  | "problem"
  | "left_off";

/** Something Grace found in her own data, and where it is (R11). */
export interface Found {
  kind: FoundKind;
  text: string;
  project_name: string;
  project_path: string;
  tool: ToolId | null;
  at: string | null;
  session_ref: number | null;
  line_no: number | null;
  turn: number | null;
  file: string | null;
  id: string | null;
}

/** What goes to an AI, exactly. */
export interface ChatPreview {
  to: string;
  address: string;
  cloud: boolean;
  note: string | null;
  notes: number;
  /** How many earlier questions go along. */
  earlier: number;
  hidden: number;
  body: string;
}

/** A change to your tasks. It happens when you press it. */
export interface ChatChange {
  kind: "add" | "finish" | "reword";
  project_name: string;
  text: string;
  from: string | null;
  task_id: number | null;
  done: boolean;
}

export interface ChatMessage {
  id: number;
  asked_at: string;
  project_path: string | null;
  question: string;
  notes: Found[];
  state: "found" | "ready" | "sent" | "answered" | "failed";
  provider: string | null;
  model: string | null;
  preview: ChatPreview | null;
  answer: string | null;
  /** Grace said it herself; otherwise it's a model's opinion (R10). */
  by_grace: boolean;
  cited: number[];
  cut: boolean;
  trouble: string | null;
  changes: ChatChange[];
}

export interface AiModel {
  id: string;
  cloud: boolean;
  bytes: number | null;
}

export interface AiPreset {
  id: string;
  name: string;
  address: string;
  key_page: string;
  note: string;
}

export interface SetUpAi {
  id: string;
  name: string;
  kind: "ollama" | "open_ai" | "anthropic";
  address: string;
  model: string;
}

/** The AIs that can write Grace's answers. */
export interface Ais {
  chosen: string | null;
  set_up: SetUpAi[];
  presets: AiPreset[];
  /** What Ollama has, or null when it isn't running. */
  ollama: AiModel[] | null;
}

export interface FilledAi {
  address?: string;
  key?: string;
  model?: string;
}

export type GoodAt =
  | "coding"
  | "hard_problems"
  | "long_jobs"
  | "everyday"
  | "quick_jobs"
  | "writing"
  | "images";

/** So many out of a total. */
export interface Of {
  count: number;
  total: number;
}

/** An AI, with its catalog's facts and how its tool did for this person. */
export interface Suggestion {
  facts: {
    id: string;
    name: string;
    provider: string;
    good_at: GoodAt[];
    why: string;
    free: string | null;
    /** US dollars for a million tokens. */
    input: number | null;
    output: number | null;
    context: number;
    ollama: string | null;
    download_gb: number | null;
    source: string;
    last_verified: string;
  };
  /** The facts were read more than 60 days ago. */
  old: boolean;
  needs_gb: number | null;
  /** The memory it needs is Grace's estimate, not its maker's number. */
  estimated: boolean;
  matches: GoodAt[];
  reads_long_text: boolean;
  yours: {
    tool: ToolId;
    name: string;
    sessions: number;
    enough: boolean;
    arrived: Of;
    broke: Of;
    lost: Of;
  } | null;
}

export interface Suggestions {
  /** The job sounded private, so only AIs on this computer count. */
  job: { private: boolean };
  computer: { memory_gb: number | null; graphics: string | null; graphics_gb: number | null };
  picks: Suggestion[];
  too_big: number;
}
