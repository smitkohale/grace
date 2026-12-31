//! Grace's hook for Codex (M4 Task 7): what Codex 0.180 sends it, and what it
//! answers. Its settings cover every project, so most calls aren't Grace's
//! business.

use grace_core::hook::codex::{pre_tool_use, session_start};
use grace_core::hook::{self, HookInput, Reply, reply_json};
use grace_core::hooklog::{self, Decision, HookLog};
use grace_core::{ToolId, briefs};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// What Grace's checks call the shell that Codex runs commands in.
const SHELL: &str = if cfg!(windows) { "PowerShell" } else { "Bash" };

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

const PRICES: &str = r#"
[[rules]]
id = "R3"
text = "Prices are in rupees."
check = { type = "text_forbid", pattern = '\$\d', block = true }
"#;

struct Setup {
    dir: tempfile::TempDir,
    project: PathBuf,
    grace_home: PathBuf,
}

/// A project at a path with a space and an `&`, with these rules.
fn setup(rules: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Projects").join("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    let head = "version = 1\nproject = \"Maple & Moss\"\n";
    fs::write(project.join(".grace/keep.toml"), format!("{head}{rules}")).unwrap();
    Setup {
        project,
        grace_home: dir.path().join("grace home"),
        dir,
    }
}

impl Setup {
    /// A call as Codex sends it, from a chat in the project.
    fn call(&self, tool: &str, command: &str) -> HookInput {
        self.call_in(&self.project, &self.chat(&self.project), tool, command)
    }

    /// A call that runs in `folder`, from the chat in `file`.
    fn call_in(&self, folder: &Path, file: &Path, tool: &str, command: &str) -> HookInput {
        let sent = json!({
            "session_id": "01a2c6a1-147e-7b52-9948-d2ba24e94770",
            "turn_id": "01a2c6a1-1d0a-7a51-8d6f-0f3a5a1b2c3d",
            "transcript_path": file, "cwd": folder, "hook_event_name": "PreToolUse",
            "model": "gpt-6-luna", "permission_mode": "default", "tool_name": tool,
            "tool_input": { "command": command }, "tool_use_id": "exec-9e148229",
        });
        serde_json::from_value(sent).unwrap()
    }

    /// The file of a chat in `folder`.
    fn chat(&self, folder: &Path) -> PathBuf {
        let file = self.dir.path().join("rollout.jsonl");
        let first = json!({ "type": "session_meta", "payload": { "cwd": folder } });
        let second = json!({ "type": "turn_context", "payload": {} });
        fs::write(&file, format!("{first}\n{second}\n")).unwrap();
        file
    }

    fn ask(&self, tool: &str, command: &str) -> Reply {
        pre_tool_use(&self.call(tool, command), &self.grace_home)
    }

    fn log(&self) -> HookLog {
        hooklog::read_since(&self.grace_home, 0).unwrap()
    }
}

fn patch(lines: &[&str]) -> String {
    format!("*** Begin Patch\n{}\n*** End Patch", lines.join("\n"))
}

fn deny(rule_id: &str, reason: &str, matched: &str) -> Reply {
    Reply::Deny {
        rule_id: rule_id.into(),
        reason: reason.into(),
        matched: matched.into(),
    }
}

/// Codex tells its model that a command was blocked, and why, but not which
/// one: a small program of the model's can hold several.
#[test]
fn refuses_a_command_and_says_which() {
    let s = setup(NPM);
    let reply = s.ask("Bash", "npm install left-pad");
    let reason = "R1: Use pnpm, never npm. (Grace stopped `npm install`.)";
    assert_eq!(reply, deny("R1", reason, "npm install"));
    let out: Value = serde_json::from_str(&reply_json(&reply, "PreToolUse").unwrap()).unwrap();
    assert_eq!(
        out["hookSpecificOutput"]["permissionDecisionReason"],
        reason
    );
    assert_eq!(s.ask("Bash", "pnpm install"), Reply::Allow);

    let log = s.log().entries;
    assert_eq!(log.len(), 2);
    let entry = &log[0];
    assert_eq!((entry.ai, entry.decision), (ToolId::Codex, Decision::Deny));
    assert_eq!(entry.rule_id.as_deref(), Some("R1"));
    assert_eq!(entry.matched.as_deref(), Some("npm install"));
    // As Grace reads the same call from the chat's file.
    assert_eq!(entry.tool, SHELL);
    let read = json!({ "command": "npm install left-pad" });
    assert_eq!(entry.input_hash, hooklog::input_hash(SHELL, &read));
    assert_eq!(entry.tool_use_id.as_deref(), Some("exec-9e148229"));
    assert_eq!(log[1].decision, Decision::Allow);
}

#[test]
fn refuses_an_edit_of_any_file_in_a_patch() {
    let s = setup(MIGRATIONS);
    let edit = patch(&[
        "*** Update File: menu.md",
        "@@",
        "-Chai",
        "+Masala chai",
        "*** Add File: migrations/002.sql",
        "+DROP TABLE teas;",
    ]);
    let refused = deny(
        "R2",
        "R2: Never edit files in migrations/. (Grace stopped an edit to `migrations/002.sql`.)",
        "migrations/002.sql",
    );
    assert_eq!(s.ask("apply_patch", &edit), refused);
    // The same through a shell.
    let typed = format!("apply_patch <<'EOF'\n{edit}\nEOF");
    assert_eq!(s.ask("Bash", &typed), refused);
    let fine = patch(&["*** Update File: menu.md", "@@", "+see migrations/002.sql"]);
    assert_eq!(s.ask("apply_patch", &fine), Reply::Allow);

    let log = s.log().entries;
    assert!(log.iter().all(|entry| entry.tool == "apply_patch"));
    let file = s.project.join("migrations").join("002.sql");
    let read = json!({ "file_path": file, "content": "DROP TABLE teas;" });
    assert_eq!(log[0].input_hash, hooklog::input_hash("apply_patch", &read));
}

/// Taking a dollar price away is fine.
#[test]
fn refuses_an_edit_that_adds_what_a_rule_forbids() {
    let s = setup(PRICES);
    let edit = |price: &str| {
        let added = format!("+Chai {price}");
        patch(&["*** Update File: menu.md", "@@", "-Chai $2", &added])
    };
    let reason = "R3: Prices are in rupees. (Grace stopped an edit that adds `$3` to `menu.md`.)";
    assert_eq!(s.ask("apply_patch", &edit("$3")), deny("R3", reason, "$3"));
    assert_eq!(s.ask("apply_patch", &edit("Rs 40")), Reply::Allow);
}

/// Codex asks before every command in every project.
#[test]
fn leaves_without_a_word_where_nothing_is_blocked() {
    let watched = NPM.replace("block = true", "block = false");
    for rules in ["", &watched] {
        let s = setup(rules);
        assert_eq!(s.ask("Bash", "npm install left-pad"), Reply::Allow);
        assert_eq!(s.log(), HookLog::default());
    }
    let s = setup(NPM);
    let elsewhere = s.dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let call = s.call_in(&elsewhere, &s.chat(&elsewhere), "Bash", "npm install");
    assert_eq!(pre_tool_use(&call, &s.grace_home), Reply::Allow);
    assert_eq!(s.log(), HookLog::default());
    // What Grace has no check for, such as another program's tools.
    let mut call = s.call("mcp__notes__search", "npm install");
    call.tool_input = json!({ "query": "npm install" });
    assert_eq!(pre_tool_use(&call, &s.grace_home), Reply::Allow);
}

#[test]
fn a_broken_rules_file_lets_the_call_through_and_says_so() {
    let s = setup("rules = 7");
    assert_eq!(s.ask("Bash", "npm install"), Reply::Allow);
    let log = s.log().entries;
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].decision, Decision::Error);
    assert!(log[0].error.is_some());
}

/// A command can run in another folder than the chat's. The rules are the ones
/// of the chat, as they are when Grace reads it later.
#[test]
fn the_chats_own_rules_count_wherever_a_command_runs() {
    let s = setup(NPM);
    let elsewhere = s.dir.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let chat = s.chat(&s.project);
    let ask = |file: &Path| {
        let call = s.call_in(&elsewhere, file, "Bash", "npm install");
        matches!(pre_tool_use(&call, &s.grace_home), Reply::Deny { .. })
    };
    assert!(ask(&chat));
    // The chat went on in another folder, some turns ago.
    let mut text = fs::read_to_string(&chat).unwrap();
    let turn = json!({ "type": "turn_context", "payload": { "cwd": elsewhere } });
    let said = json!({ "type": "event_msg", "payload": { "message": "\"turn_context\"" } });
    text += &format!("{turn}\n{said}\n{}\n", "x".repeat(300_000));
    fs::write(&chat, text).unwrap();
    assert!(!ask(&chat));
    // Without the chat's file, Grace has only the command's folder to go by.
    assert!(!ask(&s.dir.path().join("gone.jsonl")));
    let here = |file: &Path| {
        let call = s.call_in(&s.project, file, "Bash", "npm install");
        matches!(pre_tool_use(&call, &s.grace_home), Reply::Deny { .. })
    };
    assert!(here(Path::new("")));
    // So does a chat in a folder without rules, such as the one above.
    assert!(here(&s.chat(s.dir.path())));
    // Another project's rules don't stand in for the chat's own.
    fs::create_dir_all(elsewhere.join(".grace")).unwrap();
    let theirs = format!("version = 1\n{MIGRATIONS}");
    fs::write(elsewhere.join(".grace/keep.toml"), theirs).unwrap();
    assert!(ask(&s.chat(&s.project)));
}

/// Codex's model reads the reason, so a long command doesn't fill it.
#[test]
fn a_long_match_is_cut_in_the_reason() {
    let s = setup(&NPM.replace("install", "install.*"));
    let command = format!("npm install {}", "left-pad ".repeat(500));
    let Reply::Deny { reason, .. } = s.ask("Bash", &command) else {
        panic!("let through");
    };
    assert!(reason.starts_with("R1: Use pnpm, never npm. (Grace stopped `npm install left-pad"));
    assert!(reason.chars().count() < 300, "{}", reason.len());
}

#[test]
fn remembers_what_ran_first_in_each_chat() {
    let s = setup(
        r#"
[[rules]]
id = "R3"
text = "Run pnpm test before git commit."
check = { type = "require_before", first = '\bpnpm test\b', then = '\bgit commit\b', block = true }
"#,
    );
    let commit = "git commit -m \"New menu\"";
    let refused = deny(
        "R3",
        "R3: Run pnpm test before git commit. (Grace stopped `git commit`.)",
        "git commit",
    );
    assert_eq!(s.ask("Bash", commit), refused);
    // A Claude Code session with the same name has notes of its own.
    let theirs = s.call("Bash", "pnpm test");
    assert_eq!(hook::pre_tool_use(&theirs, &s.grace_home), Reply::Allow);
    assert_eq!(s.ask("Bash", commit), refused);
    assert_eq!(s.ask("Bash", "pnpm test"), Reply::Allow);
    assert_eq!(s.ask("Bash", commit), Reply::Allow);
}

#[test]
fn a_chat_starts_with_where_you_left_off() {
    let s = setup(&NPM.replace("text =", "pinned = true\ntext ="));
    let start = |source: &str| {
        let sent = json!({
            "session_id": "01a2c6a1", "transcript_path": null, "cwd": s.project,
            "hook_event_name": "SessionStart", "source": source,
        });
        session_start(&serde_json::from_value(sent).unwrap(), &s.grace_home)
    };
    // Its switch is off in this project.
    assert_eq!(start("startup"), Reply::Allow);
    briefs::write(&s.grace_home, &s.project, "Where you left off: the menu.").unwrap();
    let brief = Reply::Context("Where you left off: the menu.".into());
    for source in ["startup", "resume", "clear"] {
        assert_eq!(start(source), brief, "{source}");
    }
    // A fork has the whole chat already.
    assert_eq!(start("fork"), Reply::Allow);
    let Reply::Context(rules) = start("compact") else {
        panic!("pinned rules go out again");
    };
    assert!(
        rules.contains("- [R1] Use pnpm, never npm.") && !rules.contains("left off"),
        "{rules}"
    );
    let log = s.log().entries;
    assert!(
        log.iter()
            .all(|e| e.ai == ToolId::Codex && e.tool == "SessionStart")
    );
}
