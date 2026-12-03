//! Reading back what the model received: instruction files and rebuilt requests.

use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::evidence::{self, Message};
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use grace_core::{EventKind, Redactor};
use serde_json::json;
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
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(root))];
    let report = scan(&mut store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let session = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    Setup {
        _dir: dir,
        store,
        session,
    }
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
        let input =
            evidence::tool_input(&entry, &call.tool_use_id).expect("the line holds the call");
        assert_eq!(input.name, call.tool);
    }
    let first = evidence::entry_at(&s.store, s.session, calls[0].offset).unwrap();
    assert!(evidence::tool_input(&first, "toolu_0002").is_none());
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
    let input = evidence::tool_input(&entry, "toolu_long").unwrap();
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
