// Every string the UI shows, in one place (spec §11: i18n-ready).
// Voice and wording follow docs/DESIGN.md §4 and §5.

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

export const en = {
  appName: "Grace",
  pageTitle: (screen: string) => `${screen} · Grace`,
  skipToContent: "Skip to content",
  start: {
    unreachable:
      "I can't reach Grace's engine right now. Your data is safe. Try again in a moment.",
    retry: "Try again",
  },
  nav: {
    label: "Grace",
    main: "Main",
    projects: "Projects",
    sessions: "Sessions",
    connections: "Connections",
    theme: {
      system: "Theme: match system",
      light: "Theme: light",
      dark: "Theme: dark",
    },
  },
  onboarding: {
    step: (n: number, total: number) => `Step ${n} of ${total}`,
    steps: 4,
    skip: "Skip setup",
    back: "Back",
  },
  welcome: {
    pageTitle: "Hello",
    title: "Hi, I'm Grace.",
    body: "I keep your AIs on the same page. Setup takes about two minutes.",
    start: "Let's go",
  },
  tools: {
    pageTitle: "Find your tools",
    title: "Let me look for the AI tools you use.",
    subtitle: "I only read files. Nothing on your computer changes.",
    looking: "Looking for your AI tools…",
    foundCount: (found: number, total: number) => `Found ${found} of ${total} tools.`,
    found: "Found",
    notFound: "Not found",
    willRead: "I'll read",
    laterUpdate: "Found. Supported in a later update.",
    toggle: (name: string) => `Read ${name} sessions`,
    sessions: (n: number) => plural(n, "session", "sessions"),
    version: (v: string) => `Version ${v}`,
    continue: "Continue",
    error: "I couldn't look for your tools. Your data is safe. Try again.",
    retry: "Try again",
    saveError: "I couldn't save your choices. Your data is safe. Try again.",
  },
  sessions: {
    title: "Sessions",
    count: (n: number) => plural(n, "session", "sessions"),
    search: "Search sessions",
    searchPlaceholder: "Search by title, prompt or project",
    empty: "No sessions yet. Start a chat in Claude Code and I'll pick it up.",
    noMatch: (q: string) => `No sessions match "${q}".`,
    reading: "Reading your Claude Code sessions…",
    progress: (done: number, total: number) => `${done} of ${total}`,
    refresh: "Check for new sessions",
    untitled: "Untitled session",
    turns: (n: number) => plural(n, "turn", "turns"),
    compactions: (n: number) => plural(n, "compaction", "compactions"),
    loadError: "I couldn't load your sessions. Your data is safe. Try again.",
    scanError: (n: number) =>
      `I couldn't read ${plural(n, "session", "sessions")}. The rest are up to date.`,
    columns: {
      session: "Session",
      project: "Project",
      lastActive: "Last active",
      length: "Length",
    },
    // What a screen reader says for one row, since the column headings are
    // only visual (and hidden on narrow windows).
    rowLabel: (row: {
      title: string;
      lastPrompt: string | null;
      project: string | null;
      lastActive: string;
      length: string;
    }) =>
      [
        row.title,
        row.lastPrompt && `Last prompt: ${row.lastPrompt}`,
        row.project && `Project: ${row.project}`,
        `Last active ${row.lastActive}`,
        row.length,
      ]
        .filter(Boolean)
        .join(". "),
  },
  detail: {
    back: "All sessions",
    contextChanges: "Context changes",
    contextChangesHelp:
      "Moments the AI's context changed: when the session started, compactions, model switches and resumes.",
    events: "What happened",
    turn: (n: number) => `Turn ${n}`,
    line: (n: number) => `line ${n}`,
    more: "Show more",
    source: "Source file",
    models: "Model",
    version: (v: string) => `Claude Code ${v}`,
    started: "Started",
    lastActive: "Last active",
    notFound: "I couldn't find this session. It may have been deleted.",
    boundary: {
      session_start: "Session started",
      compaction: "Context compacted",
      resume: "Continued from an earlier session",
      model_switch: "Model changed",
      handoff: "Handed off",
    },
    compaction: (trigger: string, before?: number, after?: number) =>
      before !== undefined && after !== undefined
        ? `${trigger === "auto" ? "Automatic" : "Manual"}: ${tokens(before)} → ${tokens(after)} tokens`
        : trigger === "auto"
          ? "Automatic"
          : "Manual",
  },
  cube: {
    reached: "Reached",
    cut_short: "Cut short",
    changed: "Changed",
    lost: "Lost",
    not_checked: "Not checked yet",
  },
  rules: {
    pageTitle: "Your rules",
    title: "Which project should I watch?",
    subtitle: "Pick a project, then tick the rules that matter. You can change them any time.",
    noProjects:
      "I haven't seen a project folder yet. Start a chat in Claude Code in your project, then come back.",
    projectMeta: (sessions: number, rules: number) =>
      `${plural(sessions, "session", "sessions")} · ${rules === 0 ? "no rules yet" : plural(rules, "rule", "rules")}`,
    missingFolder: "This folder isn't on this computer any more.",
    alreadySet: (n: number) => `This project already has ${plural(n, "rule", "rules")}.`,
    foundIn: "I found these rules in AGENTS.md and CLAUDE.md. Tick the ones that matter.",
    noneFound: "No rules found yet. Add the ones that matter, in plain words.",
    pin: (id: string) => `Notify me if ${id} is lost`,
    pinShort: "Pin",
    pinned: "Pinned",
    include: (text: string) => `Keep: ${text}`,
    addLabel: "Add a rule in plain words",
    addPlaceholder: "Never touch the migrations folder",
    add: "Add",
    save: "Save rules",
    saveError: "I couldn't save your rules. Your files are safe. Try again.",
    continue: "Continue",
    edit: "Edit",
    editLabel: (id: string) => `Change ${id}`,
    cancel: "Cancel",
    saveEdit: "Save",
  },
  connect: {
    pageTitle: "Connect",
    title: "Let me give Claude Code your rules.",
    subtitle: "Nothing changes on your computer until you say yes, and you can undo it later.",
    showChanges: "Show exact changes",
    newFile: "New file",
    upToDate: "AGENTS.md already has your rules. Nothing to change.",
    connect: "Connect",
    notNow: "Not now",
    done: "Done",
    error: "I couldn't change those files. Nothing was half-written. Try again.",
    applyFile: (file: string) => `Change ${file}`,
  },
  projects: {
    pageTitle: "Projects",
    title: "Projects",
    count: (n: number) => plural(n, "project", "projects"),
    empty: "No projects yet. Start a chat in Claude Code in a project folder and I'll pick it up.",
    open: (name: string) => `Open ${name}`,
  },
  project: {
    rulesHeading: "Rules",
    rulesHelp: "One cube per tool: did each rule reach it after the latest context change?",
    noRules: "No rules yet for this project.",
    checkedIn: (title: string) => `Checked in “${title}”`,
    notChecked:
      "I haven't checked a session for this project yet. Start a chat in Claude Code here and I'll check it.",
    evidence: "Show evidence",
    evidenceLine: (change: string, line: number, request: number | null) =>
      request === null
        ? `${change} at line ${line}. No request sent after it yet.`
        : `${change} at line ${line}. First request after it: line ${request}.`,
    agentsOutdated: "AGENTS.md doesn't have your latest rules yet.",
    claudeImportMissing: "AGENTS.md has your latest rules, but CLAUDE.md doesn't load it yet.",
    review: "Review changes",
    agentsUpToDate: "AGENTS.md has your latest rules.",
    tool: "Claude Code",
    loadError: "I couldn't load this project's rules. Your files are safe. Try again.",
  },
  connections: {
    pageTitle: "Connections",
    title: "Connections",
    subtitle: "Every change I've made to your files. Undo puts a file back exactly as it was.",
    empty: "I haven't changed any of your files.",
    undo: "Undo",
    undoLabel: (summary: string) => `Undo: ${summary}`,
    undone: "Undone",
    undoError: "I couldn't undo that. Your files are safe.",
  },
  mascot: {
    hello: "Grace, a small robot, waving hello",
    thinking: "Grace, thinking, with cubes circling her",
    idle: "Grace, a small robot with white hair and teal accents",
    sleeping: "Grace, resting with her eyes closed",
    press: "Press to say hi",
  },
  time: {
    justNow: "just now",
    minutes: (n: number) => (n === 1 ? "1 minute ago" : `${n} minutes ago`),
    hours: (n: number) => (n === 1 ? "1 hour ago" : `${n} hours ago`),
    yesterday: "yesterday",
    days: (n: number) => `${n} days ago`,
    months: (n: number) => (n === 1 ? "1 month ago" : `${n} months ago`),
  },
} as const;

function tokens(n: number): string {
  return n >= 1000 ? `${Math.round(n / 1000)}k` : String(n);
}

export const t = en;
