//! Reading back what the model received: instruction files and rebuilt requests.

use grace_core::adapters::{Adapter, ClaudeCode, Codex};
use grace_core::evidence::{self, Message};
use grace_core::scan::scan;
use grace_core::store::{EventRow, SessionQuery, Store};
use grace_core::{EventKind, Redactor};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

struct Setup {
    _dir: tempfile::TempDir,
    store: Store,
    session: i64,
}

fn fixture_text(fixture: &str) -> String {
    let mut text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code")
            .join(fixture),
    )
    .unwrap()
    .replace("\r\n", "\n");
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

fn scanned(fixture: &str) -> Setup {
    scanned_text(&fixture_text(fixture))
}

fn scanned_text(text: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let project = root.join("C--Users-Test-User-Projects-Maple---Moss");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("33333333-3333-4333-8333-333333333333.jsonl"),
        text,
    )
    .unwrap();
    scanned_by(dir, Box::new(ClaudeCode::new(root)))
}

/// A Codex session, in a Codex folder of its own.
fn scanned_codex(text: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("codex");
    let day = home.join("sessions/2026/12/29");
    fs::create_dir_all(&day).unwrap();
    let name = "rollout-2026-12-29T14-30-00-01a2c000-0000-7000-8000-000000000001.jsonl";
    fs::write(day.join(name), text).unwrap();
    scanned_by(dir, Box::new(Codex::new(home)))
}

fn scanned_by(dir: tempfile::TempDir, adapter: Box<dyn Adapter>) -> Setup {
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    let report = scan(&mut store, &[adapter], &Redactor::default(), &mut |_| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let session = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    Setup {
        _dir: dir,
        store,
        session,
    }
}

const CODEX_SAMPLES: [&str; 4] = ["items", "direct", "programs", "legacy"];

fn codex_sample(name: &str) -> String {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/codex");
    let text = fs::read_to_string(samples.join(name).with_extension("jsonl")).unwrap();
    text.replace("\r\n", "\n")
}

fn events(s: &Setup, kind: EventKind) -> Vec<EventRow> {
    let detail = s.store.session_detail(s.session, None, 1000).unwrap();
    let mut events = detail.unwrap().events;
    events.retain(|event| event.kind.as_str() == kind.as_str());
    events
}

/// The transcript entry an event came from.
fn entry_of(s: &Setup, event: &EventRow) -> Value {
    let offset = event.detail["offset"].as_u64().unwrap();
    evidence::entry_at(&s.store, s.session, offset).unwrap()
}

/// The words of `text`, as a summary shows them.
fn on_one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn message(role: &str, text: &str, line_no: u64) -> Message {
    Message {
        role: role.into(),
        text: text.into(),
        line_no,
    }
}

/// The byte offset the scan stored for the event of `kind` on `line_no`.
fn offset_at(s: &Setup, kind: EventKind, line_no: u64) -> u64 {
    let detail = s
        .store
        .session_detail(s.session, None, 1000)
        .unwrap()
        .unwrap();
    let event = detail
        .events
        .iter()
        .find(|e| e.kind.as_str() == kind.as_str() && e.line_no == line_no)
        .unwrap_or_else(|| panic!("no {} event on line {line_no}", kind.as_str()));
    event.detail["offset"]
        .as_u64()
        .unwrap_or_else(|| panic!("the event on line {line_no} has no offset"))
}

#[test]
fn tool_calls_keep_their_line_offset() {
    let s = scanned("basic.jsonl");
    let calls = evidence::calls_after(&s.store, s.session, None).unwrap();
    let stored = s
        .store
        .session_detail(s.session, None, 1000)
        .unwrap()
        .unwrap()
        .events
        .iter()
        .filter(|e| e.kind.as_str() == EventKind::ToolCall.as_str())
        .count();
    assert_eq!(calls.len(), stored, "every tool call has an offset");
    let found: Vec<(&str, &str, u64)> = calls
        .iter()
        .map(|c| (c.tool.as_str(), c.tool_use_id.as_str(), c.line_no))
        .collect();
    assert_eq!(
        found,
        [
            ("Bash", "toolu_0001", 6),
            ("mcp__ccd_turn__update_plan", "toolu_0002", 9)
        ]
    );
    assert_eq!(calls[0].ts.as_deref(), Some("2026-11-23T07:45:04.000Z"));
    assert_eq!(calls[0].turn, Some(1));
    for call in &calls {
        let entry = evidence::entry_at(&s.store, s.session, call.offset).unwrap();
        let input = evidence::tool_input(&entry, call).expect("the line holds the call");
        assert_eq!(input.name, call.tool);
    }
    let first = evidence::entry_at(&s.store, s.session, calls[0].offset).unwrap();
    assert!(evidence::tool_input(&first, &calls[1]).is_none());
}

#[test]
fn calls_after_skips_calls_already_checked() {
    let s = scanned("basic.jsonl");
    let all = evidence::calls_after(&s.store, s.session, None).unwrap();
    let rest = evidence::calls_after(&s.store, s.session, Some(all[0].seq)).unwrap();
    assert_eq!(rest, all[1..]);
    let none = evidence::calls_after(&s.store, s.session, Some(all[1].seq)).unwrap();
    assert!(none.is_empty());
}

#[test]
fn full_command_is_read_back() {
    let command = format!(
        "pnpm exec tsc --noEmit && pnpm exec vitest run {}&& echo checked",
        "src/sprites/loader.test.ts ".repeat(8)
    );
    assert!(command.chars().count() > 160);
    let call = json!({
        "parentUuid": "u0000000-0000-4000-8000-000000000004",
        "isSidechain": false,
        "message": {
            "model": "claude-opus-5-5",
            "id": "msg_0099",
            "type": "message",
            "role": "assistant",
            "content": [{
                "type": "tool_use",
                "id": "toolu_long",
                "name": "Bash",
                "input": { "command": command, "description": "Check everything" }
            }],
            "stop_reason": "tool_use"
        },
        "type": "assistant",
        "uuid": "b0000000-0000-4000-8000-000000000099",
        "timestamp": "2026-11-23T07:47:00.000Z",
        "cwd": "C:\\Users\\Test User\\Projects\\Maple & Moss",
        "sessionId": "11111111-1111-4111-8111-111111111111",
        "version": "2.1.330"
    });
    let s = scanned_text(&format!("{}{call}\n", fixture_text("basic.jsonl")));
    let long = evidence::calls_after(&s.store, s.session, None)
        .unwrap()
        .into_iter()
        .find(|c| c.tool_use_id == "toolu_long")
        .expect("the long call was stored");
    let entry = evidence::entry_at(&s.store, s.session, long.offset).unwrap();
    let input = evidence::tool_input(&entry, &long).unwrap();
    assert_eq!(input.input["command"].as_str(), Some(command.as_str()));
}

#[test]
fn user_and_tool_result_text_are_read_back() {
    let s = scanned("basic.jsonl");
    let prompt = |line| {
        let entry = evidence::entry_at(
            &s.store,
            s.session,
            offset_at(&s, EventKind::UserMessage, line),
        )
        .unwrap();
        evidence::user_text(&entry)
    };
    assert_eq!(prompt(3), "Fix the sprite sheet loader");
    assert_eq!(prompt(13), "Now add a test");

    let result = |line, id| {
        let entry = evidence::entry_at(
            &s.store,
            s.session,
            offset_at(&s, EventKind::ToolResult, line),
        )
        .unwrap();
        evidence::tool_result_text(&entry, id)
    };
    assert_eq!(result(7, "toolu_0001").as_deref(), Some("Done in 2.1s"));
    assert_eq!(
        result(10, "toolu_0002").as_deref(),
        Some("Plan shown (2 steps).")
    );
    assert_eq!(result(10, "toolu_0001"), None);
}

#[test]
fn request_messages_name_their_lines() {
    let s = scanned("delivery.jsonl");
    let lines = |id| -> Vec<u64> {
        evidence::request_messages(&s.store, s.session, id)
            .unwrap()
            .messages
            .iter()
            .map(|m| m.line_no)
            .collect()
    };
    assert_eq!(lines("dreq-02"), [3, 4, 8, 9]);
    assert_eq!(lines("dreq-03"), [15, 16]);
}

#[test]
fn lists_requests_in_order() {
    let s = scanned("delivery.jsonl");
    let ids: Vec<String> = evidence::requests(&s.store, s.session)
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, ["dreq-01", "dreq-02", "dreq-03", "dreq-04"]);
}

#[test]
fn rebuilds_a_request_from_its_base_keep_and_tail() {
    let s = scanned("delivery.jsonl");
    let request = evidence::request_messages(&s.store, s.session, "dreq-02").unwrap();
    assert_eq!(request.unavailable, 0);
    let messages = request.messages;
    assert_eq!(messages.len(), 4);
    assert!(
        messages[0]
            .text
            .contains("- [R2] Never edit files in migrations/.")
    );
    assert_eq!(
        messages[1..],
        [
            message("user", "Set up the build", 4),
            message("assistant", "Done.", 8),
            message("user", "Now the tests", 9)
        ]
    );
}

#[test]
fn a_fresh_request_after_compaction_has_only_what_was_sent_again() {
    let s = scanned("delivery.jsonl");
    let messages = evidence::request_messages(&s.store, s.session, "dreq-03")
        .unwrap()
        .messages;
    assert_eq!(messages.len(), 2);
    assert!(messages[0].text.contains("- [R1] Use pnpm, never npm."));
    assert!(!messages[0].text.contains("[R2]"));
    assert!(evidence::request_messages(&s.store, s.session, "no-such-request").is_err());
}

#[test]
fn reads_back_loaded_instruction_files() {
    let s = scanned("delivery.jsonl");
    let loads = evidence::instruction_loads(&s.store, s.session).unwrap();
    assert_eq!(loads.len(), 2);
    assert_eq!((loads[0].line_no, loads[1].line_no), (1, 13));
    assert!(loads[0].path.ends_with("AGENTS.md"));
    assert_eq!(loads[0].kind, "Project");
    let before = evidence::instruction_text(&s.store, s.session, &loads[0]).unwrap();
    let after = evidence::instruction_text(&s.store, s.session, &loads[1]).unwrap();
    assert!(before.contains("[R2] Never edit files in migrations/."));
    assert!(after.contains("[R1] Use pnpm") && !after.contains("[R2]"));
}

// Claude Code writes a blob only for messages that aren't already chat entries
// (seen on 2.1.330), so a request can point at messages with no blob.
#[test]
fn counts_messages_the_transcript_keeps_no_copy_of() {
    let s = scanned("delivery.jsonl");
    let request = evidence::request_messages(&s.store, s.session, "dreq-04").unwrap();
    assert_eq!(request.messages.len(), 2);
    assert_eq!(request.unavailable, 1);
}

#[test]
fn every_codex_call_is_read_back() {
    for name in CODEX_SAMPLES {
        let s = scanned_codex(&codex_sample(name));
        let stored = events(&s, EventKind::ToolCall);
        let calls = evidence::calls_after(&s.store, s.session, None).unwrap();
        assert_eq!(calls.len(), stored.len(), "{name}");
        for (call, event) in calls.iter().zip(&stored) {
            let at = format!("{name}: {} on line {}", event.summary, call.line_no);
            let entry = evidence::entry_at(&s.store, s.session, call.offset).unwrap();
            let input = evidence::tool_input(&entry, call).unwrap_or_else(|| panic!("{at}"));
            assert_eq!(input.name, call.tool, "{at}");
            let shown = ["command", "file_path", "query", "chars", "code"]
                .iter()
                .find_map(|key| input.input[*key].as_str());
            let summary = match shown {
                Some(words) => format!("{}: {}", call.tool, on_one_line(words)),
                None => call.tool.clone(),
            };
            assert_eq!(event.summary, summary, "{at}");
        }
    }
}

#[test]
fn every_codex_answer_and_prompt_is_read_back() {
    for name in CODEX_SAMPLES {
        let s = scanned_codex(&codex_sample(name));
        for event in events(&s, EventKind::ToolResult) {
            let at = format!("{name}: {} on line {}", event.summary, event.line_no);
            let id = event.detail["tool_use_id"].as_str().unwrap();
            let text = evidence::tool_result_text(&entry_of(&s, &event), id);
            let text = on_one_line(&text.unwrap_or_else(|| panic!("{at}")));
            assert!(event.summary.ends_with(&text), "{at}: {text}");
        }
        for event in events(&s, EventKind::UserMessage) {
            let words = evidence::user_text(&entry_of(&s, &event));
            assert_eq!(on_one_line(&words), event.summary, "{name}");
        }
    }
}

#[test]
fn a_call_inside_a_codex_program_is_read_back_in_full() {
    let long = ["pnpm exec vitest run", &"src/menu.test.ts ".repeat(20)].join(" ");
    let patch =
        "*** Begin Patch\n*** Update File: ../docs/menu.md\n@@\n-Tea\n+Tea, Rs 40\n*** End Patch";
    let code = format!(
        "await tools.exec_command({{cmd: \"git status\"}});\n\
         await tools.exec_command({{cmd: {}}});\n\
         await tools.apply_patch({});",
        json!(long),
        json!(patch)
    );
    let line = |payload: Value| {
        let entry = json!({
            "timestamp": "2026-12-25T09:01:00.000Z", "type": "response_item", "payload": payload,
        });
        format!("{entry}\n")
    };
    let program = line(json!({
        "type": "custom_tool_call", "status": "completed", "call_id": "call-9",
        "name": "exec", "input": code,
    }));
    let answer = line(json!({
        "type": "custom_tool_call_output", "call_id": "call-9",
        "output": [{ "type": "input_text", "text": "Script completed\nWall time 9.0 seconds\nOutput:\n" }],
    }));
    let s = scanned_codex(&[codex_sample("programs"), program, answer].concat());
    let calls = evidence::calls_after(&s.store, s.session, None).unwrap();
    let input = |id: &str| {
        let call = calls.iter().find(|call| call.tool_use_id == id).unwrap();
        let entry = evidence::entry_at(&s.store, s.session, call.offset).unwrap();
        evidence::tool_input(&entry, call).unwrap().input
    };
    assert_eq!(input("call-9#1"), json!({ "command": "git status" }));
    assert_eq!(input("call-9#2"), json!({ "command": long }));
    assert_eq!(
        input("call-9#3"),
        json!({
            "file_path": r"c:\Users\Test User\Projects\docs\menu.md",
            "new_string": "Tea, Rs 40",
        })
    );
}

#[test]
fn reads_back_the_rules_codex_loaded() {
    let removed = json!({
        "timestamp": "2026-12-29T09:01:00.000Z", "type": "response_item",
        "payload": { "type": "message", "role": "user", "content": [{
            "type": "input_text",
            "text": "# AGENTS.md instructions\n\n<INSTRUCTIONS>\nThe previously provided AGENTS.md \
                     instructions no longer apply.\n</INSTRUCTIONS>",
        }] },
    });
    let s = scanned_codex(&format!("{}{removed}\n", codex_sample("items")));
    let loads = evidence::instruction_loads(&s.store, s.session).unwrap();
    let lines: Vec<u64> = loads.iter().map(|load| load.line_no).collect();
    assert_eq!(lines, [7, 25, 29, 41]);
    let text =
        |index: usize| evidence::instruction_text(&s.store, s.session, &loads[index]).unwrap();
    for index in 0..3 {
        let text = text(index);
        assert!(text.starts_with("# Maple & Moss\n"), "{text}");
        assert!(text.contains("- [R1] Use pnpm, never npm.\n"), "{text}");
        assert!(text.ends_with("<!-- grace:end -->\n"), "{text}");
    }
    assert_eq!(text(3), "");
}

#[test]
fn a_codex_line_reads_as_plain_words() {
    let line = |name: &str, line_no: usize| {
        let sample = codex_sample(name);
        let line = sample.lines().nth(line_no - 1).unwrap();
        evidence::line_text(&serde_json::from_str(line).unwrap())
    };
    let rules = line("items", 7);
    assert!(rules.starts_with("AGENTS.md:\n# Maple & Moss\n"), "{rules}");
    assert_eq!(line("items", 10), "Add a price to every item on the menu.");
    assert_eq!(line("items", 12), "I'll look at the menu first.");
    let code = "PowerShell: Get-Content menu.md; git status --short";
    let ran = line("items", 17);
    assert_eq!(ran, format!("{code}\n- Masala chai\n- Lemon cake\n"));
    // Inside a program, nothing says which shell runs it.
    assert_eq!(
        line("items", 14),
        "Command: Get-Content menu.md; git status --short"
    );
    assert_eq!(line("items", 18), "- Masala chai\n- Lemon cake\n");
    assert!(line("items", 23).contains("R1: Use pnpm, never npm. (Blocked by Grace)"));
    let kept = line("items", 25);
    assert!(kept.contains("- [R1] Use pnpm, never npm."), "{kept}");
    assert_eq!(line("items", 27), "The model from here on: gpt-6-terra.");
    assert_eq!(line("items", 2), "An entry of type event/task_started.");
    let edits = line("legacy", 15);
    assert!(
        edits.contains("apply_patch: prices.md\n# Prices"),
        "{edits}"
    );
    assert!(
        edits.contains("apply_patch: docs/menu.md (moved to menu.md)"),
        "{edits}"
    );
    assert!(
        edits.contains("apply_patch: old/menu.txt (deleted)"),
        "{edits}"
    );
}
