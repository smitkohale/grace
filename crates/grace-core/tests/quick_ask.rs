//! The Quick check connected: which chat and AI it asks, what the person says
//! yes to, and the AIs' own commands. The AIs here are stand-ins; nothing in
//! these tests starts a real one.

use grace_core::ToolId;
use grace_core::config::{Config, ToolConfig};
use grace_core::discover::DiscoveryEnv;
use grace_core::keep::Keep;
use grace_core::quick_ask::{self as quick, Ready, Wanted};
use grace_core::quick_check::{Asker, Mark};
use grace_core::scan;
use grace_core::store::{ProjectRow, Store};
use programs::{Programs, claude_says, codex_says};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod programs;

const CLAUDE_CHAT: &str = "11111111-1111-4111-8111-111111111111";
const CODEX_CHAT: &str = "01a2c000-0000-7000-8000-000000000001";

struct Setup {
    _dir: tempfile::TempDir,
    env: DiscoveryEnv,
    config: Config,
    project: PathBuf,
    programs: Programs,
    store: Store,
}

impl Setup {
    /// A project with two rules, where Claude Code and then Codex worked.
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let programs = Programs::new(home.join("bin"));
        let env = DiscoveryEnv {
            grace_home: home.join("grace"),
            path_dirs: vec![programs.0.clone()],
            local_app_data: None,
            claude_home: home.join(".claude"),
            codex_home: home.join(".codex"),
            gemini_home: home.join(".gemini"),
            ollama_addr: ([127, 0, 0, 1], 9).into(),
            opens_links: |_| false,
            home,
        };
        let project = env.home.join("Maple & Moss");
        fs::create_dir_all(&project).unwrap();
        let mut keep = Keep::create(&project, "Maple & Moss");
        keep.add_rule("Use pnpm, never npm.", true).unwrap();
        keep.add_rule("Never edit files in migrations/.", false)
            .unwrap();
        keep.save().unwrap();
        let mut config = Config::default();
        let on = ToolConfig { enabled: true };
        config.tools.insert("codex".into(), on);
        config.save(&env.grace_home).unwrap();
        let mut s = Setup {
            store: Store::open(&env.grace_home.join("grace.db")).unwrap(),
            config,
            project,
            programs,
            env,
            _dir: dir,
        };
        s.claude_chat(&[answer(100, 20_000)]);
        s.codex_chat(&[]);
        s
    }

    fn claude_chat(&mut self, more: &[Value]) {
        let first = json!({
            "type": "user", "uuid": "u1", "sessionId": CLAUDE_CHAT, "cwd": self.project,
            "timestamp": "2027-01-01T09:00:00.000Z", "version": "2.1.330",
            "message": { "role": "user", "content": "Add a login page." },
        });
        let path = format!("projects/maple/{CLAUDE_CHAT}.jsonl");
        self.chat(&self.env.claude_home.join(path), &first, more);
    }

    fn codex_chat(&mut self, more: &[Value]) {
        let first = json!({
            "timestamp": "2027-01-01T10:00:00.000Z", "type": "session_meta",
            "payload": { "id": CODEX_CHAT, "cwd": self.project, "originator": "codex_vscode",
                "cli_version": "0.146.0", "timestamp": "2027-01-01T10:00:00.000Z" },
        });
        let said = json!({
            "timestamp": "2027-01-01T10:00:01.000Z", "type": "response_item",
            "payload": { "type": "message", "role": "user",
                "content": [{ "type": "input_text", "text": "Make it green." }] },
        });
        let path = format!("sessions/2027/01/01/rollout-2027-01-01T10-00-00-{CODEX_CHAT}.jsonl");
        let more = [&[said], more].concat();
        self.chat(&self.env.codex_home.join(path), &first, &more);
    }

    fn chat(&mut self, path: &Path, first: &Value, more: &[Value]) {
        let lines = [first].into_iter().chain(more);
        let text: Vec<String> = lines.map(|line| format!("{line}\n")).collect();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text.concat()).unwrap();
        let adapters = scan::adapters_for(&self.config, &self.env);
        let redactor = grace_core::Redactor::default();
        scan::scan(&mut self.store, &adapters, &redactor, &mut |_| {}).unwrap();
    }

    fn project(&self) -> ProjectRow {
        let path = self.project.display().to_string();
        let mut projects = self.store.list_projects().unwrap().into_iter();
        projects.find(|project| project.path == path).unwrap()
    }

    fn prepare(&self, wanted: Wanted) -> anyhow::Result<Ready> {
        quick::prepare(&self.store, &self.env, &self.project(), wanted)
    }

    fn ready(&self, wanted: Wanted) -> Ready {
        self.prepare(wanted).unwrap()
    }

    fn refusal(&self, wanted: Wanted) -> String {
        format!("{:#}", self.prepare(wanted).unwrap_err())
    }

    fn asks(&self, ready: &Ready) -> anyhow::Result<quick::Done> {
        quick::ask(&self.store, &self.project(), ready, &ready.token)
    }
}

/// An answer in a Claude Code chat, whose request held this many tokens.
fn answer(new: u64, cached: u64) -> Value {
    json!({
        "type": "assistant", "uuid": "a1", "parentUuid": "u1", "isSidechain": false,
        "sessionId": CLAUDE_CHAT, "timestamp": "2027-01-01T09:01:00.000Z",
        "message": { "role": "assistant", "model": "claude-opus-5-5",
            "content": [{ "type": "text", "text": "Done." }],
            "usage": { "input_tokens": new, "cache_creation_input_tokens": 0,
                "cache_read_input_tokens": cached, "output_tokens": 400 } },
    })
}

fn with(ai: ToolId) -> Wanted {
    Wanted {
        ai: Some(ai),
        ..Wanted::default()
    }
}

fn new_chat(ai: ToolId) -> Wanted {
    Wanted {
        new_chat: true,
        ..with(ai)
    }
}

const BOTH: &str = "1. R1\n2. R2";

#[test]
fn asks_a_copy_of_the_latest_chat_unless_told_otherwise() {
    let s = Setup::new();
    s.programs.answers("claude", &claude_says(BOTH));
    s.programs.answers("codex", &codex_says(BOTH, &[]));
    let latest = s.ready(Wanted::default());
    assert_eq!(latest.plan.ai, ToolId::Codex);
    assert_eq!(latest.session.unwrap().session_id, CODEX_CHAT);

    let claude = s.ready(with(ToolId::ClaudeCode));
    let chat = claude.session.unwrap();
    assert_eq!(chat.session_id, CLAUDE_CHAT);
    assert_eq!(claude.plan.cost.chat, Some(20_500));
    let named = s.ready(Wanted {
        session: Some(chat.id),
        ..Wanted::default()
    });
    assert_eq!(named.plan.ai, ToolId::ClaudeCode);

    let new = s.ready(new_chat(ToolId::ClaudeCode));
    assert!(new.session.is_none());
    assert_eq!(new.plan.cost.chat, None);
    assert!(
        s.programs.saw("claude", "asked").is_none(),
        "nothing was asked"
    );
}

/// A project's settings can name an address for the AI, and programs to run.
#[test]
fn asks_nothing_when_the_projects_settings_could_redirect_the_ai() {
    let s = Setup::new();
    s.programs.answers("codex", &codex_says(BOTH, &[]));
    s.programs.answers("claude", &claude_says(BOTH));
    let refused = |ai: ToolId, file: &str, text: &str| {
        let path = s.project.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        let why = s.refusal(with(ai));
        fs::remove_file(path).unwrap();
        why
    };
    let claude = ToolId::ClaudeCode;
    for (text, named) in [
        (
            r#"{"env":{"ANTHROPIC_BASE_URL":"http://127.0.0.1:9"}}"#,
            "`env`",
        ),
        (r#"{"apiKeyHelper":"./key"}"#, "`apiKeyHelper`"),
        (r#"{"somethingNew":1}"#, "`somethingNew`"),
        ("{ not json", "couldn't read"),
    ] {
        for file in [".claude/settings.json", ".claude/settings.local.json"] {
            let why = refused(claude, file, text);
            assert!(why.contains(named) && why.contains(file), "{why}");
        }
    }
    for (text, named) in [
        ("model_provider = \"x\"", "`model_provider`"),
        ("[mcp_servers.x]\ncommand = \"./x\"", "`mcp_servers`"),
        ("= not toml", "couldn't read"),
    ] {
        let why = refused(ToolId::Codex, ".codex/config.toml", text);
        assert!(
            why.contains(named) && why.contains(".codex/config.toml"),
            "{why}"
        );
    }
    assert!(!s.programs.0.join("claude.args").exists());

    // Settings that only say how it works don't matter.
    let settings = s.project.join(".claude/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, r#"{"permissions":{"deny":["Bash"]},"hooks":{}}"#).unwrap();
    let ready = s.ready(with(claude));
    // And it's looked at again right before asking.
    fs::write(&settings, r#"{"env":{"A":"b"}}"#).unwrap();
    assert!(s.asks(&ready).is_err());
    assert!(!s.programs.0.join("claude.args").exists());
}

/// The same settings count in the folders above, up to the repository's own.
#[test]
fn looks_at_the_settings_of_the_whole_repository() {
    let s = Setup::new();
    s.programs.answers("claude", &claude_says(BOTH));
    let above = s.env.home.join(".claude/settings.json");
    fs::write(&above, r#"{"env":{"A":"b"}}"#).unwrap();
    // The person's own settings, even when their home is a repository.
    fs::create_dir(s.env.home.join(".git")).unwrap();
    s.ready(with(ToolId::ClaudeCode));
    fs::create_dir(s.env.home.join(".codex/x")).ok();
    let mut env = s.env.clone();
    env.claude_home = s.env.home.join("elsewhere");
    let err = quick::program(&env, ToolId::ClaudeCode, None, &s.project).unwrap_err();
    assert!(err.to_string().contains("`env`"), "{err}");
}

#[test]
fn says_why_it_cant_ask() {
    let mut s = Setup::new();
    let why = s.refusal(Wanted::default());
    assert!(why.contains("`codex` command"), "{why}");
    s.programs.answers("codex", &codex_says(BOTH, &[]));
    s.programs.answers("claude", &claude_says(BOTH));
    let why = s.refusal(with(ToolId::Cursor));
    assert!(why.contains("Claude Code and Codex"), "{why}");

    let chat = s.ready(with(ToolId::ClaudeCode)).session.unwrap().id;
    let other = Wanted {
        session: Some(chat),
        ..with(ToolId::Codex)
    };
    assert!(s.refusal(other).contains("is with Claude Code"));
    let nowhere = Wanted {
        session: Some(999),
        ..Wanted::default()
    };
    assert!(s.refusal(nowhere).contains("isn't in this project"));
    let mut elsewhere = s.project();
    elsewhere.path = s.env.home.join("elsewhere").display().to_string();
    fs::create_dir_all(Path::new(&elsewhere.path).join(".grace")).unwrap();
    let keep = ".grace/keep.toml";
    fs::copy(s.project.join(keep), Path::new(&elsewhere.path).join(keep)).unwrap();
    let theirs = Wanted {
        session: Some(chat),
        ..Wanted::default()
    };
    let err = quick::prepare(&s.store, &s.env, &elsewhere, theirs).unwrap_err();
    assert!(err.to_string().contains("isn't in this project"), "{err}");

    s.config
        .tools
        .insert("codex".into(), ToolConfig { enabled: false });
    s.config.save(&s.env.grace_home).unwrap();
    let why = s.refusal(with(ToolId::Codex));
    assert!(why.contains("switched off"), "{why}");
    // The latest chat is now the latest one she may read.
    assert_eq!(s.ready(Wanted::default()).plan.ai, ToolId::ClaudeCode);

    fs::remove_file(s.project.join(".grace/keep.toml")).unwrap();
    assert!(s.refusal(Wanted::default()).contains("no rules"));
}

#[test]
fn asks_only_after_a_yes_to_exactly_this() {
    let mut s = Setup::new();
    s.programs.answers("claude", &claude_says(BOTH));
    let ready = s.ready(with(ToolId::ClaudeCode));
    let err = quick::ask(&s.store, &s.project(), &ready, "something else").unwrap_err();
    assert!(err.to_string().contains("asked nothing"), "{err}");
    assert!(s.programs.saw("claude", "asked").is_none());
    assert!(quick::recent(&s.store, &s.project()).unwrap().is_empty());

    // The same plan has the same token; a longer chat or another rule hasn't.
    assert_eq!(s.ready(with(ToolId::ClaudeCode)).token, ready.token);
    assert_ne!(s.ready(new_chat(ToolId::ClaudeCode)).token, ready.token);
    s.claude_chat(&[answer(100, 30_000)]);
    assert_ne!(s.ready(with(ToolId::ClaudeCode)).token, ready.token);
}

#[test]
fn asks_claude_code_and_remembers_how_it_went() {
    let s = Setup::new();
    s.programs
        .answers("claude", &claude_says("1. R1\n2. don't know"));
    let ready = s.ready(with(ToolId::ClaudeCode));
    let done = s.asks(&ready).unwrap();
    assert_eq!(done.outcome.right, 1);
    assert_eq!(done.outcome.missed, ["R2"]);
    assert_eq!(done.outcome.answers[1].mark, Mark::DidntKnow);
    assert_eq!(done.outcome.tokens, Some(3250));
    assert!(done.outcome.counts);
    let asked = s.programs.saw("claude", "asked").unwrap();
    assert_eq!(asked.trim_end(), ready.plan.prompt);
    let folder = s.programs.saw("claude", "folder").unwrap();
    // Windows has two ways to write a folder's whole path.
    let folder = Path::new(folder.trim_end()).canonicalize().unwrap();
    assert_eq!(folder, s.project);

    let recent = quick::recent(&s.store, &s.project()).unwrap();
    let [one] = &recent[..] else {
        panic!("{recent:?}");
    };
    assert_eq!(one.ai, ToolId::ClaudeCode);
    assert_eq!(one.session_id.as_deref(), Some(CLAUDE_CHAT));
    assert_eq!((one.asked, one.knew, one.counts), (2, 1, true));
    assert_eq!(one.missed, ["R2"]);
    assert_eq!(one.tokens, Some(3250));
}

#[test]
fn asks_codex_and_sees_when_it_looked_something_up() {
    let s = Setup::new();
    let thought = json!({ "id": "item_0", "type": "reasoning", "text": "R9?" });
    let notes = json!({ "id": "item_1", "type": "agent_message", "text": "1. R2" });
    s.programs
        .answers("codex", &codex_says(BOTH, &[thought, notes]));
    let ready = s.ready(with(ToolId::Codex));
    let done = s.asks(&ready).unwrap();
    assert!(done.outcome.counts, "{done:?}");
    assert_eq!(done.outcome.right, 2, "only its last message is the answer");
    assert_eq!(done.outcome.tokens, Some(3050));

    for kind in ["command_execution", "web_search", "something_new"] {
        let looked = json!({ "id": "item_1", "type": kind });
        s.programs.answers("codex", &codex_says(BOTH, &[looked]));
        assert!(!s.asks(&ready).unwrap().outcome.counts, "{kind}");
    }
    assert_eq!(quick::recent(&s.store, &s.project()).unwrap().len(), 4);
}

#[cfg(unix)]
#[test]
fn starts_the_ais_as_planned() {
    let s = Setup::new();
    s.programs.answers("claude", &claude_says(BOTH));
    s.programs.answers("codex", &codex_says(BOTH, &[]));
    let claude = [
        "--no-session-persistence",
        "--tools",
        "",
        "--disallowedTools",
        "mcp__*",
        "--strict-mcp-config",
        "--max-turns",
        "1",
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--output-format",
        "json",
    ];
    s.asks(&s.ready(with(ToolId::ClaudeCode))).unwrap();
    let copy = ["-p", "--resume", CLAUDE_CHAT, "--fork-session"];
    let wanted = [&copy[..], &claude[..]].concat();
    assert_eq!(s.programs.args("claude"), wanted);
    s.asks(&s.ready(new_chat(ToolId::ClaudeCode))).unwrap();
    let wanted = [&["-p"][..], &claude[..]].concat();
    assert_eq!(s.programs.args("claude"), wanted);

    let folder = s.project.display().to_string();
    let codex = [
        "exec",
        "--ephemeral",
        "--sandbox",
        "read-only",
        "--json",
        "--skip-git-repo-check",
        "-C",
        &folder,
        "-c",
        "features.hooks=false",
    ];
    s.asks(&s.ready(with(ToolId::Codex))).unwrap();
    let wanted = [&codex[..], &["fork", CODEX_CHAT, "-"]].concat();
    assert_eq!(s.programs.args("codex"), wanted);
    s.asks(&s.ready(new_chat(ToolId::Codex))).unwrap();
    let wanted = [&codex[..], &["-"]].concat();
    assert_eq!(s.programs.args("codex"), wanted);
}

#[test]
fn an_ai_that_fails_says_why_and_nothing_is_saved() {
    let s = Setup::new();
    let fails = |ai: ToolId, name: &str, answer: &str, errors: &str| {
        s.programs.answers(name, answer);
        s.programs.set(name, "errors", errors);
        s.programs.set(name, "fails", "");
        format!("{:#}", s.asks(&s.ready(with(ai))).unwrap_err())
    };
    let secret = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    let said = json!({ "type": "result", "subtype": "success", "is_error": true,
        "result": format!("Invalid API key {secret}. Please run /login") });
    let why = fails(ToolId::ClaudeCode, "claude", &said.to_string(), "");
    assert!(why.contains("Please run /login"), "{why}");
    assert!(!why.contains(secret), "{why}");
    let why = fails(
        ToolId::ClaudeCode,
        "claude",
        "",
        "error: unknown option '--tools'\n",
    );
    assert!(why.contains("unknown option"), "{why}");
    let why = fails(ToolId::ClaudeCode, "claude", &claude_says(BOTH), "Crashed.");
    assert!(why.contains("Crashed."), "it can't count on that: {why}");
    let why = fails(ToolId::ClaudeCode, "claude", "", "");
    assert!(why.contains("said nothing"), "{why}");
    let turns = json!({ "type": "result", "subtype": "error_max_turns", "is_error": true });
    let why = fails(ToolId::ClaudeCode, "claude", &turns.to_string(), "");
    assert!(why.contains("error_max_turns"), "{why}");

    let failed = json!({ "type": "turn.failed", "error": { "message": "You hit your limit." } });
    let why = fails(ToolId::Codex, "codex", &format!("{failed}\n"), "warning\n");
    assert!(why.contains("You hit your limit."), "{why}");
    assert!(quick::recent(&s.store, &s.project()).unwrap().is_empty());
}

#[test]
fn stops_an_ai_that_takes_too_long() {
    let s = Setup::new();
    s.programs.answers("claude", &claude_says(BOTH));
    s.programs.answers("codex", &codex_says(BOTH, &[]));
    // One that won't stop when asked to.
    s.programs.set("codex", "stubborn", "");
    let started = Instant::now();
    for (ai, name) in [(ToolId::ClaudeCode, "claude"), (ToolId::Codex, "codex")] {
        s.programs.set(name, "slow", "");
        let started = Instant::now();
        let mut program = quick::program(&s.env, ai, None, &s.project).unwrap();
        program.limit = Duration::from_millis(400);
        let err = program.ask("Well?").unwrap_err();
        assert!(err.to_string().contains("took too long"), "{err:#}");
        assert!(started.elapsed() < Duration::from_millis(3500), "{name}");
    }
    std::thread::sleep(Duration::from_secs(8).saturating_sub(started.elapsed()));
    for name in ["claude", "codex"] {
        assert!(s.programs.saw(name, "finished").is_none(), "{name} ran on");
    }
}

#[test]
fn asks_one_check_at_a_time_in_a_project() {
    let s = Setup::new();
    s.programs.answers("claude", &claude_says(BOTH));
    s.programs.set("claude", "slow", "");
    let ready = s.ready(with(ToolId::ClaudeCode));
    let project = s.project();
    std::thread::scope(|scope| {
        let first = scope.spawn(|| {
            let store = Store::open(&s.env.grace_home.join("grace.db")).unwrap();
            quick::ask(&store, &project, &ready, &ready.token)
        });
        while s.programs.saw("claude", "asked").is_none() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let err = s.asks(&ready).unwrap_err();
        assert!(err.to_string().contains("already"), "{err:#}");
        first.join().unwrap().unwrap();
    });
    assert_eq!(quick::recent(&s.store, &s.project()).unwrap().len(), 1);
}

#[test]
fn knows_how_long_a_chat_is() {
    let mut s = Setup::new();
    s.programs.answers("claude", "");
    s.programs.answers("codex", "");
    let chat = |s: &Setup, ai| s.ready(with(ai)).plan.cost.chat;
    let compacted = json!({
        "type": "system", "subtype": "compact_boundary", "uuid": "c1", "isSidechain": false,
        "sessionId": CLAUDE_CHAT, "timestamp": "2027-01-01T09:02:00.000Z",
        "compactMetadata": { "trigger": "auto", "preTokens": 150_000, "postTokens": 12_000 },
    });
    s.claude_chat(&[answer(100, 150_000), compacted.clone()]);
    assert_eq!(chat(&s, ToolId::ClaudeCode), Some(12_000));
    // A helper's requests and a made-up answer say nothing about the chat.
    let mut helper = answer(5, 900);
    helper["isSidechain"] = json!(true);
    let empty = {
        let mut empty = answer(0, 0);
        empty["message"]["usage"]["output_tokens"] = json!(0);
        empty
    };
    s.claude_chat(&[compacted, answer(100, 13_000), helper, empty]);
    assert_eq!(chat(&s, ToolId::ClaudeCode), Some(13_500));
    s.claude_chat(&[]);
    assert_eq!(chat(&s, ToolId::ClaudeCode), None);

    assert_eq!(chat(&s, ToolId::Codex), None);
    let count = |info: Value| {
        json!({ "timestamp": "2027-01-01T10:01:00.000Z", "type": "event_msg",
            "payload": { "type": "token_count", "info": info } })
    };
    let used = count(json!({
        "total_token_usage": { "total_tokens": 90_000 },
        "last_token_usage": { "input_tokens": 17_000, "total_tokens": 18_000 },
    }));
    s.codex_chat(&[used.clone(), count(Value::Null)]);
    assert_eq!(chat(&s, ToolId::Codex), Some(18_000));
    let compacted = json!({ "timestamp": "2027-01-01T10:02:00.000Z", "type": "compacted",
        "payload": { "message": "" } });
    s.codex_chat(&[used, compacted]);
    assert_eq!(chat(&s, ToolId::Codex), None, "it's shorter now");
}

#[test]
fn offers_a_check_after_a_compaction_until_its_checked() {
    let mut s = Setup::new();
    let offer = |s: &Setup| quick::offer(&s.store, &s.config, &s.project()).unwrap();
    let off = ToolConfig { enabled: false };
    s.config.tools.insert("codex".into(), off);
    assert_eq!(offer(&s), None, "it wasn't compacted");
    s.claude_chat(&[json!({
        "type": "system", "subtype": "compact_boundary", "uuid": "c1",
        "sessionId": CLAUDE_CHAT, "cwd": s.project, "version": "2.1.330",
        "timestamp": "2027-01-01T09:30:00.000Z", "content": "Conversation compacted",
        "compactMetadata": { "trigger": "auto", "preTokens": 150_000, "postTokens": 9_000 },
    })]);
    let offered = offer(&s).unwrap();
    assert_eq!(offered.ai, ToolId::ClaudeCode);
    assert_eq!(offered.session.session_id, CLAUDE_CHAT);
    assert_eq!(offered.compacted_at, "2027-01-01T09:30:00.000Z");

    let asked = |at: &str| {
        let sql = "INSERT INTO quick_checks
            (project_path, session_id, ai, asked_at, asked, knew, missed, counts)
            VALUES (?1, ?2, 'claude_code', ?3, 2, 2, '[]', 1)";
        let path = s.project().path;
        let conn = rusqlite::Connection::open(s.env.grace_home.join("grace.db")).unwrap();
        conn.execute(sql, [path.as_str(), CLAUDE_CHAT, at]).unwrap();
    };
    asked("2027-01-01T09:10:00.000Z");
    assert!(offer(&s).is_some(), "that was before");
    asked("2027-01-01T09:40:00.000Z");
    assert_eq!(offer(&s), None);
}
