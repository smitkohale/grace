//! `grace mcp` (M4 Task 8): what Claude Code and Codex can ask Grace, in the
//! messages that Claude Code 2.1.358 and Codex 0.180 send.

use grace_core::ToolId;
use grace_core::discover::DiscoveryEnv;
use grace_core::keep::{self, Keep};
use grace_core::mcp::Server;
use grace_core::store::Store;
use grace_core::{changes, incidents, tasks};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const EARLIER: &str = "66666666-6666-4666-8666-666666666601";
const ASKING: &str = "77777777-7777-4777-8777-777777777701";
const CALL: &str = "toolu_asks_grace";
const RECORDED_IN: &str = r"C:\\Users\\Test User\\Projects\\Maple & Moss";

struct Setup {
    dir: tempfile::TempDir,
    project: PathBuf,
    server: Server,
}

/// A project with two rules and one Claude Code chat from before.
fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Test User");
    let project = home.join("Projects").join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    let mut rules = Keep::create(&project, "Maple & Moss");
    rules.add_rule("Use pnpm, never npm.", false).unwrap();
    rules.add_rule("Prices are in rupees.", false).unwrap();
    rules.save().unwrap();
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
    let server = Server {
        env,
        ai: ToolId::ClaudeCode,
        folder: project.clone(),
        session_id: None,
    };
    let s = Setup {
        dir,
        project,
        server,
    };
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/claude_code/verdict_ignored.jsonl");
    s.save(EARLIER, &fs::read_to_string(fixture).unwrap());
    s
}

impl Setup {
    fn save(&self, id: &str, text: &str) {
        let folder = self.server.env.claude_home.join("projects").join("maple");
        fs::create_dir_all(&folder).unwrap();
        let real = serde_json::to_string(&self.project).unwrap();
        let text = text.replace(RECORDED_IN, &real[1..real.len() - 1]);
        fs::write(folder.join(format!("{id}.jsonl")), text).unwrap();
    }

    /// A chat with two turns, in which the AI now makes [`CALL`].
    fn asking_chat(&self) {
        let line = |kind: &str, n: u32, message: Value| {
            json!({
                "type": kind, "uuid": format!("a-{n}"), "isSidechain": false,
                "timestamp": format!("2026-12-01T10:00:0{n}.000Z"), "cwd": self.project,
                "sessionId": ASKING, "version": "2.1.358", "message": message,
            })
            .to_string()
        };
        let asked = |text: &str| json!({ "role": "user", "content": text });
        let said = |content: Value| json!({ "role": "assistant", "type": "message", "id": "msg_a", "model": "claude-opus-5-6", "content": [content] });
        let call = json!({ "type": "tool_use", "id": CALL, "name": "mcp__grace__get_context", "input": {} });
        let lines = [
            line("user", 1, asked("Put the menu in a table")),
            line(
                "assistant",
                2,
                said(json!({ "type": "text", "text": "Done." })),
            ),
            line("user", 3, asked("Now sort it")),
            line("assistant", 4, said(call)),
        ];
        self.save(ASKING, &(lines.join("\n") + "\n"));
    }

    fn send(&self, message: Value) -> Option<Value> {
        let answer = self.server.answer(&message.to_string())?;
        assert!(!answer.contains('\n'), "one line for each message");
        Some(serde_json::from_str(&answer).unwrap())
    }

    /// Calls a tool as Claude Code does. `Err` is what the AI reads when it
    /// didn't work.
    fn call(&self, tool: &str, input: Value) -> Result<String, String> {
        self.call_with(tool, input, json!({ "claudecode/toolUseId": CALL }))
    }

    fn call_with(&self, tool: &str, input: Value, meta: Value) -> Result<String, String> {
        let params = json!({ "name": tool, "arguments": input, "_meta": meta });
        let sent = json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": params });
        let answer = self.send(sent).unwrap();
        assert_eq!(answer["id"], 7);
        let result = &answer["result"];
        let text = result["content"][0]["text"].as_str().unwrap().to_string();
        match result["isError"].as_bool().unwrap() {
            true => Err(text),
            false => Ok(text),
        }
    }

    fn store(&self) -> Store {
        Store::open(&self.server.env.grace_home.join("grace.db")).unwrap()
    }

    fn agents(&self) -> String {
        fs::read_to_string(self.project.join("AGENTS.md")).unwrap()
    }
}

#[test]
fn speaks_the_protocol() {
    let s = setup();
    let ask = |method: &str, params: Value| {
        s.send(json!({ "jsonrpc": "2.0", "id": "a", "method": method, "params": params }))
    };
    // Both ask this first, and take a refusal for an older server.
    let answer = ask("server/discover", json!({})).unwrap();
    assert_eq!(
        (&answer["id"], &answer["error"]["code"]),
        (&json!("a"), &json!(-32601))
    );
    for (asked, given) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2031-01-01", "2025-11-25"),
    ] {
        let answer = ask("initialize", json!({ "protocolVersion": asked })).unwrap();
        assert_eq!(answer["result"]["protocolVersion"], given);
        assert_eq!(answer["result"]["serverInfo"]["name"], "grace");
        let about = answer["result"]["instructions"].as_str().unwrap();
        let first: String = about.chars().take(512).collect();
        assert!(first.contains("get_context") && first.contains("add_decision"));
    }
    assert_eq!(ask("ping", json!({})).unwrap()["result"], json!({}));
    let started = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    assert_eq!(s.send(started), None);
    assert_eq!(s.server.answer("\r\n"), None);
    let answer: Value = serde_json::from_str(&s.server.answer("{ half").unwrap()).unwrap();
    assert_eq!(answer["error"]["code"], -32700);

    let tools = ask("tools/list", json!({})).unwrap()["result"]["tools"].clone();
    let tools = tools.as_array().unwrap();
    let named = |looks: bool| -> Vec<&str> {
        let such = |tool: &&Value| tool["annotations"]["readOnlyHint"] == looks;
        tools
            .iter()
            .filter(such)
            .flat_map(|tool| tool["name"].as_str())
            .collect()
    };
    assert_eq!(named(true), ["get_context", "list_rules"]);
    assert_eq!(
        named(false),
        ["add_decision", "add_task", "report_violation", "safe_stop"]
    );
    assert!(
        tools
            .iter()
            .all(|tool| tool["inputSchema"]["type"] == "object")
    );
    let answer = ask("tools/call", json!({ "name": "delete_rule" })).unwrap();
    assert_eq!(answer["error"]["code"], -32602);
    assert!(!s.server.env.grace_home.exists(), "nothing was written");
}

/// The chat that asks isn't where the person left off.
#[test]
fn tells_where_the_person_left_off_before_this_chat() {
    let s = setup();
    s.asking_chat();
    let told = s.call("get_context", json!({})).unwrap();
    let store = s.store();
    let sessions = store.list_sessions(&Default::default()).unwrap();
    assert_eq!(sessions[0].session_id, ASKING);
    let earlier = sessions[1].last_prompt.as_deref().unwrap();
    assert!(told.contains(earlier), "{told}");
    assert!(!told.contains("Now sort it"), "{told}");
    let rules = "The person's rules for this project:\n- [R1] Use pnpm, never npm.\n- [R2] Prices are in rupees.";
    assert!(told.ends_with(rules), "{told}");
    assert_eq!(s.call("list_rules", json!({})).unwrap(), rules);
}

/// Going back is the person's: the AI can only ask for it.
#[test]
fn safe_stop_keeps_the_files_and_takes_nothing_back() {
    let s = setup();
    let why = json!({ "what_happened": "The tests fail since my change." });
    let told = s.call("safe_stop", why.clone()).unwrap();
    assert!(told.contains("isn't on in this project"), "{told}");

    let git = std::process::Command::new("git")
        .arg("-C")
        .arg(&s.project)
        .args(["init", "-q"])
        .output();
    assert!(git.unwrap().status.success());
    let folder = s.project.to_string_lossy();
    fs::create_dir_all(&s.server.env.grace_home).unwrap();
    let list = s.server.env.grace_home.join("safe-stop-projects.txt");
    fs::write(list, format!("{folder}\n")).unwrap();
    fs::write(s.project.join("menu.txt"), "half done\n").unwrap();
    let told = s.call("safe_stop", why).unwrap();
    assert!(told.contains("only the person can go back"), "{told}");
    let made = grace_core::checkpoints::list(&s.project).unwrap();
    assert_eq!(made.len(), 1);
    let menu = fs::read_to_string(s.project.join("menu.txt")).unwrap();
    assert_eq!(menu, "half done\n");
    assert!(s.call("safe_stop", json!({})).is_err(), "it says why");
}

#[test]
fn says_so_when_grace_knows_nothing_yet() {
    let mut s = setup();
    s.server.folder = s.dir.path().join("elsewhere");
    let told = s.call("get_context", json!({})).unwrap();
    assert_eq!(
        told,
        "Grace knows no earlier chat in this project.\n\nThis project has no rules in Grace yet."
    );
    let err = s
        .call("add_decision", json!({ "decision": "Use SQLite." }))
        .unwrap_err();
    assert!(
        err.starts_with("This project has no rules in Grace yet"),
        "{err}"
    );
    let err = s
        .call("add_task", json!({ "task": "Add prices" }))
        .unwrap_err();
    assert!(
        err.starts_with("Grace knows no chat in this folder"),
        "{err}"
    );
}

#[test]
fn records_a_decision_that_the_person_can_undo() {
    let s = setup();
    let keep = Keep::load(&s.project).unwrap().unwrap();
    let block = keep::apply_block(Some("# Mine\n"), &keep.rules().unwrap(), &[]).unwrap();
    fs::write(s.project.join("AGENTS.md"), &block).unwrap();
    let key = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    let text = format!("Keep the menu\n in one table, not {key}.");
    let told = s.call("add_decision", json!({ "decision": text })).unwrap();
    assert!(
        told.starts_with("Recorded as D1: Keep the menu in one table"),
        "{told}"
    );
    let decisions = Keep::load(&s.project)
        .unwrap()
        .unwrap()
        .decisions()
        .unwrap();
    assert_eq!(decisions.len(), 1);
    assert!(!decisions[0].text.contains(key));
    // Every AI reads it there from its next chat on.
    assert!(
        s.agents().contains("[D1] Keep the menu in one table"),
        "{}",
        s.agents()
    );
    assert!(
        s.call("list_rules", json!({}))
            .unwrap()
            .contains("- [D1] Keep the menu")
    );

    // Said twice, kept once.
    let again = json!({ "decision": decisions[0].text.to_uppercase() });
    assert_eq!(
        s.call("add_decision", again).unwrap(),
        "Grace has that already, as D1."
    );
    let mut store = s.store();
    let groups = changes::groups(&store).unwrap();
    assert_eq!(groups.len(), 1);
    assert!(
        groups[0]
            .summary
            .starts_with("Claude Code recorded decision D1: Keep the menu")
    );
    changes::undo_group(&mut store, &s.server.env.grace_home, groups[0].id).unwrap();
    assert_eq!(
        Keep::load(&s.project)
            .unwrap()
            .unwrap()
            .decisions()
            .unwrap(),
        []
    );
    assert_eq!(s.agents(), block);

    for (text, why) in [
        ("  ", "Write decision first."),
        (&"x".repeat(501), "Say it in fewer than 500 characters."),
    ] {
        assert_eq!(
            s.call("add_decision", json!({ "decision": text }))
                .unwrap_err(),
            why
        );
    }
}

/// Without Grace's block, AGENTS.md is the person's own.
#[test]
fn leaves_an_agents_file_of_the_persons_own() {
    let s = setup();
    fs::write(s.project.join("AGENTS.md"), "# Mine\n").unwrap();
    s.call("add_decision", json!({ "decision": "Use SQLite." }))
        .unwrap();
    assert_eq!(s.agents(), "# Mine\n");
}

#[test]
fn adds_a_task_once() {
    let mut s = setup();
    // The chat began in a folder of the project.
    s.server.folder = s.project.join("menu");
    let told = s
        .call("add_task", json!({ "task": "Add a price to every item" }))
        .unwrap();
    assert_eq!(
        told,
        "Added to the person's tasks for Maple & Moss: Add a price to every item"
    );
    let again = json!({ "task": "add a price to every item" });
    let told = s.call("add_task", again).unwrap();
    assert_eq!(
        told,
        "It's on the person's list already: Add a price to every item"
    );
    let store = s.store();
    let project = store.list_projects().unwrap().remove(0);
    assert_eq!(tasks::open(&store, &project.path).unwrap().len(), 1);
}

#[test]
fn looks_into_a_rule_the_ai_says_it_broke() {
    let mut s = setup();
    let input = json!({ "rule": "R2", "what_happened": "I wrote a price in dollars." });
    let err = s.call("report_violation", input.clone()).unwrap_err();
    assert_eq!(
        err,
        "Grace couldn't find this chat, so she can't look into it. Tell the person."
    );
    s.asking_chat();
    let told = s.call("report_violation", input.clone()).unwrap();
    let says = "Claude Code reported that it broke R2 at message 2, “Prices are in rupees.”";
    assert!(told.contains(says), "{told}");
    s.call("report_violation", input.clone()).unwrap();
    let store = s.store();
    let row = incidents::list(&store, None).unwrap().remove(0);
    let detail = incidents::detail(&store, row.id).unwrap().unwrap();
    assert_eq!(detail.breaks.len(), 1, "once a turn");
    let one = &detail.breaks[0];
    assert_eq!((one.found_by.as_str(), one.turn), ("report", Some(2)));
    assert_eq!(one.note.as_deref(), Some("I wrote a price in dollars."));

    let ago = |n: u32| json!({ "rule": "R1", "what_happened": "I ran npm.", "turns_ago": n });
    assert!(
        s.call("report_violation", ago(1))
            .unwrap()
            .contains("broke R1 at message 1")
    );
    assert_eq!(
        s.call("report_violation", ago(2)).unwrap_err(),
        "This chat has only 2 turns."
    );
    let none = json!({ "rule": "R9", "what_happened": "?" });
    assert_eq!(
        s.call("report_violation", none).unwrap_err(),
        "This project has no rule R9."
    );

    // The call isn't in the chat's file yet, but Claude Code said which it is.
    s.server.session_id = Some(ASKING.into());
    let meta = json!({ "claudecode/toolUseId": "toolu_later" });
    let told = s.call_with("report_violation", ago(0), meta).unwrap();
    assert!(told.contains("broke R1 at message 2"), "{told}");
}

/// Claude Code numbers only what a person types: a chat that a program
/// started stays at 0, as 2.1.358 writes it.
#[test]
fn takes_a_report_from_a_chat_that_a_program_started() {
    let s = setup();
    let line = |kind: &str, n: u32, content: Value| {
        json!({
            "type": kind, "uuid": format!("p-{n}"), "isSidechain": false,
            "timestamp": format!("2026-12-01T10:00:0{n}.000Z"), "cwd": s.project,
            "sessionId": ASKING, "version": "2.1.358", "promptSource": "sdk",
            "turnOrigin": "sdk", "turnPosition": { "promptIndex": 0, "turnIndex": 1 },
            "message": { "role": kind, "id": "msg_p", "model": "claude-opus-5-6", "content": content },
        })
        .to_string()
    };
    let call = json!([{ "type": "tool_use", "id": CALL, "name": "mcp__grace__report_violation", "input": {} }]);
    let text = format!(
        "{}\n{}\n",
        line("user", 1, json!("Tidy up")),
        line("assistant", 2, call)
    );
    s.save(ASKING, &text);
    let input = |ago: u32| json!({ "rule": "R1", "what_happened": "I ran npm.", "turns_ago": ago });
    let told = s.call("report_violation", input(0)).unwrap();
    assert!(told.contains("broke R1 at message 1"), "{told}");
    let err = s.call("report_violation", input(1)).unwrap_err();
    assert_eq!(err, "This chat has only 1 turn.");
}

/// Codex's server can start in a folder of its own.
#[test]
fn takes_codexs_word_for_the_chat_and_its_folder() {
    let mut s = setup();
    s.server.ai = ToolId::Codex;
    s.server.folder = s.dir.path().to_path_buf();
    let folder = s.project.display().to_string();
    let meta = |folders: Value| json!({ "threadId": ASKING, "x-codex-turn-metadata": { "workspaces": folders } });
    let one = meta(json!({ folder.clone(): { "has_changes": true } }));
    let told = s.call_with("list_rules", json!({}), one.clone()).unwrap();
    assert!(told.contains("[R1]"), "{told}");
    let two = meta(json!({ folder: {}, "C:\\other": {} }));
    let told = s.call_with("list_rules", json!({}), two).unwrap();
    assert_eq!(told, "This project has no rules in Grace yet.");

    // Off until the person turns it on.
    let input = json!({ "rule": "R1", "what_happened": "I ran npm." });
    let err = s.call_with("report_violation", input, one).unwrap_err();
    assert!(
        err.starts_with("Grace isn't reading Codex's chats"),
        "{err}"
    );
}
