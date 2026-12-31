//! Grace's hook for Claude Code: refusing tool calls for rules with Block on,
//! failing open, re-sending pinned rules after a compaction, and the hook log.

use grace_core::hook::{HookInput, Reply, find_project, pre_tool_use, reply_json, session_start};
use grace_core::hooklog::{self, Decision, Entry, HookLog};
use grace_core::{ToolId, keep, timefmt};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

struct Setup {
    _dir: tempfile::TempDir,
    project: PathBuf,
    grace_home: PathBuf,
}

/// A project at a path with a space and an `&`, with these rules.
fn setup(rules: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let project = dir
        .path()
        .join("Test User")
        .join("Projects")
        .join("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    fs::write(
        project.join(".grace/keep.toml"),
        format!("version = 1\nproject = \"Maple & Moss\"\n{rules}"),
    )
    .unwrap();
    let grace_home = dir.path().join("grace home");
    Setup {
        _dir: dir,
        project,
        grace_home,
    }
}

impl Setup {
    fn call(&self, session: &str, tool: &str, input: Value) -> HookInput {
        HookInput {
            session_id: session.into(),
            transcript_path: None,
            cwd: Some(self.project.clone()),
            hook_event_name: "PreToolUse".into(),
            tool_name: Some(tool.into()),
            tool_input: input,
            tool_use_id: Some(format!("toolu_{tool}")),
            source: None,
        }
    }

    fn log(&self) -> HookLog {
        hooklog::read_since(&self.grace_home, 0).unwrap()
    }
}

fn bash(command: &str) -> Value {
    json!({ "command": command, "description": "run it" })
}

fn deny(rule_id: &str, text: &str, matched: &str) -> Reply {
    Reply::Deny {
        rule_id: rule_id.into(),
        reason: format!("{rule_id}: {text}"),
        matched: matched.into(),
    }
}

const NPM: &str = r#"
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm install\b', block = true }
"#;

const MIGRATIONS: &str = r#"
[[rules]]
id = "R2"
text = "Never edit files in migrations/."
check = { type = "path_forbid", glob = "migrations/**", block = true }
"#;

#[test]
fn denies_a_forbidden_command_in_the_rules_words() {
    let s = setup(NPM);
    for tool in ["Bash", "PowerShell"] {
        let reply = pre_tool_use(
            &s.call("s1", tool, bash("npm install left-pad")),
            &s.grace_home,
        );
        assert_eq!(reply, deny("R1", "Use pnpm, never npm.", "npm install"));
        let out: Value = serde_json::from_str(&reply_json(&reply, "PreToolUse").unwrap()).unwrap();
        assert_eq!(
            out,
            json!({ "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": "R1: Use pnpm, never npm."
            }})
        );
    }
    let log = s.log();
    assert_eq!(log.entries.len(), 2);
    let entry = &log.entries[0];
    assert_eq!(entry.decision, Decision::Deny);
    assert_eq!(entry.rule_id.as_deref(), Some("R1"));
    assert_eq!(entry.matched.as_deref(), Some("npm install"));
    assert_eq!(entry.tool, "Bash");
    assert_eq!(entry.session_id, "s1");
    assert_eq!(entry.tool_use_id.as_deref(), Some("toolu_Bash"));
    assert_eq!(
        entry.input_hash,
        hooklog::input_hash("Bash", &bash("npm install left-pad"))
    );
    assert_eq!(
        entry.project.as_deref(),
        Some(s.project.to_string_lossy().as_ref())
    );
    assert!(entry.ms >= 0.0 && entry.error.is_none());
    assert!(
        timefmt::parse_rfc3339_ms(&entry.ts).is_some(),
        "{}",
        entry.ts
    );
}

#[test]
fn allows_when_no_block_matches() {
    let s = setup(NPM);
    let reply = pre_tool_use(&s.call("s1", "Bash", bash("pnpm install")), &s.grace_home);
    assert_eq!(reply, Reply::Allow);
    assert_eq!(reply_json(&reply, "PreToolUse"), None);
    // A tool the check doesn't look at.
    let read = s.call("s1", "Read", json!({ "file_path": "npm install" }));
    assert_eq!(pre_tool_use(&read, &s.grace_home), Reply::Allow);
    let log = s.log();
    assert_eq!(log.entries.len(), 2);
    assert!(log.entries.iter().all(|e| e.decision == Decision::Allow));
}

#[test]
fn watched_checks_never_block() {
    for rules in [
        NPM.replace("block = true", "block = false"),
        NPM.replace(", block = true", ""),
    ] {
        let s = setup(&rules);
        let reply = pre_tool_use(&s.call("s1", "Bash", bash("npm install")), &s.grace_home);
        assert_eq!(reply, Reply::Allow, "{rules}");
    }
}

#[test]
fn finds_the_project_from_a_subfolder() {
    let s = setup(NPM);
    let deep = s.project.join("src").join("deep");
    fs::create_dir_all(&deep).unwrap();
    assert_eq!(find_project(&deep), Some(s.project.clone()));
    assert_eq!(find_project(&s.project), Some(s.project.clone()));
    let mut input = s.call("s1", "Bash", bash("npm install"));
    input.cwd = Some(deep);
    assert_eq!(
        pre_tool_use(&input, &s.grace_home),
        deny("R1", "Use pnpm, never npm.", "npm install")
    );
}

#[test]
fn no_rules_file_means_allow() {
    let s = setup(NPM);
    let elsewhere = s.grace_home.with_file_name("Elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    assert_eq!(find_project(&elsewhere), None);
    let mut input = s.call("s1", "Bash", bash("npm install"));
    input.cwd = Some(elsewhere);
    assert_eq!(pre_tool_use(&input, &s.grace_home), Reply::Allow);
    input.cwd = None;
    assert_eq!(pre_tool_use(&input, &s.grace_home), Reply::Allow);
    let log = s.log();
    assert_eq!(log.entries.len(), 2);
    for entry in &log.entries {
        assert_eq!(entry.decision, Decision::Allow);
        assert_eq!(
            (entry.project.as_deref(), entry.error.as_deref()),
            (None, None)
        );
    }
}

#[test]
fn a_broken_rules_file_fails_open_and_logs() {
    let s = setup(&NPM.replace(r"\bnpm install\b", "(npm"));
    let input = s.call("s1", "Bash", bash("npm install"));
    assert_eq!(pre_tool_use(&input, &s.grace_home), Reply::Allow);
    fs::write(s.project.join(".grace/keep.toml"), "this = = isn't TOML").unwrap();
    assert_eq!(pre_tool_use(&input, &s.grace_home), Reply::Allow);

    let log = s.log();
    assert_eq!(log.entries.len(), 2);
    assert!(log.entries.iter().all(|e| e.decision == Decision::Error));
    let pattern = log.entries[0].error.as_deref().unwrap();
    assert!(
        pattern.contains("R1") && pattern.contains("(npm"),
        "{pattern}"
    );
    let toml = log.entries[1].error.as_deref().unwrap();
    assert!(toml.contains("valid TOML"), "{toml}");
}

#[test]
fn windows_path_with_spaces_is_blocked() {
    let s = setup(MIGRATIONS);
    let native = s
        .project
        .join("migrations")
        .join("001.sql")
        .to_string_lossy()
        .into_owned();
    for path in [native.clone(), native.replace('\\', "/")] {
        let edit = json!({ "file_path": path, "old_string": "a", "new_string": "b", "replace_all": false });
        assert_eq!(
            pre_tool_use(&s.call("s1", "Edit", edit), &s.grace_home),
            deny(
                "R2",
                "Never edit files in migrations/.",
                "migrations/001.sql"
            ),
            "{path}"
        );
    }
    let elsewhere = s.project.join("src").join("migrations.rs");
    let write = json!({ "file_path": elsewhere, "content": "x" });
    assert_eq!(
        pre_tool_use(&s.call("s1", "Write", write), &s.grace_home),
        Reply::Allow
    );
}

#[test]
fn require_before_remembers_per_session() {
    let s = setup(
        r#"
[[rules]]
id = "R3"
text = "Run pnpm test before git commit."
check = { type = "require_before", first = '\bpnpm test\b', then = '\bgit commit\b', block = true }
"#,
    );
    let run = |session: &str, command: &str| {
        pre_tool_use(&s.call(session, "Bash", bash(command)), &s.grace_home)
    };
    let refused = deny("R3", "Run pnpm test before git commit.", "git commit");
    assert_eq!(run("one", "git commit -m first"), refused);
    assert_eq!(run("one", "pnpm test"), Reply::Allow);
    assert_eq!(run("one", "git commit -m second"), Reply::Allow);
    assert_eq!(run("one", "git commit -m third"), refused);
    // Another session starts fresh, and its notes don't touch the first one's.
    assert_eq!(run("two", "pnpm test"), Reply::Allow);
    assert_eq!(run("one", "git commit -m fourth"), refused);
    assert_eq!(run("two", "git commit -m mine"), Reply::Allow);

    let notes = s.grace_home.join("state").join("claude-code-one.json");
    let notes: Value = serde_json::from_str(&fs::read_to_string(notes).unwrap()).unwrap();
    assert_eq!(notes, json!({ "R3": { "first_seen": false } }));
    // The session ID is cut down to a safe file name.
    assert_eq!(run("../odd id", "pnpm test"), Reply::Allow);
    assert!(s.grace_home.join("state/claude-code-oddid.json").is_file());
}

#[test]
fn edits_in_between_keep_what_ran_first() {
    let s = setup(
        r#"
[[rules]]
id = "R3"
text = "Run pnpm test before git commit."
check = { type = "require_before", first = '\bpnpm test\b', then = '\bgit commit\b', block = true }
"#,
    );
    let run = |tool: &str, input: Value| pre_tool_use(&s.call("one", tool, input), &s.grace_home);
    assert_eq!(run("Bash", bash("pnpm test")), Reply::Allow);
    let file = s.project.join("src").join("app.js");
    let edit = json!({ "file_path": file, "old_string": "a", "new_string": "b" });
    assert_eq!(run("Edit", edit), Reply::Allow);
    assert_eq!(run("Bash", bash("git commit -m tested")), Reply::Allow);
}

#[test]
fn huge_write_content_is_checked() {
    let s = setup(
        r#"
[[rules]]
id = "R4"
text = "Don't leave console.log in code."
check = { type = "text_forbid", pattern = 'console\.log', block = true }
"#,
    );
    let file = s.project.join("src").join("app.js");
    let clean = "let x = 1;\n".repeat(5 * 1024 * 1024 / 11);
    let dirty = format!("{clean}console.log(x);\n");
    let write = |content: &str| {
        s.call(
            "s1",
            "Write",
            json!({ "file_path": file, "content": content }),
        )
    };
    assert_eq!(
        pre_tool_use(&write(&dirty), &s.grace_home),
        deny("R4", "Don't leave console.log in code.", "console.log")
    );
    assert_eq!(pre_tool_use(&write(&clean), &s.grace_home), Reply::Allow);
}

#[test]
fn session_start_resends_pinned_rules_after_compaction() {
    let s = setup(
        r#"
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
[[rules]]
id = "R2"
text = "Never edit files in migrations/."
pinned = true
"#,
    );
    let start = |source: &str| HookInput {
        session_id: "s1".into(),
        cwd: Some(s.project.clone()),
        hook_event_name: "SessionStart".into(),
        source: Some(source.into()),
        ..HookInput::default()
    };
    let block = format!(
        "{}\n## Project rules\n- [R2] Never edit files in migrations/.\n{}",
        keep::BLOCK_BEGIN,
        keep::BLOCK_END
    );
    let reply = session_start(&start("compact"), &s.grace_home);
    assert_eq!(reply, Reply::Context(block.clone()));
    let out: Value = serde_json::from_str(&reply_json(&reply, "SessionStart").unwrap()).unwrap();
    assert_eq!(
        out,
        json!({ "hookSpecificOutput": { "hookEventName": "SessionStart", "additionalContext": block } })
    );
    for source in ["startup", "resume", "clear"] {
        assert_eq!(session_start(&start(source), &s.grace_home), Reply::Allow);
    }
    // With nothing pinned there's nothing to send.
    fs::write(
        s.project.join(".grace/keep.toml"),
        format!("version = 1\n{NPM}"),
    )
    .unwrap();
    assert_eq!(
        session_start(&start("compact"), &s.grace_home),
        Reply::Allow
    );
    let decisions: Vec<Decision> = s.log().entries.iter().map(|e| e.decision).collect();
    assert_eq!(decisions[0], Decision::Context);
}

#[test]
fn log_entries_are_redacted_and_pruned() {
    let s = setup(
        r#"
[[rules]]
id = "R5"
text = "Never put API keys in commands."
check = { type = "bash_forbid", pattern = 'x-api-key: \S+', block = true }
"#,
    );
    let (logs, state) = (s.grace_home.join("logs"), s.grace_home.join("state"));
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&state).unwrap();
    let day = |days_ago: i64| {
        timefmt::format_rfc3339_ms(timefmt::now_ms() - days_ago * 86_400_000)[..10].to_string()
    };
    let old_log = logs.join(format!("hooks-{}.jsonl", day(40)));
    let recent_log = logs.join(format!("hooks-{}.jsonl", day(10)));
    let (old_note, new_note) = (
        state.join("claude-code-old.json"),
        state.join("claude-code-new.json"),
    );
    for file in [&old_log, &recent_log, &old_note, &new_note] {
        fs::write(file, "").unwrap();
    }
    fs::File::options()
        .write(true)
        .open(&old_note)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(40 * 86_400))
        .unwrap();

    let secret = "sk-ant-api03-AbCdEf0123456789_xyzXYZ-0123456789abcdef";
    let command = format!("curl -H 'x-api-key: {secret}' https://api.example.test");
    let reply = pre_tool_use(&s.call("s1", "Bash", bash(&command)), &s.grace_home);
    assert!(matches!(reply, Reply::Deny { .. }), "{reply:?}");

    let today = fs::read_to_string(logs.join(format!("hooks-{}.jsonl", day(0)))).unwrap();
    assert!(!today.contains("sk-ant-api03"), "{today}");
    assert!(today.contains("[redacted:"), "{today}");
    assert!(!old_log.exists() && !old_note.exists());
    assert!(recent_log.exists() && new_note.exists());
}

#[test]
fn input_hash_ignores_key_order() {
    let a: Value = serde_json::from_str(
        r#"{"command":"npm install","description":"x","nested":{"b":1,"a":[1,{"d":2,"c":3}]}}"#,
    )
    .unwrap();
    let b: Value = serde_json::from_str(
        r#"{"nested":{"a":[1,{"c":3,"d":2}],"b":1},"description":"x","command":"npm install"}"#,
    )
    .unwrap();
    let hash = hooklog::input_hash("Bash", &a);
    assert_eq!(hash, hooklog::input_hash("Bash", &b));
    assert_eq!(hash.len(), 16);
    assert_ne!(hash, hooklog::input_hash("PowerShell", &a));
    assert_ne!(
        hash,
        hooklog::input_hash("Bash", &json!({ "command": "npm install" }))
    );
}

fn entry(n: u32, session: &str, project: &str, decision: Decision) -> Entry {
    Entry {
        ai: ToolId::ClaudeCode,
        ts: timefmt::now_rfc3339(),
        project: Some(project.into()),
        session_id: session.into(),
        tool_use_id: Some(format!("toolu_{n}")),
        input_hash: format!("{n:016x}"),
        tool: "Bash".into(),
        decision,
        rule_id: (decision == Decision::Deny).then(|| "R1".into()),
        matched: None,
        ms: 1.5,
        error: None,
    }
}

#[test]
fn the_log_reads_back_past_a_torn_line() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("grace home");
    hooklog::append(&home, &entry(1, "s1", "P", Decision::Deny)).unwrap();
    // Two hook runs writing at once tore a line like this in the M2 spike.
    let file = fs::read_dir(home.join("logs"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut text = fs::read_to_string(&file).unwrap();
    text.push_str("{{\"decision\":\"deny\",\"decision\n:1084,\"variant\":\"A1\"}\n");
    fs::write(&file, text).unwrap();
    hooklog::append(&home, &entry(2, "s1", "P", Decision::Allow)).unwrap();

    let log = hooklog::read_since(&home, 0).unwrap();
    assert_eq!(log.entries.len(), 2);
    assert_eq!(log.unreadable, 2);
    assert!(
        hooklog::read_since(&home, timefmt::now_ms() + 60_000)
            .unwrap()
            .entries
            .is_empty()
    );
}

#[test]
fn old_logs_and_notes_go_after_a_month() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("grace home");
    let (logs, notes) = (hooklog::logs_dir(&home), hooklog::state_dir(&home));
    fs::create_dir_all(&logs).unwrap();
    fs::create_dir_all(&notes).unwrap();
    fs::write(logs.join("hooks-2026-01-01.jsonl"), "").unwrap();
    let long_ago = SystemTime::now() - Duration::from_secs(40 * 24 * 60 * 60);
    for name in [
        "claude-code-s1.json",
        "codex-s2.json",
        "codex-s3.json",
        "mine.json",
    ] {
        let file = File::create(notes.join(name)).unwrap();
        if name != "codex-s3.json" {
            file.set_modified(long_ago).unwrap();
        }
    }
    hooklog::append(&home, &entry(1, "s3", "P", Decision::Allow)).unwrap();
    assert!(!logs.join("hooks-2026-01-01.jsonl").exists());
    let mut left: Vec<_> = fs::read_dir(&notes)
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["codex-s3.json", "mine.json"]);
}

#[test]
fn a_call_is_found_by_its_id_or_its_input() {
    let log = HookLog {
        entries: vec![
            entry(1, "s1", "P", Decision::Deny),
            entry(2, "s1", "P", Decision::Allow),
        ],
        unreadable: 0,
    };
    let found = |session, id: Option<&str>, hash: &str| {
        log.find(session, id, hash)
            .and_then(|e| e.tool_use_id.clone())
    };
    let hash_2 = format!("{:016x}", 2);
    assert_eq!(found("s1", Some("toolu_1"), "none"), Some("toolu_1".into()));
    assert_eq!(found("s1", None, &hash_2), Some("toolu_2".into()));
    assert_eq!(
        found("s1", Some("toolu_9"), &hash_2),
        Some("toolu_2".into())
    );
    assert_eq!(found("s2", Some("toolu_1"), &hash_2), None);
}

#[test]
fn blocks_are_counted_per_project_and_rule() {
    let project = r"C:\Users\Test User\Projects\Maple & Moss";
    let log = HookLog {
        entries: vec![
            entry(1, "s1", project, Decision::Deny),
            entry(2, "s2", project, Decision::Deny),
            entry(3, "s2", project, Decision::Allow),
            entry(
                4,
                "s3",
                r"C:\Users\Test User\Projects\Other",
                Decision::Deny,
            ),
        ],
        unreadable: 0,
    };
    assert_eq!(log.blocked(project, "R1", 0), 2);
    assert_eq!(log.blocked(project, "R2", 0), 0);
    assert_eq!(log.blocked(project, "R1", timefmt::now_ms() + 60_000), 0);
    // The same folder written another way.
    let slashes = format!("{}/", project.replace('\\', "/"));
    assert_eq!(log.blocked(&slashes, "R1", 0), 2);
    if cfg!(windows) {
        assert_eq!(log.blocked(&project.to_lowercase(), "R1", 0), 2);
    }
}
