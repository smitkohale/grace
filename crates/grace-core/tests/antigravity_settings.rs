//! Grace's hooks and server in Antigravity's settings, in the documented
//! format. Nobody has tried them in the real app.

mod common;

use common::Fixture;
use grace_core::ToolId::Antigravity;
use grace_core::antigravity_settings as settings;
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::hook::{self, Reply, antigravity};
use grace_core::hooklog::{self, Decision};
use grace_core::hooks::Hooks;
use grace_core::keep::Keep;
use grace_core::{ask, briefs, changes, checks};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

/// Someone else's server, with a key, laid out in a way of its own.
const SERVERS: &str = "{\n   \"mcpServers\": {\n      \"docs\": { \"command\": \"docs\",   \"args\": [\"a\", \"b\"],\n         \"env\": {\"DOCS_KEY\": \"SENTINEL-KEY-1\"} }\n   }, \"n\": 1.50\n}";
const HOOKS: &str =
    "{\n  \"mine\": { \"Stop\": [{ \"type\": \"command\", \"command\": \"beep\" }] }\n}\n";
const ID: &str = "5b1c0000-0000-4000-8000-000000000001";

struct Setup {
    f: Fixture,
    env: DiscoveryEnv,
    hooks: Hooks,
}

fn setup() -> Setup {
    let f = Fixture::new();
    let home = f.dir.path().join("Test User");
    let env = DiscoveryEnv {
        grace_home: home.join(".grace"),
        path_dirs: vec![],
        local_app_data: None,
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr: ([127, 0, 0, 1], 9).into(),
        opens_links: |_| false,
        home,
    };
    fs::create_dir_all(env.gemini_home.join("config")).unwrap();
    let cli = f.dir.path().join("grace-cli");
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let hooks = Hooks::new(&env, &Config::default(), Some(cli));
    Setup { f, env, hooks }
}

impl Setup {
    fn servers(&self) -> PathBuf {
        self.env.gemini_home.join("config/mcp_config.json")
    }

    fn hooks_file(&self) -> PathBuf {
        settings::hooks_path(&self.env.gemini_home)
    }

    fn undo(&mut self, group: i64) {
        changes::undo_group(&mut self.f.store, &self.env.grace_home, group).unwrap();
    }

    fn let_ask(&mut self, on: bool) -> Option<i64> {
        let made = ask::apply(&mut self.f.store, &self.env, &self.hooks, Antigravity, on);
        assert_eq!(ask::is_on(&self.env, Antigravity).unwrap(), on);
        made.unwrap().group_id
    }

    /// Whether the sentinel is anywhere but in Antigravity's own file.
    fn key_got_out(&self) -> bool {
        let mut folders = vec![self.f.dir.path().to_path_buf()];
        let own = self.servers();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else if path != own {
                    let bytes = fs::read(&path).unwrap();
                    if bytes.windows(8).any(|part| part == b"SENTINEL") {
                        return true;
                    }
                }
            }
        }
        false
    }
}

// --- Grace's server ---

#[test]
fn another_servers_key_is_never_shown_copied_or_moved() {
    let mut s = setup();
    fs::write(s.servers(), SERVERS).unwrap();
    let plan = ask::plan(&s.env, &s.hooks, Antigravity, true).unwrap();
    let shown = serde_json::to_string(&plan).unwrap();
    assert!(
        !shown.contains("SENTINEL") && !shown.contains("docs"),
        "{shown}"
    );
    assert!(
        plan.summary.contains("Not tried in the real app"),
        "{}",
        plan.summary
    );
    assert_eq!(
        fs::read_to_string(s.servers()).unwrap(),
        SERVERS,
        "only shown"
    );

    let group = s.let_ask(true).unwrap();
    let text = fs::read_to_string(s.servers()).unwrap();
    let read: Value = serde_json::from_str(&text).unwrap();
    let entry = &read["mcpServers"]["grace"];
    assert_eq!(entry["args"], json!(["mcp", "antigravity"]));
    assert!(entry["command"].as_str().unwrap().contains("grace"));
    // Every byte that isn't Grace's is where it was.
    let (start, end) = SERVERS.split_once("\n   }, \"n\"").unwrap();
    assert!(text.starts_with(start) && text.ends_with(end), "{text}");
    assert!(!s.key_got_out());

    s.undo(group);
    assert_eq!(fs::read_to_string(s.servers()).unwrap(), SERVERS);
    assert!(!s.key_got_out());

    s.let_ask(true);
    s.let_ask(false);
    assert_eq!(fs::read_to_string(s.servers()).unwrap(), SERVERS);
    assert!(!s.key_got_out());
}

#[test]
fn undo_keeps_what_changed_since() {
    let mut s = setup();
    fs::write(s.servers(), SERVERS).unwrap();
    let group = s.let_ask(true).unwrap();
    let text = fs::read_to_string(s.servers()).unwrap();
    fs::write(s.servers(), text.replace("1.50", "2.50")).unwrap();
    s.undo(group);
    let text = fs::read_to_string(s.servers()).unwrap();
    assert_eq!(text, SERVERS.replace("1.50", "2.50"));
    assert!(!s.key_got_out());
}

#[test]
fn a_file_without_servers_goes_back_to_that() {
    let mut s = setup();
    for text in ["{\n  \"n\": 1\n}\n", "{\"mcpServers\":{}}", ""] {
        fs::write(s.servers(), text).unwrap();
        let group = s.let_ask(true).unwrap();
        s.undo(group);
        assert_eq!(fs::read_to_string(s.servers()).unwrap().trim(), text.trim());
    }
    fs::remove_file(s.servers()).unwrap();
    let group = s.let_ask(true).unwrap();
    s.undo(group);
    assert!(!s.servers().exists());
}

#[test]
fn leaves_what_it_cant_read_or_isnt_its_own() {
    let mut s = setup();
    for text in [
        "{ // a note\n}",
        "[]",
        r#"{"mcpServers": []}"#,
        r#"{"mcpServers": {"grace": {"command": "other", "env": {"K": "SENTINEL"}}}}"#,
    ] {
        fs::write(s.servers(), text).unwrap();
        let tried = ask::apply(&mut s.f.store, &s.env, &s.hooks, Antigravity, true);
        let why = format!("{:#}", tried.unwrap_err());
        assert!(
            why.contains("changed nothing") && !why.contains("SENTINEL"),
            "{why}"
        );
        assert_eq!(fs::read_to_string(s.servers()).unwrap(), text);
    }
}

// --- Its hooks ---

#[test]
fn hooks_are_off_until_a_yes_and_undo_puts_the_file_back() {
    let mut s = setup();
    fs::write(s.hooks_file(), HOOKS).unwrap();
    let home = s.env.gemini_home.clone();
    assert!(!settings::is_on(&home).unwrap());
    let plan = settings::plan(&s.env, &s.hooks, true).unwrap();
    assert!(
        plan.summary.contains("Not tried in the real app"),
        "{}",
        plan.summary
    );
    assert_eq!(plan.changes.len(), 1);
    assert_eq!(fs::read_to_string(s.hooks_file()).unwrap(), HOOKS);

    let made = settings::apply(&mut s.f.store, &s.env, &s.hooks, true).unwrap();
    assert!(settings::is_on(&home).unwrap());
    let text = fs::read_to_string(s.hooks_file()).unwrap();
    let read: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(read["mine"]["Stop"][0]["command"], "beep");
    let check = &read["grace"]["PreToolUse"][0];
    assert!(
        check["matcher"]
            .as_str()
            .unwrap()
            .starts_with("run_command|")
    );
    let command = check["hooks"][0]["command"].as_str().unwrap();
    assert!(
        command.ends_with(" hook antigravity pre-tool-use"),
        "{command}"
    );
    let note = &read["grace"]["PreInvocation"][0];
    assert!(
        note["command"]
            .as_str()
            .unwrap()
            .ends_with(" pre-invocation")
    );
    assert!(
        settings::plan(&s.env, &s.hooks, true)
            .unwrap()
            .changes
            .is_empty()
    );

    s.undo(made.group_id.unwrap());
    assert_eq!(fs::read_to_string(s.hooks_file()).unwrap(), HOOKS);

    settings::apply(&mut s.f.store, &s.env, &s.hooks, true).unwrap();
    settings::apply(&mut s.f.store, &s.env, &s.hooks, false).unwrap();
    assert_eq!(fs::read_to_string(s.hooks_file()).unwrap(), HOOKS);
}

#[test]
fn someone_elses_hooks_by_that_name_stay() {
    let mut s = setup();
    let text = r#"{"grace":{"Stop":[{"type":"command","command":"beep"}]}}"#;
    fs::write(s.hooks_file(), text).unwrap();
    assert!(settings::apply(&mut s.f.store, &s.env, &s.hooks, true).is_err());
    let off = settings::apply(&mut s.f.store, &s.env, &s.hooks, false).unwrap();
    assert!(off.changes.is_empty());
    assert_eq!(fs::read_to_string(s.hooks_file()).unwrap(), text);
}

// --- What the hook answers ---

fn blocked_project(s: &Setup) -> PathBuf {
    let project = s.f.project("Maple & Moss");
    let mut keep = Keep::create(&project, "Maple & Moss");
    let forbid = |kind| checks::Check { kind, block: true };
    keep.add_rule_with_id("R1", "Use pnpm, never npm.", false)
        .unwrap();
    let npm = checks::CheckKind::BashForbid {
        pattern: r"\bnpm install\b".into(),
    };
    keep.set_check("R1", Some(&forbid(npm))).unwrap();
    keep.add_rule_with_id("R2", "Never edit files in migrations/.", false)
        .unwrap();
    let glob = checks::CheckKind::PathForbid {
        glob: "migrations/**".into(),
    };
    keep.set_check("R2", Some(&forbid(glob))).unwrap();
    keep.save().unwrap();
    project
}

fn asked(s: &Setup, input: Value) -> (Reply, String) {
    let reply = antigravity::pre_tool_use(&input, &s.env.grace_home);
    let json = antigravity::reply_json(&reply);
    (reply, json)
}

#[test]
fn refuses_what_a_block_forbids() {
    let s = setup();
    let project = blocked_project(&s);
    let call = |name: &str, args: Value| {
        json!({
            "conversationId": ID, "workspacePaths": [project],
            "transcriptPath": "x", "toolCall": { "name": name, "args": args },
        })
    };
    let (_, json) = asked(
        &s,
        call("run_command", json!({ "CommandLine": "npm install" })),
    );
    let answer: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(
        answer,
        json!({ "decision": "deny", "reason": "R1: Use pnpm, never npm." }),
        "nothing else: an unknown key spoils the answer"
    );
    let file = project.join("migrations/1.sql");
    let (reply, _) = asked(
        &s,
        call("write_file", json!({ "Path": file, "Content": "x" })),
    );
    assert!(matches!(reply, Reply::Deny { rule_id, .. } if rule_id == "R2"));
    // It never says "allow": that could skip the person's own yes.
    let (reply, json) = asked(
        &s,
        call("run_command", json!({ "CommandLine": "pnpm install" })),
    );
    assert_eq!((reply, json.as_str()), (Reply::Allow, "{}"));

    let log = hooklog::read_since(&s.env.grace_home, 0).unwrap();
    let logged: Vec<_> = log.entries.iter().map(|e| (e.ai, e.decision)).collect();
    assert_eq!(
        logged,
        [
            (Antigravity, Decision::Deny),
            (Antigravity, Decision::Deny),
            (Antigravity, Decision::Allow)
        ]
    );
    assert!(log.entries.iter().all(|entry| entry.session_id == ID));
}

/// The guide's exact names are only partly known, so close ones count too.
#[test]
fn reads_folders_and_ids_in_more_than_one_form() {
    let s = setup();
    let project = blocked_project(&s);
    let address = format!(
        "file://{}{}",
        if cfg!(windows) { "/" } else { "" },
        project
            .display()
            .to_string()
            .replace('\\', "/")
            .replace(' ', "%20")
    );
    let args = json!({ "CommandLine": "npm install", "Cwd": project });
    for input in [
        json!({ "workspaceUris": [address], "toolCall": { "name": "run_command", "args": args } }),
        json!({ "toolCall": { "name": "run_command", "args": args.to_string() } }),
        json!({ "cwd": project, "toolCall": { "name": "run_command", "arguments": args },
                "transcriptPath": format!("/x/brain/{ID}/.system_generated/logs/transcript.jsonl") }),
    ] {
        let (reply, _) = asked(&s, input.clone());
        assert!(matches!(reply, Reply::Deny { .. }), "{input}");
    }
    let log = hooklog::read_since(&s.env.grace_home, 0).unwrap();
    assert_eq!(log.entries.last().unwrap().session_id, ID);
}

#[test]
fn says_nothing_about_what_it_cant_read() {
    let s = setup();
    for input in [
        Value::Null,
        json!([]),
        json!({ "toolCall": 1 }),
        json!({ "workspacePaths": 2 }),
    ] {
        let (reply, json) = asked(&s, input);
        assert_eq!((reply, json.as_str()), (Reply::Allow, "{}"));
    }
}

#[test]
fn a_chat_gets_the_note_once() {
    let s = setup();
    let project = s.f.project("Maple & Moss");
    let home = &s.env.grace_home;
    let ask = |id: &str, n: u32| {
        let input =
            json!({ "conversationId": id, "workspacePaths": [project], "invocationNum": n });
        antigravity::reply_json(&antigravity::pre_invocation(&input, home))
    };
    assert_eq!(ask(ID, 0), "{}", "the note is off");
    briefs::write(home, &project, "You were pricing teas.").unwrap();
    let other = "5b1c0000-0000-4000-8000-000000000002";
    let note = ask(other, 0);
    assert_eq!(
        serde_json::from_str::<Value>(&note).unwrap(),
        json!({ "injectSteps": [{ "systemMessage": "You were pricing teas." }] })
    );
    // A chat that was under way when the note was turned on.
    let log = s.f.dir.path().join("transcript.jsonl");
    fs::write(&log, "{\"type\":\"PLANNER_RESPONSE\"}\n").unwrap();
    let old = json!({
        "conversationId": ID, "workspacePaths": [project], "invocationNum": 0,
        "transcriptPath": log,
    });
    let reply = antigravity::pre_invocation(&old, home);
    assert_eq!(antigravity::reply_json(&reply), "{}");
    assert_eq!(ask(other, 1), "{}");
    assert_eq!(ask(other, 0), "{}", "the next turn of the same chat");
}

#[test]
fn the_self_test_needs_graces_own_program() {
    let mut s = setup();
    let project = blocked_project(&s);
    let test =
        |s: &Setup| settings::self_test(&s.env.gemini_home, &project, &s.env.grace_home).unwrap();
    assert!(
        test(&s)
            .iter()
            .all(|one| !one.refused && one.message.contains("isn't in"))
    );
    settings::apply(&mut s.f.store, &s.env, &s.hooks, true).unwrap();
    let text = fs::read_to_string(s.hooks_file()).unwrap();
    let mut read: Value = serde_json::from_str(&text).unwrap();
    read["grace"]["PreToolUse"][0]["hooks"][0]["command"] = "other hook antigravity x".into();
    fs::write(s.hooks_file(), read.to_string()).unwrap();
    assert!(
        test(&s)
            .iter()
            .all(|one| !one.refused && one.message.contains("another program"))
    );
    let _ = hook::find_project(&project);
}
