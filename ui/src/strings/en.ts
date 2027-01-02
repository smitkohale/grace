// Every string the UI shows, in one place (spec §11: i18n-ready).
// Voice and wording follow docs/DESIGN.md §4 and §5.

import type {
  BoundaryKind,
  Count,
  FoundKind,
  GoodAt,
  Got,
  HandoffApp,
  NoteArrived,
  Of,
  ToolId,
  VerdictKind,
} from "../lib/api";
import type { Spot } from "../lib/scoreboard";

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;
const list = (words: string[], last: string) =>
  words.length < 2
    ? words.join("")
    : `${words.slice(0, -1).join(", ")} ${last} ${words[words.length - 1]}`;
/** "R1", "R1 and R2", "R1, R2 and R3". */
const and = (words: string[]) => list(words, "and");
/** For a page with nothing on it yet: where to start a chat, if Grace reads any AI at all. */
const startIn = (tools: string[], sentence: (tools: string) => string) =>
  tools.length > 0
    ? sentence(list(tools, "or"))
    : "I'm not reading any AI's chats yet. You can turn that on in Settings.";
/** About how much of a rule's own words names it. `cut` in keep.rs does the same. */
const NAME_CHARS = 40;
const cut = (text: string) => {
  const chars = [...text.trim().replace(/\.$/, "")];
  if (chars.length <= NAME_CHARS) return chars.join("");
  // At the last whole word, unless there's hardly one.
  const space = chars.lastIndexOf(" ", NAME_CHARS);
  const end = space > NAME_CHARS / 2 ? space : NAME_CHARS;
  return `${chars
    .slice(0, end)
    .join("")
    .replace(/[\s,;:]+$/, "")}…`;
};
/** A rule by its own words first (DESIGN §4): “Use pnpm, never npm” (R1). */
const ruleName = (id: string, text: string) => `“${cut(text)}” (${id})`;
/** One rule by its words, a few by their IDs, and more by how many there are. */
const whichRules = (rules: { rule_id: string; rule_text: string }[]) => {
  const [first] = rules;
  if (rules.length === 1 && first) return ruleName(first.rule_id, first.rule_text);
  return rules.length > 3 ? `${rules.length} rules` : and(rules.map((rule) => rule.rule_id));
};
/** Files a check watches, such as `src/**`, for people who don't write patterns. */
const filesIn = (glob: string) => {
  const folder = glob.replace(/\/(\*\*)?$/, "");
  if (/[*?[\]{}]/.test(folder)) return `files in “${glob}” (using a pattern)`;
  return folder === glob ? `“${glob}”` : `files in the ${folder} folder and everything in it`;
};
/** Rules and decisions by their IDs, as long as that says more than how many there are. */
const named = (ids: string[]) =>
  ids.length > 5 ? `${ids.length} of your rules and decisions` : and(ids);
/** What a place in an AI's session is: Antigravity counts steps, the others lines. */
const placeOf = (tool?: ToolId) => (tool === "antigravity" ? "step" : "line");
/** The same by the session's file (evidence.rs, place_in). */
const placeIn = (file: string) => (/\.db$|^transcript_full\.jsonl$/.test(file) ? "step" : "line");

export const en = {
  appName: "Grace",
  toolNames: {
    claude_code: "Claude Code",
    codex: "Codex",
    antigravity: "Antigravity",
    ollama: "Ollama",
    cursor: "Cursor",
    chatgpt: "ChatGPT",
    claude: "Claude",
    gemini: "Gemini",
  } satisfies Record<ToolId, string>,
  pageTitle: (screen: string) => `${screen} · Grace`,
  skipToContent: "Skip to content",
  /** Once on each page that counts them. Never turned into words: that would be a guess. */
  token: "A token is a piece of a word.",
  start: {
    unreachable:
      "I can't reach Grace's engine right now. Your data is safe. Try again in a moment.",
    retry: "Try again",
  },
  nav: {
    label: "Grace",
    main: "Main",
    home: "Home",
    projects: "Projects",
    problems: "Problems",
    sessions: "Chats",
    suggest: "Suggest an AI",
    connections: "Settings",
    ask: "Ask Grace",
    about: "About Grace",
    theme: {
      system: "Theme: match system",
      light: "Theme: light",
      dark: "Theme: dark",
    },
  },
  trayNote: {
    closing: "Closing this window doesn't stop me: I keep watching from the tray.",
    windows: "To open me again, click ^ next to the clock, then my icon.",
    mac: "To open me again, click my icon in the menu bar at the top of the screen.",
    linux: "To open me again, click my icon in the system tray, then Open Grace.",
    dismiss: "Got it",
  },
  onboarding: {
    optional: "One last thing, if you like",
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
    toggle: (name: string) => `Read ${name} chats`,
    sessions: (n: number) => plural(n, "chat", "chats"),
    version: (v: string) => `Version ${v}`,
    continue: "Continue",
    error: "I couldn't look for your tools. Your data is safe. Try again.",
    retry: "Try again",
    saveError: "I couldn't save your choices. Your data is safe. Try again.",
  },
  home: {
    pageTitle: "Home",
    title: "Where you left off",
    allReached: "All rules reached your AIs today.",
    needsALook: (n: number) => `${plural(n, "thing needs", "things need")} a look.`,
    nothingToday: "Nothing needs a look today.",
    look: {
      label: "What needs a look",
      broken: (rule: string, text: string, project: string) =>
        `${ruleName(rule, text)} was broken in ${project}.`,
      lost: (
        rules: { rule_id: string; rule_text: string }[],
        change: BoundaryKind,
        project: string,
      ) => {
        if (change === "session_start")
          return `${whichRules(rules)} didn't reach the AI in ${project} when the chat started.`;
        const when = {
          compaction: "the chat was summarised",
          resume: "the chat resumed",
          model_switch: "the chat switched model",
          instructions_changed: "the chat got new rules",
          handoff: "you moved to another chat",
        }[change];
        return `${whichRules(rules)} ${rules.length === 1 ? "was" : "were"} lost in ${project} when ${when}.`;
      },
      handoff: (rules: { rule_id: string; rule_text: string }[], tool: string, project: string) =>
        `${whichRules(rules)} ${rules.length === 1 ? "was" : "were"} lost in ${project} when you moved to ${tool}.`,
    },
    loadError: "I couldn't load where you left off. Your data is safe. Try again in a moment.",
    empty: (tools: string[]) =>
      startIn(
        tools,
        (one) => `No chats in the last 30 days. Start one in ${one} and I'll pick it up.`,
      ),
    lastSession: (parts: string[]) => parts.join(" · "),
    turns: (n: number) => plural(n, "message", "messages"),
    started: (when: string) => `started ${when}`,
    youAsked: "You asked",
    quote: (text: string) => `“${text}”`,
    filesChanged: "Files changed",
    more: (n: number) => `and ${n} more`,
    openTasks: "Open tasks",
    inProgress: "In progress",
    yourTasks: "Your tasks",
    problems: "Problems",
    uncommitted: (n: number) =>
      `${plural(n, "changed file isn't", "changed files aren't")} saved in git yet.`,
    nextStep: "Next step",
    step: {
      problem: (rule: string, text: string) => `Look at why ${ruleName(rule, text)} broke.`,
      task: (text: string) => `Carry on with “${text}”.`,
      uncommitted: (n: number) =>
        n === 1
          ? "Check the changed file, then save it in git (commit)."
          : `Check the ${n} changed files, then save them in git (commit).`,
      lastAsked: (text: string) => `Pick up from what you last asked: “${text}”`,
      openSession: "Open the last chat to see where it stopped.",
    },
    seeWhy: (rule: string) => `See why ${rule} broke`,
    openSession: "Open the chat",
    openProject: "Open project",
    openProjectLabel: (name: string) => `Open project ${name}`,
  },
  // After a scan that failed, on every page that starts one.
  scan: {
    unfinished:
      "I couldn't finish checking your chats, so what you see here may be out of date. Your data is safe.",
    unread: (tools: string[]) =>
      `I couldn't read all of ${tools.map((tool) => `${tool}'s`).join(" and ")} chats, so what you see here may be out of date. Your data is safe.`,
    details: "Show details",
    retry: "Try again",
  },
  sessions: {
    title: "Chats",
    count: (n: number) => plural(n, "chat", "chats"),
    search: "Search chats",
    searchPlaceholder: "Search by title, what you asked, or project",
    empty: (tools: string[]) =>
      startIn(tools, (one) => `No chats yet. Start one in ${one} and I'll pick it up.`),
    noMatch: (q: string) => `No chats match "${q}".`,
    reading: "Reading your chats…",
    progress: (done: number, total: number) => `${done} of ${total}`,
    refresh: "Check for new chats",
    untitled: "Untitled chat",
    turns: (n: number) => plural(n, "message", "messages"),
    compactions: (n: number) => (n === 1 ? "summarised once" : `summarised ${n} times`),
    loadError: "I couldn't load your chats. Your data is safe. Try again.",
    scanError: (n: number) =>
      `I couldn't read ${plural(n, "chat", "chats")}. The rest are up to date.`,
    columns: {
      session: "Chat",
      project: "Project and AI",
      lastActive: "Last active",
      length: "Length",
    },
    // What a screen reader says for one row, since the column headings are
    // only visual (and hidden on narrow windows).
    rowLabel: (row: {
      title: string;
      lastPrompt: string | null;
      project: string | null;
      tool: string;
      lastActive: string;
      length: string;
    }) =>
      [
        row.title,
        row.lastPrompt && `You last asked: ${row.lastPrompt}`,
        row.project && `Project: ${row.project}`,
        row.tool,
        `Last active ${row.lastActive}`,
        row.length,
      ]
        .filter(Boolean)
        .join(". "),
  },
  detail: {
    back: "All chats",
    contextChanges: "When the chat changed",
    contextChangesHelp:
      "When it started, was summarised, resumed, switched model or got new rules, and when you moved here from another chat. A rule can get lost at each of these.",
    events: "What happened",
    turnHelp: "A message here is one of yours, with the AI's work on it.",
    turn: (n: number) => `Message ${n}`,
    line: (n: number, tool?: ToolId) => `${placeOf(tool)} ${n}`,
    more: "Show more",
    source: "Source file",
    models: "Model",
    version: (tool: string, v: string) => `${tool} ${v}`,
    seeHandoff: "See what arrived",
    started: "Started",
    lastActive: "Last active",
    notFound: "I couldn't find this chat. It may have been deleted.",
    fromLine: (line: number, tool?: ToolId) => `Starting at ${placeOf(tool)} ${line}.`,
    fromStart: "Show from the start",
    boundary: {
      session_start: "Chat started",
      compaction: "Chat summarised",
      resume: "Resumed from an earlier chat",
      model_switch: "Switched model",
      instructions_changed: "Got new rules",
      handoff: "Moved here from another chat",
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
    not_on_record: "Couldn't tell",
  },
  rules: {
    pageTitle: "Your rules",
    title: "Which project should I watch?",
    subtitle: "Pick a project, then tick the rules that matter. You can change them any time.",
    noProjects: (tools: string[]) =>
      tools.length > 0
        ? `I haven't seen a project folder yet. Start a chat in ${list(tools, "or")} in your project, then come back.`
        : "I'm not reading any AI's chats, so I don't know your projects yet. Go back and turn one on.",
    projectMeta: (sessions: number, rules: number) =>
      `${plural(sessions, "chat", "chats")} · ${rules === 0 ? "no rules yet" : plural(rules, "rule", "rules")}`,
    missingFolder: "This folder isn't on this computer any more.",
    alreadySet: (n: number) => `This project already has ${plural(n, "rule", "rules")}.`,
    foundIn:
      "I found these rules in your AIs' instructions files (AGENTS.md and CLAUDE.md). Tick the ones that matter.",
    noneFound: "No rules found yet. Add the ones that matter, in plain words.",
    /** Starts with the word beside the switch (WCAG 2.5.3). */
    pin: (rule: string) => `Important: tell me when ${rule} gets lost`,
    pinShort: "Important",
    pinHelp:
      "Mark a rule Important, and I tell you when it gets lost. It also goes first where there isn't room for all your rules, such as in a Quick check.",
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
    pageTitle: "Give your AIs your rules",
    title: "Give your AIs your rules",
    subtitle: "Nothing changes on your computer until you say yes, and you can undo it later.",
    showChanges: "Show exact changes",
    newFile: "New file",
    upToDate: "Your AIs' instructions file (AGENTS.md) already has your rules. Nothing to change.",
    connect: "Add my rules",
    notNow: "Not now",
    done: "Done",
    error: "I couldn't change those files. Nothing was half-written. Try again.",
    applyFile: (file: string) => `Change ${file}`,
  },
  projects: {
    pageTitle: "Projects",
    title: "Projects",
    count: (n: number) => plural(n, "project", "projects"),
    empty: (tools: string[]) =>
      startIn(
        tools,
        (one) => `No projects yet. Start a chat in ${one} in a project folder and I'll pick it up.`,
      ),
    open: (name: string) => `Open ${name}`,
  },
  project: {
    tabs: "Project",
    tab: { overview: "Overview", rules: "Rules", tasks: "Tasks", "safe-stop": "Save points" },
    pageTitle: (name: string, tab: string) => `${name}: ${tab}`,
    rulesHeading: "Rules",
    rulesHelp:
      "Did each rule reach the AI? The cube beside it shows that for the latest chat here, when the chat started or last changed. Each AI you use here has its own cube.",
    reachedHelp: "Reached means the AI got the rule. It doesn't show whether it followed it.",
    noRules: "No rules yet for this project.",
    /** `tool` when several AIs were checked. */
    checkedIn: (title: string, tool: string | null) =>
      tool ? `Checked ${tool} in “${title}”` : `Checked in “${title}”`,
    notChecked: (tools: string[]) =>
      startIn(
        tools,
        (one) =>
          `I haven't checked a chat for this project yet. Start one in ${one} here and I'll check it.`,
      ),
    evidence: "Show evidence",
    /** Codex keeps no copy of what it asks its model, so its first answer is the proof.
     * Antigravity keeps its last request only. */
    evidenceLine: (change: string, line: number, tool: ToolId, proof: number) =>
      tool === "antigravity"
        ? `${change} at step ${line}. I looked at step ${proof}.`
        : `${change} at line ${line}. First ${tool === "codex" ? "answer" : "request"} after it: line ${proof}.`,
    agentsOutdated: "Your AIs' instructions file (AGENTS.md) doesn't have your latest rules yet.",
    claudeImportMissing:
      "Claude Code's instructions file (CLAUDE.md) doesn't point to your rules yet.",
    review: "Review changes",
    agentsUpToDate: "Your AIs' instructions file (AGENTS.md) has your latest rules.",
    loadError: "I couldn't load this project's rules. Your files are safe. Try again.",
  },
  overview: {
    heading: "The last 7 days",
    help: "Chats and when they changed, moves to another AI, problems, decisions and tasks, newest first.",
    empty: "Nothing happened here in the last 7 days.",
    loadError: "I couldn't load this project's last 7 days. Your data is safe. Try again.",
    session: (title: string, tool: string) => `Worked on “${title}” in ${tool}`,
    filesChanged: (n: number) => `${plural(n, "file", "files")} changed`,
    /** `what` is what arrived, once the other AI has answered. */
    handoff: (tool: string, what: string | null) =>
      what === null ? `Moved to ${tool}. It hasn't answered yet.` : `Moved to ${tool} with ${what}`,
    problem: (rule: string, text: string) => `${rule} was broken: “${text}”`,
    decision: (id: string, text: string) => `Decided: ${text} (${id})`,
    taskAdded: (text: string) => `You added the task “${text}”`,
    taskDone: (text: string) => `Finished “${text}”`,
    yourTaskDone: (text: string) => `You finished “${text}”`,
  },
  brief: {
    label: "Tell new chats where you left off",
    help: (tools: string[]) =>
      `When you start or resume a ${list(tools, "or")} chat in this project, it gets a short note: what you last asked, what's left to do, the files changed and any open problems. ${and(tools)} ${tools.length === 1 ? "sends the note to its" : "send the note to their"} AI along with your chat.`,
    now: "What the note says now",
    on: "Done. The next chat in this project starts with the note.",
    off: "Done. New chats here start without the note.",
    problem: (why: string) => `It's on, but when I tried it, the note didn't get through. ${why}`,
    loadError: "I couldn't check whether new chats get the note. Your files are safe. Try again.",
  },
  tasks: {
    yours: "Your tasks",
    yoursHelp: "Kept on this computer, not in the project.",
    addLabel: "Add a task",
    addPlaceholder: "What's left to do?",
    add: "Add",
    remove: (text: string) => `Delete “${text}”`,
    deleted: (text: string) => `Deleted “${text}”.`,
    undo: "Undo",
    agents: "From your chats",
    agentsHelp: "Each chat's task list, as the AI last left it.",
    noLists: "No task lists yet. When an AI keeps one while it works, you'll see it here.",
    status: { in_progress: "In progress", pending: "To do", completed: "Done" },
    finished: (n: number) => `${n} done`,
    loadError: "I couldn't load this project's tasks. Your data is safe. Try again.",
    saveError: "I couldn't save that. Your tasks are as they were. Try again.",
  },
  /** What doesn't work with Antigravity yet, where someone would look for it. */
  notInAntigravity: {
    rules:
      "Antigravity: I read its chats, but not what it writes down for itself, and I can't ask it a Quick check.",
    note: "Antigravity: new chats there don't get the note from this switch.",
    safeStop:
      "I can't make save points by myself in Antigravity yet, and it won't hear from me that you went back. Make a save point here before you start it.",
    quick: "I can't ask Antigravity yet.",
  },
  safeStop: {
    loadError: "I couldn't check your save points here. Your files are safe. Try again.",
    look: (tool: string | null, project: string) =>
      `In ${project}, ${tool ?? "an AI"} asks you to step in.`,
    means: "A save point is a copy of your files that you can go back to.",
    // The switch.
    label: "Keep a way back",
    name: "Keep a way back, with save points",
    help: "I make a save point when a chat starts, and before an AI runs a risky command, such as deleting files. If something goes wrong, you can go back. Save points stay on this computer, in the project's .git folder. Only `git push --mirror` would send them along.",
    on: "Done. I made the first save point.",
    off: "Done. The save points that are there stay.",
    problem: (why: string) => `It's on, but I couldn't make the first save point. ${why}`,
    cant: "I can't make save points in this folder",
    // What's left to do before an AI runs its hooks.
    hooks: {
      label: "Left to do for save points",
      waiting: "Press Trust in Codex, so I can make save points there",
      waitingMeans:
        "Until then, I make none when Codex works here. Once is enough for all projects, and there are three entries.",
      switchedOff: "Save points are switched off in Codex",
      switchedOffMeans: "So I make none when Codex works here.",
      press: "Press Trust beside each of these:",
      switchOn: "Switch each of these on:",
      /** What Codex calls them on that page (safe_stop/settings.rs). */
      entries: [
        "Saving your files with Grace",
        "Saving your files with Grace before a risky command",
        "Asking Grace whether you went back",
      ],
      missing: (tool: string) => `I can't make save points in ${tool} yet`,
      add: (tool: string) => `Add save points to ${tool}`,
      done: "I make save points in Codex now, in every new chat.",
    },
    // What needs the person.
    cutOff: {
      title: "Going back stopped partway",
      body: "Some files may be missing from the project. Nothing is lost: I still have them.",
      noCheckpoint:
        "Some files may be missing from the project. I can't find the save point with them, but I kept them here:",
      bring: "Bring them back",
      folders: "Where they are",
      fine: "Nothing is missing",
      stays: "Some of these files aren't in any save point, so I keep them.",
      error: "I couldn't check that. Your files are as they were. Try again.",
    },
    asked: {
      title: (tool: string | null) => `${tool ?? "An AI"} asks you to step in`,
      says: (tool: string | null, text: string) => `${tool ?? "The AI"} says: “${text}”`,
      silent: "It didn't say why.",
      kept: "I kept the files as they were when it asked. It can't go back by itself: that's up to you.",
      look: "Look at the save point from before",
      /** It works in a worktree, which has save points of its own. */
      elsewhere: "It works in another copy of this project, so the save points below don't help:",
      notFromHere: "I can't take that copy back from here yet.",
      none: "There's no save point from before it asked.",
      dismiss: "I don't need it",
      error: "I couldn't save that. Your files are safe. Try again.",
    },
    missed: {
      title: (n: number) =>
        n === 1
          ? "Once in the last 7 days, I made no save point"
          : `${n} times in the last 7 days, I made no save point`,
      body: "The AI went on without one. You can't go back to just before that.",
      next: "If your files are fine now, make a save point below.",
      when: "When and why",
      command: (tool: string) => `Before a command in ${tool}`,
      session: (tool: string) => `At the start of a ${tool} chat`,
      anAi: "an AI",
    },
    // The list.
    heading: "Your save points",
    make: "Make a save point now",
    made: "Done. Your files are kept as they are now.",
    same: "Your files haven't changed since the newest save point, so that one has them.",
    makeError: "I couldn't make a save point. Your files are safe. Try again.",
    empty: "No save points yet.",
    emptyOff: "No save points yet. Turn on the switch above, or make one now.",
    reason: {
      session_start: "A chat started",
      risky_command: "Before a risky command",
      before_restore: "Before you went back",
      // Both are kept as one reason, so she can't say which it was.
      asked: "You made it, or an AI asked you to step in",
    },
    branch: (name: string) => `on ${name}`,
    see: "See what would change",
    seeFrom: (when: string, why: string) => `See what would change: ${why}, ${when}`,
    showAll: (n: number) => `Show all ${n}`,
    limits:
      "I keep the newest 50 and everything from the last 7 days. What undoes going back stays for 30 days. They're on this computer, in the project's own git folder.",
    // What a save point leaves out.
    leavesOut: {
      heading: "What a save point leaves out",
      intro: "I can't bring these back, and going back doesn't touch them:",
      items: [
        "Files that git ignores, such as files your project makes by itself",
        "Passwords and keys: .env files, private keys and logins",
        "Files over 100 MB",
        "Other git projects inside this one",
        "Anything outside this project: databases, other folders, what was sent online",
        "What changed between two save points",
      ],
      also: "A save point isn't a backup. If the project's folder is deleted, its save points go with it.",
    },
    // Going back.
    back: {
      pageTitle: (project: string) => `Go back: ${project}`,
      title: "Go back to this save point?",
      undoTitle: "Undo going back?",
      from: (when: string, why: string) => `${why}, ${when}`,
      summary: (n: number) => (n === 1 ? "1 file would change." : `${n} files would change.`),
      onlyStaged: "No file would change, only git's list of changes ready to save.",
      nothing: "Your files are already as they were then, so there's nothing to go back to.",
      groups: {
        changes: (n: number) =>
          n === 1 ? "1 file goes back to how it was" : `${n} files go back to how they were`,
        appears: (n: number) => `${plural(n, "file comes", "files come")} back`,
        goes: (n: number) =>
          `${plural(n, "file goes", "files go")} away, because ${n === 1 ? "it wasn't" : "they weren't"} there then`,
      },
      staged: (n: number) =>
        `Git's list of changes ready to save goes back too, for ${plural(n, "file", "files")}.`,
      filesOnly:
        "Git's list of changes ready to save stays as it is, because this save point was made while git was joining two versions.",
      commits: (n: number) =>
        n === 0
          ? "Git is at another point now than it was then. Your commits stay."
          : `${plural(n, "commit", "commits")} made since then ${n === 1 ? "stays" : "stay"}.`,
      leftAlone: (n: number) =>
        `${plural(n, "thing stays", "things stay")} as ${n === 1 ? "it is" : "they are"}, because save points leave ${n === 1 ? "it" : "them"} out`,
      why: {
        credentials: "can hold passwords or keys",
        other_repository: "a git project of its own",
        too_big: "over 100 MB",
        unreadable: "I couldn't read it",
        name: "a name I can't store",
        link: "a link",
        ignored: "git ignores it",
        graces: "your rules or settings",
      },
      stopFirst: "Stop the AI in this project first, so that it doesn't change files meanwhile.",
      safe: "I keep your files as they are now, so you can undo this for 30 days.",
      go: "Go back",
      goUndo: "Undo going back",
      cancel: "Not now",
      changed:
        "Your files changed since you looked, so I changed nothing. This is what would change now.",
      loadError: "I couldn't work out what would change. Your files are as they were. Try again.",
      error: "I couldn't go back. Your files are as they were. Try again.",
      retry: "Try again",
      toList: "To your save points",
      done: "Done. Your files are as they were then.",
      undone: "Undone. Your files are as they were before you went back.",
      undo: "Undo",
      undoHelp: "You'll see what changes first.",
      told: "The AI hears about it with your next message.",
      toldUndo: "If the AI already heard that you went back, it hears about this too.",
      notTold: (why: string) => `Tell the AI yourself that you went back. ${why}`,
      kept: "I couldn't be sure that the undo has every file just so, so I also kept the originals in:",
      failed: "Going back stopped partway. I still have the files:",
    },
    agents: {
      title: "Your AIs' instructions file (AGENTS.md) doesn't have your latest rules any more",
      body: "Going back changed it too. I can write them again. This is what I'd change:",
      write: "Write them again",
      done: "Done. Your AIs get your latest rules again.",
      error: "I couldn't write them. Your files are as they were. Try again.",
    },
  },
  // The AIs whose chats Grace reads, and asking for one more.
  readers: {
    heading: "What I read",
    help: "The files where your AIs keep your chats. I never change them, and nothing leaves this computer. Turn one off and I keep what I've already read.",
    compressed: (n: number) =>
      n === 1
        ? "1 older chat is compressed, so I can't read it yet."
        : `${n} older chats are compressed, so I can't read them yet.`,
    offer: (tool: string) => `I found ${tool} on this computer. Shall I read its chats too?`,
    needed: (tool: string) =>
      `I'm not reading ${tool}'s chats, so I can't check what arrives. Shall I?`,
    promise: "I only read these files, and nothing leaves this computer:",
    yes: "Read its chats",
    notNow: "Not now",
    error: "I couldn't save that. Your data is safe. Try again.",
  },
  asking: {
    heading: "AIs that can look things up in Grace",
    help: "While you work, an AI can look up your rules and where you left off, and save a decision, a task or a rule it broke. It can't change or remove anything.",
    label: (tool: string) => `Let ${tool} look things up in Grace`,
    from: "Starts with your next chat.",
    on: (tool: string) => `${tool} can look things up in Grace from your next chat on.`,
    off: (tool: string) =>
      `${tool} can't look things up in Grace any more, from your next chat on.`,
    error: "I couldn't check which AIs can look things up in Grace. Your data is safe.",
  },
  // Carrying on in another AI (DESIGN §5: "Continue in…").
  suggest: {
    title: "Suggest an AI",
    subtitle:
      "Tell me the job, and I'll show which AIs suit it. I don't ask an AI for this, and nothing leaves this computer.",
    job: "What do you want to do?",
    placeholder: "Fix a bug in my shop's website",
    free: "Free only",
    local: "Runs on my computer",
    go: "Suggest",
    error: "I couldn't look that up. Your data is safe. Try again.",
    results: "Suggestions",
    count: (n: number) => plural(n, "suggestion", "suggestions"),
    order: "Best match first. Among equals, the AIs you already use come first, then cheaper ones.",
    none: "I know no AI that fits all of that.",
    turnOff: "Turn a switch off to see more.",
    private:
      "That sounded private, so I only looked at AIs that run on this computer. To see the others, describe the job without saying so.",
    here: "Runs on your computer, with Ollama",
    why: "Why",
    suits: "Good at",
    goodAt: {
      coding: "coding",
      hard_problems: "hard problems",
      long_jobs: "long jobs",
      everyday: "everyday work",
      quick_jobs: "quick jobs",
      writing: "writing",
      images: "pictures",
    } satisfies Record<GoodAt, string>,
    longText: "long texts",
    freeUse: "Free",
    price: "Price",
    dollars: (input: number, output: number) =>
      `$${input.toFixed(2)} to read and $${output.toFixed(2)} to write a million tokens, with an API key`,
    reads: "Reads at once",
    tokens: (n: number) => `up to ${n.toLocaleString("en")} tokens`,
    needs: "Needs",
    memory: (gb: number, estimated: boolean) =>
      `${gb} GB of memory${estimated ? " (my estimate)" : ""}`,
    download: "Download",
    gb: (gb: number) => `${gb} GB`,
    yours: "From your projects",
    notEnough: "Not enough yet",
    period: (tool: string) => `${tool}, the last 90 days`,
    of: ({ count, total }: { count: number; total: number }) => `${count} of ${total}`,
    arrived: "Rules that arrived",
    noneChecked: "none checked yet",
    broke: "Chats with a broken rule",
    lost: "Moves that lost a rule",
    noHandoffs: "no moves yet",
    checked: (day: string) => `Last checked ${day}.`,
    old: "That's more than 60 days ago, so look at the page before you rely on it.",
    tooBig: (n: number, memory: number | null) =>
      memory === null
        ? "I couldn't see how much memory this computer has, so I left out the AIs that run on it."
        : `${plural(n, "AI needs", "AIs need")} more memory than the ${Math.ceil(memory)} GB this computer has, so I left ${n === 1 ? "it" : "them"} out.`,
  },
  // How the AIs kept the rules (DESIGN §3, Scoreboard). Counts with their
  // totals, never a bare percentage, and nobody is called the winner.
  scoreboard: {
    title: "Scoreboard",
    subtitle:
      "How your AIs kept your rules, counted from your own chats. I don't ask an AI for this, and nothing leaves this computer.",
    fromSuggest: "See how your AIs have kept your rules",
    fromYours: "See the chats behind this",
    period: "Period",
    lastDays: (days: number) => (days === 365 ? "The last year" : `The last ${days} days`),
    project: "Project",
    everyProject: "All projects",
    thisOne: "This project",
    order: (ais: number) =>
      ais === 1
        ? "One AI so far."
        : `${ais} AIs, the one you used most first. This isn't a ranking.`,
    empty: (days: number, inProject: boolean) =>
      `No chats ${inProject ? "in this project " : ""}in the last ${days === 365 ? "year" : `${days} days`}.${days === 365 ? " Once there are some, I'll count here." : " Pick a longer period to look further back."}`,
    gone: "I couldn't find that project. Pick another one.",
    loadError: "I couldn't count that. Your data is safe. Try again in a moment.",
    noRules: {
      text: "There are no rules here yet, so there's little to count. Once a project has some, I check that they reach your AIs.",
    },
    noChecks: {
      text: "No check was watching these chats, so I couldn't see a rule break by myself. You can give a rule a check on the Rules tab, under Advanced.",
    },
    pickProject: "Pick a project",
    openRules: "Open its rules",
    sessions: (n: number) => plural(n, "chat", "chats"),
    model: (name: string) => (name === "unknown" ? "Unknown model" : name),
    version: (name: string) => (name === "unknown" ? "Unknown version" : `Version ${name}`),
    models: (n: number) => `By model and version (${plural(n, "model", "models")})`,
    versions: (n: number) => `By version (${n})`,
    of: ({ count, total }: Of) => `${count} of ${total}`,
    notEnough: "Not enough yet",
    see: (n: number) => `See the ${plural(n, "chat", "chats")}`,
    seeHandoffs: (n: number) => `See the ${plural(n, "move", "moves")}`,
    more: (next: number, left: number) =>
      next === left ? `Show the last ${next}` : `Show ${next} more of ${left}`,
    arrived: {
      label: "Rules that arrived",
      fair: ({ count, total }: Of) => `Every rule arrived in ${count} of ${total} chats.`,
      takes: (least: number, now: number) =>
        `It takes ${least} chats where I checked the rules. So far: ${now}.`,
      compared: "Chats where every rule arrived",
      better: (ai: string) => `Every rule arrived more often with ${ai}.`,
      spot: ({ rules, checked }: Spot) =>
        rules.length > 0
          ? `${and(rules)} didn't arrive as written`
          : checked === 1
            ? "The rule arrived"
            : `All ${checked ?? 0} rules arrived`,
    },
    broke: {
      label: "Chats with a broken rule",
      fair: ({ count, total }: Of) =>
        `Where a check was watching, it caught one in ${count} of ${total}.`,
      takes: (least: number, now: number) =>
        `It takes ${least} chats with a check watching. So far: ${now}.`,
      compared: "Chats where a check caught a broken rule",
      better: (ai: string) => `Checks caught a broken rule less often with ${ai}.`,
      spot: ({ rules, found_by, fair }: Spot) => {
        if (rules.length === 0)
          return fair ? "No broken rule" : "No broken rule found, but no check was watching";
        const how = {
          check: "a check caught it",
          flag: "you flagged it",
          report: "the AI said so",
        };
        return `${and(rules)} broke${found_by ? `: ${how[found_by]}` : ""}`;
      },
    },
    lost: {
      label: "Moves that lost a rule",
      fair: ({ count, total }: Of) =>
        `Of those that had rules to bring, ${count} of ${total} lost one.`,
      takes: (least: number, now: number) =>
        `It takes ${least} moves with rules to bring. So far: ${now}.`,
      compared: "Moves that lost a rule",
      better: (ai: string) => `Moves lost a rule less often with ${ai}.`,
      spot: ({ rules, fair }: Spot) =>
        rules.length > 0
          ? `${and(rules)} got lost`
          : fair
            ? "Every rule came along"
            : "There was no rule to bring",
    },
    where: (at: {
      project: string | null;
      file: string;
      line: number | null;
      /** Antigravity's chats have steps where the others have lines. */
      inSteps?: boolean;
      turn: number | null;
    }) =>
      [
        at.project,
        at.file,
        at.line !== null && `${at.inSteps ? "step" : "line"} ${at.line}`,
        at.turn && `message ${at.turn}`,
      ]
        .filter(Boolean)
        .join(" · "),
    sessionGone: "The chat isn't on this computer any more.",
    sideBySide: "Side by side",
    nothingToCompare: (least: number) =>
      `Not enough yet. It takes two AIs with at least ${least} chats or moves each that I can weigh.`,
    comparedParts: (n: number) => `Models and versions (${n})`,
    noDifference: "No clear difference.",
    pair: (what: string, first: string, second: string) => `${what}: ${first}, ${second}.`,
    chance: "It could be chance.",
    luck: (luck: number) =>
      `If both were equally good, luck alone would give a difference this big ${luck < 0.01 ? "less than once" : `about ${plural(Math.round(luck * 100), "time", "times")}`} in 100.`,
    how: "How this is counted",
    method: (least: number) => [
      "I count from your own chats. No AI takes part.",
      "A move is when you carried on in another AI, with my note.",
      `With fewer than ${least} chats or moves to weigh, I say “Not enough yet”.`,
      "Rules arrive or get lost together, so when I compare AIs, a chat counts as one try, however many rules it had.",
      "An AI can't be caught breaking a rule where no check was watching. So only chats with a check watching count there, and only what the check caught.",
      "When two AIs differ, I work out how often luck alone would do that. I point to a difference only when luck is an unlikely reason. The more pairs I compare, the stricter I get, so the risk of even one wrong claim stays under 5 in 100.",
      "When the records don't say which model or version did something, it's under “unknown”.",
      "A chat that two models worked in counts for both, so the parts can add up to more than the whole.",
      "Your AIs may have had different work and different rules. This describes your chats, not the AIs in general.",
    ],
  },
  ais: {
    heading: "Who writes my answers",
    help: "Ask Grace works without an AI: I show what I find. With one, I put it into words. Before a question leaves this computer, I show you exactly what goes out.",
    none: "No AI writes my answers now. You see what I find.",
    addOllama: "Use one on this computer",
    addKey: "Use a key from an AI company (API key)",
    answering: "Answers now",
    use: "Use this one",
    stopUsing: "Stop using it",
    change: "Change",
    changeName: (name: string) => `Change ${name}`,
    remove: "Remove",
    removeName: (name: string) => `Remove ${name}`,
    removeSure: (name: string) => `Remove ${name}, and its key from this computer?`,
    removeOllama: "Stop using Ollama? Ollama itself and its models stay.",
    removeYes: "Remove it",
    keep: "Keep it",
    notNow: "Not now",
    which: "Which company",
    other: "Another company (I need its web address)",
    address: "Its web address for apps that work like OpenAI's",
    key: "Key from the company (API key)",
    keyIfNeeded: "Key from the company (API key), if it needs one",
    keyMeans:
      "A code from the company's developer site. It isn't the same as a ChatGPT or Claude subscription.",
    keepKey: "Leave empty to keep the saved one",
    keyKept:
      "I keep the key in this computer's own keychain, never in a file, and send it only to this AI.",
    getKey: "Get one at",
    copy: "Copy",
    copied: "Copied",
    check: "Check it",
    works: "That works.",
    model: "Model",
    pickModel: "Pick a model",
    cloudModel: " (cloud)",
    /** Beside a list with one of those in it. */
    cloudMeans: "(cloud): runs on the company's computers, not yours.",
    save: "Save and use it",
    noOllama:
      "Ollama isn't running. It's a free app that runs AIs on your computer. Install and open it, then look again.",
    noModels: "Ollama has no models yet. Get one in the Ollama app, then look again.",
    lookAgain: "Look again",
    error: "I couldn't do that. Nothing was changed. Try again.",
    loadError: "I couldn't check your AIs. Your data is safe. Try again.",
  },
  brain: {
    pageTitle: "Choose who writes my answers",
    title: "Want me to answer questions?",
    subtitle:
      "You can ask me about your work on every screen. This is optional, and you can change it later in Settings.",
    pick: "Choose who writes my answers",
    options: {
      none: { name: "No AI", help: "I show you what I find. Nothing leaves this computer." },
      ollama: { name: "On this computer (Ollama)", help: "Free and private, but slower." },
      key: {
        name: "Use a key from an AI company (API key)",
        help: "Free or paid, and quicker. I show you what goes out each time.",
      },
    },
    done: "Done",
  },
  chat: {
    heading: "Ask Grace",
    close: "Close Ask Grace",
    empty:
      "Ask me what you decided, what broke, or where you left off. I look in your own chats, tasks and rules.",
    examples: ["Where did I leave off?", "What did we decide?", "Add a task: "],
    about: "Look in",
    everywhere: "All projects",
    model: "Who answers",
    noAi: "No AI: just what I find",
    here: (model: string) => `${model} (on this computer)`,
    cloud: (name: string, model: string) => `${name}: ${model} (cloud)`,
    setUp: "Set up an AI",
    question: "Your question",
    placeholder: "Ask about your work…",
    ask: "Ask",
    you: "You",
    grace: "Grace",
    opinion: "Model opinion",
    from: (model: string) => `from ${model}`,
    waiting: (model: string) => `${model} is reading my notes. The first words can take a while.`,
    writing: "The answer is coming.",
    ready: "The answer is here.",
    unsent: "Not sent yet. Look at what goes out, then press Send.",
    looked: "This is what I found.",
    stop: "Stop",
    cut: "The answer was cut off.",
    noSource: "It names no source, so check it against what I found.",
    found: "What I found",
    nothing: "I found nothing about that in your chats, tasks, rules or decisions.",
    source: (n: number) => `Source ${n}`,
    open: "Open",
    kind: {
      asked: (tool: string) => `You asked ${tool}`,
      answered: (tool: string) => `${tool} answered`,
      did: (tool: string) => `${tool} did`,
      rule: () => "Rule",
      decision: () => "Decision",
      task: () => "Task",
      problem: () => "Problem",
      left_off: () => "Where you left off",
    } satisfies Record<FoundKind, (tool: string) => string>,
    anAi: "An AI",
    going: (to: string) => `Going to ${to} (cloud)`,
    what: (notes: number, earlier: number, hidden: number) =>
      `Your question${earlier > 0 ? ", what was said just before it," : ""} and ${plural(notes, "note", "notes")}. ${
        hidden === 0
          ? "I found no secrets to hide."
          : `${plural(hidden, "secret or email address", "secrets or email addresses")} hidden.`
      }`,
    seeAll: "See it all",
    exactly: (address: string) => `Exactly this goes to ${address}:`,
    send: "Send",
    cancel: "Cancel",
    change: {
      add: (text: string, project: string) => `Add a task to ${project}: “${text}”`,
      finish: (text: string, project: string) => `Mark as done in ${project}: “${text}”`,
      reword: (text: string, from: string) => `Change “${from}” to “${text}”`,
    },
    changed: { add: "Added", finish: "Done", reword: "Changed" },
    undo: "Undo",
    clear: "Clear this chat",
    clearSure: "Clear it for good?",
    clearYes: "Clear it",
    clearNo: "Keep it",
    kept: "This chat stays on this computer.",
    error: "I couldn't do that. Your data is safe. Try again.",
    loadError: "I couldn't open the chat. Your data is safe. Try again.",
  },
  handoff: {
    continueIn: (tool: string) => `Continue in ${tool}`,
    continueLabel: (tool: string, project: string) => `Continue in ${tool}: ${project}`,
    error: "I couldn't get that ready. Your files are safe. Try again.",
    /** "Moved" once the note is in the other AI. */
    title: (tool: string, moved: boolean) => `${moved ? "Moved" : "Moving"} to ${tool}`,
    pageTitle: (tool: string, moved: boolean, project: string) =>
      `${moved ? "Moved" : "Moving"} to ${tool}: ${project}`,
    loadError: "I couldn't load this move. Your data is safe. Try again in a moment.",
    notFound: "I don't know this move. Its note may come from Grace on another computer.",
    /** In place of the button, when there's no other AI to continue in. */
    noOther: (tools: string[]) =>
      `I didn't find ${list(tools, "or")} on this computer. You can still continue in a web chat:`,
    // Before: what the other AI wouldn't get.
    wouldMiss: (tool: string, ids: string[]) => `${tool} wouldn't get ${named(ids)}.`,
    missing: (tool: string) => `What ${tool} wouldn't get`,
    change: "I can put that right first. This is what I'd change:",
    add: (n: number) => (n === 1 ? "Add it and continue" : "Add them and continue"),
    addSome: "Add what I can and continue",
    without: (n: number) => (n === 1 ? "Continue without it" : "Continue without them"),
    checkAgain: "Check again",
    allLoad: (tool: string) =>
      `${tool} loads all your rules by itself. The note tells it where you left off.`,
    noRules: (tool: string) => `This project has no rules yet, so ${tool} only gets your note.`,
    // While the note is on its way: Grace never presses Enter for you.
    opening: (tool: string) => `Opening ${tool}…`,
    pressEnter: (tool: string) => `Press Enter in ${tool}`,
    paste: (tool: string) => `Paste your note in ${tool}`,
    apps: {
      codex: "the Codex app",
      vs_code: "VS Code",
      claude: "the Claude app",
    } satisfies Record<HandoffApp, string>,
    opened: (app: string, filled: boolean) =>
      filled ? `I opened ${app} with your note in it.` : `I opened ${app}.`,
    isCopied: "Your note is copied.",
    /** What an app asks before it takes the note. */
    asks: {
      vs_code: "If VS Code asks whether Codex may open a link, choose Open.",
      claude: "If the Claude app asks about the folder, confirm it.",
    } as Partial<Record<HandoffApp, string>>,
    next: "What to do now",
    steps: {
      newChat: (tool: string) => `Start a new ${tool} chat in this project's folder.`,
      pasteIfEmpty: (keys: string) => `If the message box is empty, paste the note with ${keys}.`,
      copyIfEmpty: "If the message box is empty, copy the note here and paste it there.",
      paste: (keys: string) => `Paste the note with ${keys}.`,
      copy: "Copy the note here and paste it there.",
      send: "Press Enter.",
    },
    watching: "I'm watching for your note, and I'll show here what arrived.",
    open: (name: string) => `Open ${name}`,
    openAgain: (app: string) => `Open ${app} again`,
    copy: "Copy the note",
    copied: "Copied.",
    copyFailed: "I couldn't copy it. Select the note below and copy it yourself.",
    show: "Show the note",
    // Once it's there.
    noteIsIn: (tool: string) => `Your note is in ${tool}. I'll check your rules once it answers.`,
    /** "5 of 5 rules, 1 of 1 decision and your note". What nobody can check isn't counted. */
    what: (got: Got, note: NoteArrived) => {
      const count = ({ arrived, unsure, of }: Count, one: string, many: string) =>
        of === 0 || (arrived === 0 && unsure > 0)
          ? []
          : [`${unsure > 0 ? "at least " : ""}${arrived} of ${plural(of, one, many)}`];
      const notes: Record<NoteArrived, string> = {
        whole: "your note",
        edited: "your note, as you edited it",
        part: "part of your note",
      };
      return and([
        ...count(got.rules, "rule", "rules"),
        ...count(got.decisions, "decision", "decisions"),
        notes[note],
      ]);
    },
    received: (tool: string, what: string) => `${tool} received ${what}.`,
    lost: (tool: string, ids: string[]) => `${named(ids)} didn't make it to ${tool}.`,
    newChat: "A chat keeps the rules it started with, so continue again in a new one.",
    onPurpose: (ids: string[]) => `You went on without ${named(ids)}.`,
    elsewhere: (tool: string) =>
      `You sent it in another folder, so ${tool} has the rules of that folder:`,
    again: (tool: string) => `Continue again in ${tool}`,
    rules: "Your rules and decisions",
    checkedLine: "Show the line I checked",
    noteLine: "Show your note in the chat",
    others: "You also sent it here",
    changed: "What I changed",
  },
  connections: {
    pageTitle: "Settings",
    title: "Settings",
    changes: "Changes to your files",
    subtitle: "Every change I've made to your files. Undo puts a file back exactly as it was.",
    empty: "I haven't changed any of your files.",
    undo: "Undo",
    undoLabel: (summary: string) => `Undo: ${summary}`,
    undone: "Undone",
    undoError: "I couldn't undo that. Your files are safe.",
    files: (n: number) => plural(n, "file", "files"),
  },
  // DESIGN §4: the verdict labels, exactly.
  // The Memory check and the Quick check (M7).
  memory: {
    heading: "Your AIs' memories",
    help: "Notes your AIs keep for themselves. These go against your rules.",
    sources: { claude_code: "Claude Code", codex: "Codex", claude_mem: "claude-mem" },
    says: (source: string, text: string) => `${source}'s memory says “${text}”`,
    ruleSays: (rule: string, text: string) => `${rule} says “${text}”`,
    sure: { sure: "Sure", likely: "Likely" },
    evidence: "Show where it says so",
    inMemory: "The memory",
    inRules: "The rule",
    place: (path: string, line: number | null, row: number | null) =>
      row !== null ? `${path}, number ${row}` : line !== null ? `${path}, line ${line}` : path,
    takeOut: "Take it out",
    takeOutLabel: (text: string) => `Take it out: “${text}”`,
    fine: "It's fine",
    fineLabel: (text: string) => `It's fine: “${text}”`,
    goes: "This goes:",
    lines: (path: string, first: number, last: number) =>
      first === last ? `${path}, line ${first}` : `${path}, lines ${first} to ${last}`,
    moved: "The memory changed in the meantime, so I changed nothing. Here's how it is now.",
    cancel: "Cancel",
    taken: (source: string) => `Done. It's out of ${source}'s memory.`,
    undo: "Undo",
    undone: "It's back as it was.",
    cameBack: (source: string) =>
      `You took this out before, and ${source} wrote it down again. Tell ${source} to forget it.`,
    elsewhere: (row: number | null) =>
      row === null
        ? "I can't change claude-mem's memory. Delete it there."
        : `I can't change claude-mem's memory. Delete number ${row} there.`,
    put: "I've put it away. It's under the ones that are fine.",
    dismissed: (n: number) => (n === 1 ? "1 that you said is fine" : `${n} that you said are fine`),
    showAgain: "Show it again",
    showAgainLabel: (text: string) => `Show it again: “${text}”`,
    unread: "I couldn't read this memory:",
    loadError: "I couldn't check your AIs' memories. Nothing was changed. Try again.",
    planError: "I couldn't look at that memory. Nothing was changed. Try again.",
    error: "I couldn't change that memory. It's as it was. Try again.",
    look: (source: string, rules: string[], project: string) =>
      `${source}'s memory goes against ${rules.length > 3 ? `${rules.length} rules` : and(rules)} in ${project}.`,
  },
  quick: {
    title: "Quick check",
    pageTitle: (project: string) => `Quick check: ${project}`,
    offer: "Ask an AI a few questions about these rules. I show the cost first.",
    compacted: (tool: string, when: string) =>
      `${tool}'s chat was summarised ${when}. Does it still know your rules?`,
    going: (tool: string) => `${tool} is answering a Quick check.`,
    seeGoing: "See how it's going",
    subtitle:
      "I ask an AI a few short questions about your rules. Your own chat stays as it is, and so do your files.",
    where: "Where to ask",
    copyOf: (title: string | null) =>
      title === null ? "In a copy of your latest chat" : `In a copy of “${title}”`,
    copyMeans: "Shows what's left of your rules in that chat.",
    newChat: "In a new chat",
    newMeans: "Shows whether your rules arrive at all.",
    which: "Which AI to ask",
    cost: "What it costs",
    prompt: "Show exactly what I'd ask",
    ask: "Ask now",
    notNow: "Not now",
    changed: "Your chat or your rules changed, so I asked nothing. Here's the new cost.",
    planError: "I couldn't work out what to ask. I asked nothing. Try again.",
    askError: "I couldn't start the check. Try again.",
    noRules: "This project has no rules to ask about yet.",
    toRules: "Go to the rules",
    asking: (tool: string) => `${tool} is answering.`,
    askingHelp: "This can take up to three minutes. You can leave this page: I'll keep the answer.",
    stop: "Stop",
    stopping: "Stopping…",
    stopError: "I couldn't stop it. Try again.",
    knewAll: (tool: string, n: number) =>
      n === 1
        ? `${tool} knew the rule I asked about.`
        : `${tool} knew all ${n} rules I asked about.`,
    knew: (tool: string, right: number, asked: number, missed: string[]) =>
      `${tool} knew ${right} of ${plural(asked, "rule", "rules")}. It missed ${and(missed)}.`,
    lookedUp: (tool: string) =>
      `${tool} looked something up before it answered, so this check doesn't count.`,
    inCopy: (title: string | null, when: string) =>
      title === null ? `In a copy of your chat, ${when}.` : `In a copy of “${title}”, ${when}.`,
    inNew: (when: string) => `In a new chat, ${when}.`,
    took: (n: number) => `It took ${n.toLocaleString("en")} tokens.`,
    answers: "Rule by rule",
    mark: {
      right: "Right",
      wrong: "Wrong",
      didnt_know: "Didn't know",
      no_answer: "No answer",
    },
    opinion: "Model opinion",
    copyMissed: (n: number) => (n === 1 ? "Copy the missed rule" : "Copy the missed rules"),
    /** What the person pastes into their chat. */
    reminder: (rules: { id: string; text: string }[]) =>
      `Please keep to these project rules from now on:\n${rules.map((rule) => `- [${rule.id}] ${rule.text}`).join("\n")}`,
    pasteHelp: "Paste what I copy into your chat, so the AI has it again. This changes no files.",
    copied: (keys: string) => `Copied. Paste it into your chat with ${keys}.`,
    copyFailed: "I couldn't copy it. Select the text below and copy it yourself.",
    arrived: "See whether they arrived",
    arrivedHelp: "A new chat should have your rules. The Rules tab shows which ones reached it.",
    again: "Ask again",
    stopped: "You stopped it.",
    failed: "The check didn't work.",
    nothingElse: "Nothing in your chat or your files changed. It may have used some tokens.",
    details: "Show details",
    earlier: "Earlier checks",
    earlierKnew: (tool: string, right: number, asked: number, missed: string[]) =>
      missed.length === 0
        ? `${tool} knew ${asked === 1 ? "the rule" : `all ${asked} rules`}.`
        : `${tool} knew ${right} of ${asked}. It missed ${and(missed)}.`,
    earlierDoesntCount: (tool: string) => `${tool} looked something up, so it didn't count.`,
  },
  /** The same labels as the engine's (`VerdictKind::label`). `tool` is the AI that broke the rule. */
  verdict: (kind: VerdictKind, tool: string) =>
    ({
      never_loaded: "Never reached the AI",
      not_on_record: "Couldn't tell",
      lost_at_context_change: "Lost when the chat changed",
      lost_in_handoff: `Lost when you moved to ${tool}`,
      cut_short: "Cut short",
      overridden: "Asked otherwise later",
      safety_check_didnt_fire: "The block didn't work",
      ignored: "Ignored",
    })[kind],
  problems: {
    pageTitle: "Problems",
    title: "Problems",
    count: (n: number) => plural(n, "problem", "problems"),
    empty: "No problems found. When an AI breaks one of your rules, I'll show you why here.",
    loadError: "I couldn't load your problems. Your data is safe. Try again.",
    fixed: "Fixed",
    broke: (n: number) => (n === 1 ? "Broke once" : `Broke ${n} times`),
    rowLabel: (row: {
      rule: string;
      text: string;
      project: string;
      verdict: string;
      fixed: boolean;
      when: string;
    }) =>
      [`${row.rule}: ${row.text}`, row.project, row.verdict, row.fixed && "Fixed", row.when]
        .filter((part): part is string => Boolean(part))
        .map((part) => part.replace(/\.$/, ""))
        .join(". "),
  },
  why: {
    pageTitle: "Why it broke",
    back: "All problems",
    notFound: "I couldn't find this problem. It may have been removed.",
    loadError: "I couldn't load this problem. Your data is safe. Try again.",
    meta: (project: string, when: string) => `${project} · found ${when}`,
    openSession: "Open the chat",
    confidence: {
      high: "High confidence",
      medium: "Medium confidence",
      low: "Low confidence",
    },
    note: (note: string) => `Your note: ${note}`,
    // What an AI says is its opinion, not evidence (spec §4).
    itsNote: (tool: string, note: string) => `${tool}'s note (model opinion): ${note}`,
    breaks: (rule: string, n: number) => `${rule} broke ${n} times in this chat.`,
    breakAt: (line: number, turn: number | null, tool?: ToolId) => {
      const place = tool === "antigravity" ? "Step" : "Line";
      return turn === null ? `${place} ${line}` : `${place} ${line}, message ${turn}`;
    },
    timeline: "Timeline",
    timelineHelp: (rule: string, tool: string) =>
      `Each time the chat changed, whether ${rule} reached ${tool} then, and where it broke.`,
    brokeHere: (rule: string) => `${rule} broke here`,
    at: (line: number, turn: number | null, tool?: ToolId) =>
      turn === null ? `${placeOf(tool)} ${line}` : `${placeOf(tool)} ${line}, message ${turn}`,
    evidence: "Show evidence",
    evidenceLoading: "Reading the chat…",
    evidenceError: "I couldn't read the chat. Your data is safe.",
    evidenceSource: (file: string, line: number, turn: number | null) =>
      `${file}, ${placeIn(file)} ${line}${turn === null ? "" : `, message ${turn}`}`,
    fixHeading: "Fix it",
    fixIt: "Fix it",
    notNow: "Not now",
    decisionLabel: "The decision, in your words",
    saveReport: "Save report",
    reportSaved: (path: string) => `Saved the report to ${path}.`,
    testSaved: "I saved a test so this can't come back silently.",
    fixed: "Fixed.",
    undo: "Undo",
    undone: "Undone. The problem is open again.",
    fixError: "I couldn't make that fix. Nothing was half-written. Try again.",
    undoError: "I couldn't undo that. Your files are safe.",
    selfTest: "I tried the block:",
    /** `tried` is false when there was no step to try it on. */
    selfTestResult: (rule: string, tried: boolean, refused: boolean, message: string) => {
      if (!tried) return `${rule}: ${message}`;
      return `${rule}: it ${refused ? "stopped the step" : "let the step through"}. ${message}`;
    },
  },
  /** Find the moment (spec §8.9). */
  moment: {
    title: "Find the moment",
    pageTitle: (rule: string) => `Find the moment for ${rule}`,
    back: "Why it broke",
    offer: (rule: string) => `See from where in the chat the AI was going to break ${rule}.`,
    open: "Find the moment",
    see: "See how I found it",
    under: "I'm looking for it now.",
    seeProgress: "See how far I am",
    here: (rule: string) => `From here, the AI was going to break ${rule}`,
    intro:
      "I ask the same AI again from earlier points in this chat, to see from where on it breaks the rule. Nothing it answers is run.",
    reading: "Reading the chat…",
    planHeading: "What I'd send",
    planError: "I couldn't work out what this would take. Nothing was sent. Try again.",
    lookError: "I couldn't load this. Your data is safe. Try again.",
    tryAgain: "Try again",
    which: "Which time?",
    whichOne: (line: number, turn: number | null, matched: string | null) =>
      `${turn === null ? `Line ${line}` : `Message ${turn}, line ${line}`}${matched ? `: ${matched}` : ""}`,
    going: (to: string) => `Going to ${to} (cloud)`,
    notGoing: "Nowhere yet",
    asks: (models: string) => `The same model as in the chat: ${models}`,
    /** What a request holds isn't counted in the person's messages, but in parts. */
    upTo: (turn: number | null, parts: number, size: string) =>
      `The chat${turn === null ? "" : `, at most up to message ${turn}`}: ${plural(parts, "part", "parts")}, ${size}.`,
    answers: (runs: number, points: number, of: number) =>
      `At most ${plural(runs, "answer", "answers")}, from ${points} of ${plural(of, "point", "points")} in the chat.`,
    missing: (n: number) =>
      `${plural(n, "other point", "other points")} can't be replayed, because not all of it is on record.`,
    secrets: (n: number) =>
      n === 0
        ? "I found nothing in this chat that looks like a password, a key or an email address. I can miss some, and the chat is sent as it is."
        : `${plural(n, "part of this chat looks", "parts of this chat look")} like a secret: a password, a key or an email address. ${
            n === 1 ? "It is" : "They are"
          } sent as well, because the newest models refuse a chat that was changed.`,
    seeIt: "See what's sent",
    request: (n: number, of: number, turn: number | null) =>
      turn === null ? `Request ${n} of ${of}` : `Request ${n} of ${of}, message ${turn}`,
    previous: "Previous request",
    next: "Next request",
    exactly: (address: string) => `This goes to ${address}:`,
    hiddenHere: (n: number) =>
      n === 0
        ? "Nothing in this request looks like a secret."
        : `${plural(n, "part looks", "parts look")} like a secret. Hidden here, but sent.`,
    requestError: "I couldn't read that request. Nothing was sent.",
    cost: (likely: string) => `About ${likely}, paid by your own API account.`,
    limit: "Stop before it can go over, in US dollars",
    badLimit: "Write an amount in dollars, such as 2.50.",
    workingOut: "Working out the new plan…",
    send: "Send and look",
    notNow: "Not now",
    addKey: "Go to Settings",
    addCheck: "Add a check",
    changed: "Something changed, so here's the new plan. Nothing was sent.",
    startError: "I couldn't start. Nothing was sent. Try again.",
    lookingHeading: "I'm looking",
    progress: (answers: number, most: number, spent: string, cap: string) =>
      `${answers} of at most ${plural(most, "answer", "answers")}, ${spent} of ${cap}`,
    progressLabel: "Answers so far",
    leave: "You can leave this page. What's paid for is kept.",
    stop: "Stop",
    stopping: "Stopping…",
    stopCosts:
      "If I was waiting for an answer when you stopped, it isn't counted here, and you may still pay for it.",
    stopError: "I couldn't stop it. Try again.",
    failed: (why: string) => `I couldn't finish looking. ${why}`,
    foundHeading: "What I found",
    before: "What came in just before",
    line: (line: number, turn: number | null) =>
      turn === null ? `line ${line}` : `line ${line}, message ${turn}`,
    show: "Show",
    showLine: (what: string, line: number) => `Show: ${what}, line ${line}`,
    opinion: "This is how the AI acts when it's asked again, not proof of what it did then.",
    tried: "Every point I tried",
    triedOne: (broke: number, runs: number) => `broke the rule in ${broke} of ${runs}`,
    took: (runs: number, spent: string) =>
      `${plural(runs, "answer", "answers")} the last time I looked, for ${spent}.`,
    known: (after: number | null, until: number | null) => {
      const clean = after === null ? null : `after message ${after}`;
      const broken = until === null ? null : `no later than message ${until}`;
      if (clean === null && broken === null) return "I don't know anything about it yet.";
      return `So far I know this much: it's ${[clean, broken].filter(Boolean).join(" and ")}.`;
    },
    knownTurn: (turn: number) =>
      `So far I know this much: it's in the AI's work on message ${turn}, between two of its steps.`,
    providerSaid: (error: string) => `It said: ${error}`,
    backToWhy: "Back to why it broke",
    again: "Look again",
    higher: "Look again with a higher limit",
    keptNote: "The answers I have already are kept, so they cost nothing again.",
  },
  flag: {
    open: "This broke a rule",
    openLabel: (turn: number) => `This broke a rule: message ${turn}`,
    heading: (turn: number) => `Which rule broke at message ${turn}?`,
    rule: "Rule",
    note: "What went wrong (optional)",
    notePlaceholder: "It ran npm install",
    submit: "Show why",
    cancel: "Cancel",
    error: "I couldn't record that. Your data is safe. Try again.",
  },
  check: {
    commands: (what: string) => `The AI runs a command with “${what}”`,
    commandsPattern: (pattern: string) =>
      `The AI runs a command with “${pattern}” (using a pattern)`,
    edits: (glob: string) => `The AI changes ${filesIn(glob)}`,
    text: (what: string) => `The AI writes text with “${what}”`,
    textPattern: (pattern: string) => `The AI writes text with “${pattern}” (using a pattern)`,
    order: (first: string, then: string) => `The AI runs “${then}” without “${first}” first`,
  },
  advanced: {
    toggle: "Advanced",
    toggleLabel: (id: string) => `Advanced: ${id}`,
    noCheck: "No automatic check yet.",
    suggestion: (words: string) => `Suggested: ${words}`,
    useThis: "Use this",
    addCheck: "Add a check",
    changeCheck: "Change check",
    removeCheck: "Remove check",
    kind: "What counts as breaking it",
    kinds: {
      bash_forbid: "The AI runs a command with…",
      path_forbid: "The AI changes files in…",
      text_forbid: "The AI writes text with…",
      require_before: "The AI runs a command without another one first",
    },
    words: "Words",
    folder: "Folder or files",
    firstField: "This one comes first",
    secondField: "Then this one",
    save: "Save check",
    cancel: "Cancel",
    saveError: "I couldn't save that check. Your rules are safe. Try again.",
    block: (id: string) => `Block steps that break ${id}`,
    blockHelp: "Before the AI does a step that breaks this rule, I stop it and tell it the rule.",
    notYet: (tools: string[]) => `It doesn't work in ${list(tools, "or")} yet.`,
    whatsLeft: "See what's left to do",
    blockOn: (id: string) => `Done. I'll block steps that break ${id}.`,
    blockOff: (id: string) => `Done. I'll still notice when ${id} breaks.`,
    blocked: (n: number) => `Blocked ${plural(n, "step", "steps")} this week`,
    openIncident: (id: string) => `Why ${id} broke`,
  },
  /** What's left to do before an AI runs a block or the note. */
  hooks: {
    label: "Left to do",
    trust: {
      blocks: "Press Trust in Codex, so it can ask me first",
      note: "Press Trust in Codex, so it can ask me for the note",
    },
    trustMeans: {
      blocks: "Codex runs your blocks once you trust Grace there. Once is enough for all projects.",
      note: "New Codex chats get the note once you trust Grace there. Once is enough for all projects.",
    },
    switchedOff: {
      blocks: "Blocks are switched off in Codex",
      note: "The note is switched off in Codex",
    },
    offMeans: {
      blocks: "So Codex doesn't check your rules before it runs something.",
      note: "So new Codex chats start without it.",
    },
    /** What Codex calls Grace's hooks on that page (codex_settings.rs). */
    entry: { blocks: "Checking your rules with Grace", note: "Getting your notes from Grace" },
    openPage:
      "In Codex, open Settings, then Hooks (where Codex lets other apps help), then User config.",
    press: (entry: string) => `Press Trust beside “${entry}”.`,
    switchOn: (entry: string) => `Switch on “${entry}”.`,
    newChat: "Start a new chat. One that's open already goes on without it.",
    open: "Open Codex's settings",
    opened: (app: HandoffApp | null): string => {
      if (app === "vs_code")
        return "I opened VS Code. If VS Code asks whether Codex may open a link, choose Open.";
      return app
        ? "I opened the Codex app's settings. Choose Hooks there."
        : "I didn't find an app to open. Open Codex yourself.";
    },
    openError: "I couldn't open Codex. Open it yourself.",
    command: "If you use the codex command, type /hooks there instead.",
    missing: {
      blocks: (tool: string) => `Blocks don't work in ${tool} yet`,
      note: (tool: string) => `New ${tool} chats don't get the note yet`,
    },
    change: "I can put that right. This is what I'd change:",
    add: {
      blocks: (tool: string) => `Add them to ${tool}`,
      note: (tool: string) => `Add it to ${tool}`,
    },
    added: "Added.",
    /** In place of "Done", while an AI doesn't run it yet. */
    almost: (tools: string[]) => `It's on. One thing is left to do in ${and(tools)}.`,
    done: {
      blocks: "Codex runs your blocks now, in every new chat.",
      note: "New Codex chats get the note now.",
    },
  },
  changeSwitch: {
    turnOn: "Turn on",
    turnOff: "Turn off",
    cancel: "Cancel",
    undo: "Undo",
    undone: "Undone.",
    error: "I couldn't change that. Your files are safe. Try again.",
  },
  decisions: {
    heading: "Decisions",
    help: "Choices you've made, such as which rule wins when two disagree.",
  },
  about: {
    pageTitle: "About Grace",
    title: "About Grace",
    version: (version: string) => `Version ${version}`,
    own: "Grace is free and open source, under the Apache-2.0 license.",
    heading: "Made with open source",
    help: "Grace is built with other people's work. Here is each part, with its license.",
    kinds: {
      fonts: "Fonts",
      window: "The window",
      engine: "The engine",
      inside: "Also inside",
    },
    group: (name: string, n: number) => `${name} (${n})`,
    source: "Used unchanged. Its source code is at",
    loadError: "I couldn't load the licenses. Your data is safe. Try again.",
    retry: "Try again",
  },
  /** M6: web chats, Ollama through Grace and the browser extension. */
  outside: {
    number: (n: number) => n.toLocaleString("en-US"),
    site: {
      chatgpt: "ChatGPT",
      claude: "Claude",
      gemini: "Gemini",
      generic: "another chat",
    },
    pack: {
      link: "Continue in ChatGPT, Claude or Gemini",
      linkLabel: (project: string) => `Continue ${project} in ChatGPT, Claude or Gemini`,
      pageTitle: (to: string, project: string) => `Continue in ${to}: ${project}`,
      title: (to: string) => `Continue in ${to}`,
      help: "This text has your rules and where you left off. Nothing leaves this computer until you paste it. Secrets I recognise are taken out.",
      where: "Where do you want to continue?",
      other: "Another chat",
      copy: (to: string) => `Copy for ${to}`,
      copied: (to: string | null, keys: string) =>
        `Copied. Open a new chat${to ? ` in ${to}` : ""}, press ${keys}, then send it.`,
      copyFailed: "I couldn't copy it. Select the text below and copy it yourself.",
      fits: (tokens: string) => `Everything fits: about ${tokens} tokens.`,
      size: (tokens: string, budget: string) => `About ${tokens} of at most ${budget} tokens.`,
      leftOut: "Left out to keep it short",
      leftOutHelp: "The chat gets these rules' numbers (like R3), but not their words.",
      rules: "Rules",
      decisions: "Decisions",
      profile: "About you",
      leftOff: "Where you left off",
      all: "Include everything",
      allHelp: "A long text can be too much for a small or free chat.",
      usual: "Back to the usual size",
      text: "The text",
      about: "Change what I say about you",
      loadError: "I couldn't put the text together. Your data is safe. Try again.",
      retry: "Try again",
    },
    you: {
      heading: "About you",
      help: "A few lines on who you are and how you like your answers. I add them to the text you take to ChatGPT, Claude or Gemini, and nowhere else.",
      label: "What those chats may know about you",
      placeholder: "I run a plant shop. Short answers, please.",
      count: (n: string, most: string) => `${n} of at most ${most} characters`,
      save: "Save",
      saved: "Saved. It's in the next text you take along.",
      removed: "Removed. I won't say anything about you.",
      redacted: "Saved, without something that looked like a secret or an email address.",
      undo: "Undo",
      undone: "Undone.",
      loadError: "I couldn't load this. Your data is safe.",
      error: "I couldn't save it. What was there before is still there.",
    },
    ollama: {
      heading: "Your Ollama chats",
      help: "I can keep your chats with Ollama, and say when a model doesn't get all of your rules. Other apps then reach Ollama through me.",
      toggle: "Let me see your Ollama chats",
      off: "It's off. Nothing goes through me.",
      running: "It's on. In your other app, use this address in place of Ollama's own:",
      closes: "That app can't reach Ollama while this is off or I'm closed.",
      copy: "Copy the address",
      copied: "Copied.",
      copyFailed: "I couldn't copy it. Select it and copy it yourself.",
      trouble: "It's on, but it isn't working.",
      loadError: "I couldn't check this. Your data is safe.",
      error: "I couldn't change that. Your data is safe. Try again.",
      waiting: (model: string) => `An app wants to use ${model}`,
      waitingHelp:
        "This model runs on Ollama's computers, so what you write would leave this one. I'm holding your message, for two minutes at most.",
      keep: "Keep it here",
      keepName: (model: string) => `Keep it here: don't use ${model}`,
      allow: "Let it go to Ollama",
      allowName: (model: string) => `Let it go to Ollama: use ${model}`,
      answers: "Models that run on Ollama's computers",
      allowed: "You said yes",
      blocked: "You said no",
      again: "Ask me again",
      againName: (model: string) => `Ask me again about ${model}`,
      advanced: "Web pages that use Ollama",
      pagesHelp:
        "Apps and scripts work right away. A page in your browser has to be on this list, so that no other page can use your models.",
      pageLabel: "Address of the page",
      pagePlaceholder: "http://localhost:3000",
      add: "Add",
      remove: "Remove",
      removeName: (page: string) => `Remove ${page}`,
    },
    chat: {
      heading: "What the model got",
      sent: (model: string, when: string) => `${model}, ${when}`,
      size: (low: string, high: string, most: string | null) =>
        `${low === high ? `About ${low}` : `${low} to ${high}`} tokens sent${most ? `, and the model holds ${most}` : ""}.`,
      fit: {
        fits: "The whole chat fits.",
        may_not_fit: "It may not fit. It's too close to tell.",
        too_long: "It's too long, so Ollama cuts the start.",
        refused: "It's too long, so Ollama refuses it. The app asked for that.",
        unknown: "I can't tell if it fits: nothing says how much the model holds.",
      },
      cut: "The model doesn't get:",
      mayCut: "The model may not get:",
      larger: (app: boolean) =>
        `Let the model read more at once: raise “context length” in ${app ? "the app that sent this" : "Ollama's settings"}.`,
      fresh: "This chat is longer than the model was made for. Start a new one.",
      earlier: (n: number) => (n === 1 ? "1 earlier request" : `${n} earlier requests`),
      loadError: "I couldn't load what the model got. Your data is safe.",
      remove: "Delete this chat",
      sure: "Delete this chat for good?",
      sureHelp: "I'll remove my copy, and this can't be undone. The chat in the other app stays.",
      again: "If you go on with it there, I'll keep it again.",
      yes: "Delete for good",
      no: "Keep it",
      error: "I couldn't delete it. Try again.",
    },
    browser: {
      heading: "Browser extension",
      help: "It adds your project info to a chat in ChatGPT, Claude or Gemini, and saves a chat when you ask. Pair each browser once.",
      none: "No browser is paired.",
      pair: "Pair a browser",
      steps: ["Open Grace's extension in that browser.", "Type this code there:"],
      code: (digits: string) => `Pairing code: ${[...digits].join(" ")}`,
      until: (time: string) => `It works once, until ${time}.`,
      cancel: "Cancel",
      expired: "That code doesn't work any more. Show a new one when you're ready.",
      paired: (name: string) => `${name} is paired.`,
      since: (when: string) => `Paired ${when}`,
      unpair: "Unpair",
      unpairName: (name: string) => `Unpair ${name}`,
      unpaired: (name: string) => `${name} is unpaired. You can pair it again at any time.`,
      loadError: "I couldn't check this. Your data is safe.",
      error: "I couldn't do that. Try again.",
    },
  },
  mascot: {
    hello: "Grace, a small robot, waving hello",
    thinking: "Grace, thinking, with cubes circling her",
    carrying: "Grace, carrying your rules, with cubes streaming to one side",
    idle: "Grace, a small robot with white hair and teal accents",
    sleeping: "Grace, resting with her eyes closed",
    press: "Press to say hi",
  },
  time: {
    justNow: "just now",
    minutes: (n: number) => (n === 1 ? "1 minute ago" : `${n} minutes ago`),
    hours: (n: number) => (n === 1 ? "1 hour ago" : `${n} hours ago`),
    yesterday: "yesterday",
    today: "Today",
    yesterdayHeading: "Yesterday",
    days: (n: number) => `${n} days ago`,
    months: (n: number) => (n === 1 ? "1 month ago" : `${n} months ago`),
    underAMinute: "under a minute",
    lasted: (hours: number, minutes: number) =>
      hours === 0 ? `${minutes} min` : minutes === 0 ? `${hours} h` : `${hours} h ${minutes} min`,
  },
} as const;

function tokens(n: number): string {
  return n >= 1000 ? `${Math.round(n / 1000)}k` : String(n);
}

export const t = en;
