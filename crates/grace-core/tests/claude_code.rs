//! Claude Code adapter v0 against synthetic fixtures shaped like 2.1.330 transcripts.

mod reading;

use grace_core::adapters::{Adapter, ClaudeCode, ParseState, Parsed, SessionRef, TaskItem};
use grace_core::paths::is_credential_file;
use grace_core::{BoundaryKind, Event, EventKind, Redactor, TaskStatus, ToolId};
use reading::{Run, render, write_temp};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn fixture(name: &str) -> PathBuf {
    reading::fixture("claude_code", name)
}

fn session_ref(path: &Path) -> SessionRef {
    reading::session_ref(&reader(path), path)
}

fn reader(path: &Path) -> ClaudeCode {
    ClaudeCode::new(path.parent().unwrap().to_path_buf())
}

fn parse_with(path: &Path, state: Option<ParseState>) -> Run {
    reading::read(&reader(path), path, state)
}

fn parse(path: &Path) -> Run {
    parse_with(path, None)
}

#[test]
fn parses_basic_fixture() {
    let run = parse(&fixture("basic.jsonl"));
    insta::assert_snapshot!(render(&run));

    let info = &run.outcome.state.info;
    assert_eq!(info.title.as_deref(), Some("Fix the sprite sheet"));
    assert_eq!(info.turns, 2);
    assert_eq!(
        info.project_path.as_deref(),
        Some(r"C:\Users\Test User\Projects\Maple & Moss")
    );
    let loads: Vec<_> = run
        .events
        .iter()
        .filter(|e| e.kind == EventKind::InstructionLoad)
        .map(|e| e.detail["type"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(loads, ["Project", "AutoMem"]);
    assert_eq!(run.outcome.stats.unknown.get("future-thing"), Some(&1));
    assert_eq!(run.boundaries[0].kind, BoundaryKind::SessionStart);
    assert_eq!(run.boundaries[0].event_seq, 0);
    assert!(run.events.iter().all(|e| e.line_no >= 1));
}

#[test]
fn detects_compaction_boundary() {
    let run = parse(&fixture("compaction.jsonl"));
    let kinds: Vec<_> = run.boundaries.iter().map(|b| (b.kind, b.line_no)).collect();
    assert_eq!(
        kinds,
        [
            (BoundaryKind::SessionStart, 1),
            (BoundaryKind::Compaction, 3)
        ]
    );
    let detail = &run.boundaries[1].detail;
    assert_eq!(detail["trigger"], "auto");
    assert_eq!(detail["pre_tokens"], 150_000);
    assert_eq!(detail["post_tokens"], 12_000);
    assert_eq!(run.outcome.state.info.compactions, 1);
    assert_eq!(run.outcome.state.info.turns, 2);
    insta::assert_snapshot!(render(&run));
}

#[test]
fn detects_model_switch() {
    let run = parse(&fixture("model_switch.jsonl"));
    let switch = run
        .boundaries
        .iter()
        .find(|b| b.kind == BoundaryKind::ModelSwitch)
        .expect("a model switch");
    assert_eq!(switch.detail["from"], "claude-opus-5-5");
    assert_eq!(switch.detail["to"], "claude-sonnet-5-5");
    assert_eq!(switch.line_no, 5);
    assert_eq!(
        run.outcome.state.info.models,
        ["claude-opus-5-5", "claude-sonnet-5-5"]
    );
}

/// The resume marker hasn't been seen on a real machine yet (spec §7.6).
#[test]
fn detects_resume_unverified() {
    let run = parse(&fixture("resume.jsonl"));
    let resume = run
        .boundaries
        .iter()
        .find(|b| b.kind == BoundaryKind::Resume)
        .expect("a resume");
    assert_eq!(resume.detail["via"], "resume");
    assert_eq!(
        resume.detail["from_session"],
        "33333333-3333-4333-8333-333333333333"
    );
}

#[test]
fn crlf_matches_lf() {
    let dir = tempfile::tempdir().unwrap();
    let lf = fs::read_to_string(fixture("basic.jsonl")).unwrap();
    let path = dir.path().join("crlf.jsonl");
    let crlf = lf.replace("\r\n", "\n").replace('\n', "\r\n");
    fs::write(&path, &crlf).unwrap();
    let a = parse(&fixture("basic.jsonl"));
    let b = parse(&path);
    // Offsets are byte positions in each file, so only they may differ.
    assert_eq!(without_offsets(&a.events), without_offsets(&b.events));
    assert_eq!(a.boundaries, b.boundaries);
    for event in &b.events {
        if let Some(offset) = event.detail["offset"].as_u64() {
            let offset = offset as usize;
            assert!(
                offset == 0 || crlf.as_bytes()[offset - 1] == b'\n',
                "offset {offset} starts a line"
            );
        }
    }
}

fn without_offsets(events: &[Event]) -> Vec<Event> {
    events
        .iter()
        .cloned()
        .map(|mut event| {
            if let Some(detail) = event.detail.as_object_mut() {
                detail.remove("offset");
            }
            event
        })
        .collect()
}

#[test]
fn incremental_parse_resumes_without_duplicates() {
    let full = fs::read(fixture("basic.jsonl")).unwrap();
    // Cut 20 bytes into line 8, as if Claude Code were still writing it.
    let seventh_newline = full
        .iter()
        .enumerate()
        .filter(|(_, b)| **b == b'\n')
        .nth(6)
        .unwrap()
        .0;
    let cut = seventh_newline + 20;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("growing.jsonl");
    fs::write(&path, &full[..cut]).unwrap();

    let first = parse(&path);
    assert_eq!(first.outcome.state.line_no, 7);

    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(&full[cut..])
        .unwrap();
    let second = parse_with(&path, Some(first.outcome.state.clone()));
    let whole = parse(&fixture("basic.jsonl"));

    let mut events = first.events.clone();
    events.extend(second.events.clone());
    assert_eq!(events, whole.events);
    let mut boundaries = first.boundaries.clone();
    boundaries.extend(second.boundaries.clone());
    assert_eq!(boundaries, whole.boundaries);
    let mut expected = whole.outcome.state.info.clone();
    expected.session_id = "growing".to_string(); // the id comes from the file name
    assert_eq!(second.outcome.state.info, expected);
}

#[test]
fn redacts_secrets_on_ingest() {
    let run = parse(&fixture("secrets.jsonl"));
    let dump = serde_json::to_string(&run.events).unwrap()
        + &serde_json::to_string(&run.outcome.state).unwrap();
    for secret in [
        "sk-ant-api03",
        "sk-proj-",
        "ghp_0123",
        "test.user@example.com",
    ] {
        assert!(!dump.contains(secret), "leaked {secret}");
    }
    assert!(dump.contains("[redacted:api-key]"));
    assert!(dump.contains("[redacted:token]"));
}

#[test]
fn survives_garbage_lines() {
    let dir = tempfile::tempdir().unwrap();
    let good = fs::read_to_string(fixture("basic.jsonl")).unwrap();
    let first_prompt = good.lines().nth(2).unwrap();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"not json at all\n\n{\"type\": \n");
    bytes.extend_from_slice(
        b"{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"caf\xff\xfe\"},\"origin\":{\"kind\":\"human\"}}\n",
    );
    bytes.extend_from_slice(first_prompt.as_bytes());
    bytes.push(b'\n');
    let path = dir.path().join("garbage.jsonl");
    fs::write(&path, bytes).unwrap();

    let run = parse(&path);
    assert_eq!(run.outcome.stats.bad_lines, 2);
    let prompts = run
        .events
        .iter()
        .filter(|e| e.label == "user/prompt")
        .count();
    assert_eq!(prompts, 2);
}

/// A tool call's input holds whatever keys the model writes. With serde_json's
/// `raw_value` feature on (axum turns it on), the key serde_json uses inside
/// for a raw value made it parse a string again with a fresh depth limit, so
/// one crafted line overflowed the stack and ended the whole program, not
/// just its session (RUSTSEC-2026-0650). Whether serde_json now reads such a
/// line or refuses it, Grace keeps reading the session. `raw_value` is on only
/// in builds with the `server` feature, which both shipped programs and plain
/// `cargo test` use, so the test runs only in those.
#[cfg(feature = "server")]
#[test]
fn survives_a_line_built_to_overflow_the_stack() {
    let dir = tempfile::tempdir().unwrap();
    // Each layer nests 120 arrays in a string that serde_json used to parse again.
    let mut nested = "1".to_string();
    for _ in 0..150 {
        let text = format!("{}{nested}{}", "[".repeat(120), "]".repeat(120))
            .replace('\\', "\\u005c")
            .replace('"', "\\u0022");
        nested = format!(r#"{{"$serde_json::private::RawValue":"{text}"}}"#);
    }
    let crafted = format!(
        r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"toolu_1","name":"mcp__demo__tool","input":{nested}}}]}}}}"#
    );
    let before =
        r#"{"type":"user","message":{"role":"user","content":"before"},"origin":{"kind":"human"}}"#;
    let after =
        r#"{"type":"user","message":{"role":"user","content":"after"},"origin":{"kind":"human"}}"#;
    let path = write_temp(dir.path(), "crafted.jsonl", &[before, &crafted, after]);

    // 1 MiB, the main thread's stack on Windows, where `grace sessions` crashed.
    let run = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(move || parse(&path))
        .unwrap()
        .join()
        .unwrap();
    let prompts: Vec<_> = run
        .events
        .iter()
        .filter(|e| e.label == "user/prompt")
        .map(|e| e.summary.as_str())
        .collect();
    assert_eq!(prompts, ["before", "after"]);
}

#[test]
fn task_updates_from_three_tools() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(
        dir.path(),
        "tasks.jsonl",
        &[
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"t1","name":"mcp__ccd_turn__update_plan","input":{"items":[{"content":"a","status":"completed"},{"content":"b","status":"in_progress"}]}}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"t2","name":"TodoWrite","input":{"todos":[{"content":"a","status":"pending"}]}}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"t3","name":"TaskCreate","input":{"subject":"Write docs","description":"For the CLI"}}]}}"#,
        ],
    );
    let run = parse(&path);
    let tasks: Vec<_> = run
        .events
        .iter()
        .filter(|e| e.kind == EventKind::TaskUpdate)
        .map(|e| e.summary.clone())
        .collect();
    assert_eq!(
        tasks,
        [
            "Task list: 2 items, 1 done, 1 in progress",
            "Task list: 1 item, 0 done, 0 in progress",
            "Task added: Write docs",
        ]
    );
}

/// `(words, status, line)` for each task in a list.
fn task_rows(list: &[TaskItem]) -> Vec<(&str, TaskStatus, u64)> {
    list.iter()
        .map(|task| (task.text.as_str(), task.status, task.line_no))
        .collect()
}

/// Where you left off needs each task's words and status as the agent last
/// left them (M3). The desktop app's plan sends its whole list, then
/// `advance`, or `done` and `start` by number. Each task keeps the line where
/// it last changed, so it links back to that turn.
#[test]
fn keeps_the_desktop_plan_as_it_was_left() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(
        dir.path(),
        "plan.jsonl",
        &[
            r#"{"type":"user","message":{"role":"user","content":"Ship the release"},"origin":{"kind":"human"},"timestamp":"2026-12-17T10:00:00.000Z"}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"p1","name":"mcp__ccd_turn__update_plan","input":{"items":[{"content":"Date the changelog","status":"in_progress"},{"content":"Run the checklist","status":"pending"},{"content":"Tag v0.3.0","status":"pending"}],"scope":"first_task"}}]},"timestamp":"2026-12-17T10:00:01.000Z"}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"p2","name":"mcp__ccd_turn__update_plan","input":{"advance":true}}]},"timestamp":"2026-12-17T10:05:00.000Z"}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"p3","name":"mcp__ccd_turn__update_plan","input":{"done":[2],"start":3}}]},"timestamp":"2026-12-17T10:09:00.000Z"}"#,
        ],
    );
    let run = parse(&path);
    assert_eq!(run.tasks.len(), 3, "one list per update");
    let last = run.tasks.last().unwrap();
    assert_eq!(
        task_rows(last),
        [
            ("Date the changelog", TaskStatus::Completed, 3),
            ("Run the checklist", TaskStatus::Completed, 4),
            ("Tag v0.3.0", TaskStatus::InProgress, 4),
        ]
    );
    assert_eq!(last[2].turn, Some(1));
    assert_eq!(
        last[2].timestamp.as_deref(),
        Some("2026-12-17T10:09:00.000Z")
    );
    let summaries: Vec<_> = run
        .events
        .iter()
        .filter(|e| e.kind == EventKind::TaskUpdate)
        .map(|e| e.summary.as_str())
        .collect();
    assert_eq!(
        summaries,
        [
            "Task list: 3 items, 0 done, 1 in progress",
            "Task list: 3 items, 1 done, 1 in progress",
            "Task list: 3 items, 2 done, 1 in progress",
        ]
    );
}

/// TodoWrite replaces the whole list, and a task it leaves as it was keeps
/// its line. TaskCreate adds one task and TaskUpdate changes one, by the
/// number Claude Code gives it in TaskCreate's result. Words are redacted.
#[test]
fn keeps_todo_lists_and_single_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(
        dir.path(),
        "todos.jsonl",
        &[
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"w1","name":"TodoWrite","input":{"todos":[{"content":"Read the spec","status":"completed","activeForm":"Reading the spec"},{"content":"Rotate sk-ant-api03-AbCdEf0123456789AbCdEf0123456789","status":"in_progress","activeForm":"Rotating"}]}}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"w2","name":"TodoWrite","input":{"todos":[{"content":"Read the spec","status":"completed","activeForm":"Reading the spec"},{"content":"Rotate sk-ant-api03-AbCdEf0123456789AbCdEf0123456789","status":"completed","activeForm":"Rotating"},{"content":"Build it","status":"pending","activeForm":"Building it"}]}}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"c1","name":"TaskCreate","input":{"subject":"Write docs","description":"For the CLI"}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","content":"Task #4 created successfully: Write docs"}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"c2","name":"TaskCreate","input":{"subject":"Drop me"}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c2","content":"Task #5 created successfully: Drop me"}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"u1","name":"TaskUpdate","input":{"taskId":"4","status":"in_progress"}}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"u2","name":"TaskUpdate","input":{"taskId":"5","status":"deleted"}}]}}"#,
        ],
    );
    let run = parse(&path);
    let last = run.tasks.last().unwrap();
    assert_eq!(
        task_rows(last),
        [
            ("Read the spec", TaskStatus::Completed, 1),
            ("Rotate [redacted:api-key]", TaskStatus::Completed, 2),
            ("Build it", TaskStatus::Pending, 2),
            ("Write docs", TaskStatus::InProgress, 7),
        ]
    );
    let dump = format!("{:?}{:?}", run.tasks, run.outcome.state);
    assert!(!dump.contains("sk-ant-api03"), "a task leaked a secret");

    // Without a number in the result, tasks are numbered in the order they
    // were added, as Claude Code numbers them.
    let path = write_temp(
        dir.path(),
        "numbers.jsonl",
        &[
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"c1","name":"TaskCreate","input":{"subject":"First"}}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"c2","name":"TaskCreate","input":{"subject":"Second"}}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"u1","name":"TaskUpdate","input":{"taskId":"2","status":"completed"}}]}}"#,
        ],
    );
    let run = parse(&path);
    assert_eq!(
        task_rows(run.tasks.last().unwrap()),
        [
            ("First", TaskStatus::Pending, 1),
            ("Second", TaskStatus::Completed, 3),
        ]
    );
}

/// Claude Code can be ahead of Grace's count, for example after a subagent
/// added tasks. Two tasks added at once then keep their own numbers.
#[test]
fn tasks_added_together_keep_their_own_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(
        dir.path(),
        "together.jsonl",
        &[
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"c1","name":"TaskCreate","input":{"subject":"First"}},{"type":"tool_use","id":"c2","name":"TaskCreate","input":{"subject":"Second"}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c1","content":"Task #2 created successfully: First"}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"c2","content":"Task #3 created successfully: Second"}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"u1","name":"TaskUpdate","input":{"taskId":"2","status":"completed"}}]}}"#,
        ],
    );
    let run = parse(&path);
    assert_eq!(
        task_rows(run.tasks.last().unwrap()),
        [
            ("First", TaskStatus::Completed, 4),
            ("Second", TaskStatus::Pending, 1),
        ]
    );
}

/// Files changed come from edits that worked: Edit, Write, MultiEdit and
/// NotebookEdit. An edit that failed or was refused changed nothing.
#[test]
fn keeps_the_files_each_edit_changed() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(
        dir.path(),
        "edits.jsonl",
        &[
            r#"{"type":"user","message":{"role":"user","content":"Fix the loader"},"origin":{"kind":"human"}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"e1","name":"Edit","input":{"file_path":"/home/test/maple/src/main.rs","old_string":"a","new_string":"b"}}]},"timestamp":"2026-12-17T11:00:00.000Z"}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"e1","content":"The file has been updated."}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"e2","name":"Write","input":{"file_path":"/home/test/maple/README.md","content":"x"}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"e2","is_error":true,"content":"File has not been read yet."}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"e3","name":"MultiEdit","input":{"file_path":"/home/test/maple/src/main.rs","edits":[]}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"e3","content":"Applied 0 edits."}]}}"#,
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"e4","name":"NotebookEdit","input":{"notebook_path":"/home/test/maple/notes.ipynb","new_source":"x"}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"e4","content":"Updated cell."}]}}"#,
        ],
    );
    let run = parse(&path);
    let edits: Vec<_> = run
        .edits
        .iter()
        .map(|edit| (edit.path.as_str(), edit.line_no))
        .collect();
    assert_eq!(
        edits,
        [
            ("/home/test/maple/src/main.rs", 2),
            ("/home/test/maple/src/main.rs", 6),
            ("/home/test/maple/notes.ipynb", 8),
        ]
    );
    assert_eq!(run.edits[0].turn, Some(1));
    assert_eq!(
        run.edits[0].timestamp.as_deref(),
        Some("2026-12-17T11:00:00.000Z")
    );
}

/// A growing transcript is read in pieces. The task list, and an edit whose
/// result arrives in the next piece, carry over from one read to the next.
#[test]
fn tasks_and_edits_carry_over_between_reads() {
    let dir = tempfile::tempdir().unwrap();
    let first_half = [
        r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"p1","name":"mcp__ccd_turn__update_plan","input":{"items":[{"content":"A","status":"in_progress"},{"content":"B","status":"pending"}]}}]}}"#,
        r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"e1","name":"Edit","input":{"file_path":"/home/test/maple/a.rs","old_string":"a","new_string":"b"}}]}}"#,
    ];
    let path = write_temp(dir.path(), "growing.jsonl", &first_half);
    let first = parse(&path);
    assert!(
        first.edits.is_empty(),
        "the edit's result isn't written yet"
    );

    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(
        file,
        r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"e1","content":"The file has been updated."}}]}}}}"#
    )
    .unwrap();
    writeln!(
        file,
        r#"{{"type":"assistant","message":{{"model":"claude-opus-5-5","role":"assistant","content":[{{"type":"tool_use","id":"p2","name":"mcp__ccd_turn__update_plan","input":{{"advance":true}}}}]}}}}"#
    )
    .unwrap();
    drop(file);
    let second = parse_with(&path, Some(first.outcome.state.clone()));
    assert_eq!(
        task_rows(second.tasks.last().unwrap()),
        [
            ("A", TaskStatus::Completed, 4),
            ("B", TaskStatus::InProgress, 4)
        ]
    );
    let edits: Vec<_> = second
        .edits
        .iter()
        .map(|edit| (edit.path.as_str(), edit.line_no))
        .collect();
    assert_eq!(edits, [("/home/test/maple/a.rs", 2)]);
}

/// A task tool input Grace doesn't recognise is counted for the drift log,
/// never fatal, and the session reads on.
#[test]
fn an_unknown_task_tool_shape_is_counted_not_fatal() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(
        dir.path(),
        "odd-plan.jsonl",
        &[
            r#"{"type":"assistant","message":{"model":"claude-opus-5-5","role":"assistant","content":[{"type":"tool_use","id":"p1","name":"mcp__ccd_turn__update_plan","input":{"rows":[{"title":"A"}]}}]}}"#,
            r#"{"type":"user","message":{"role":"user","content":"after"},"origin":{"kind":"human"}}"#,
        ],
    );
    let run = parse(&path);
    assert_eq!(
        run.outcome
            .stats
            .unknown
            .get("tool_input/mcp__ccd_turn__update_plan"),
        Some(&1)
    );
    assert!(run.tasks.is_empty());
    assert!(run.events.iter().any(|e| e.summary == "after"));
}

#[test]
fn a_prompt_is_the_persons_words_without_the_apps_notices() {
    let dir = tempfile::tempdir().unwrap();
    // The desktop app puts its own notices in the person's message, before
    // their words, and sometimes sends a notice on its own.
    let notice = format!(
        "<system-reminder>\n{}\n</system-reminder>",
        "Your message to another session was not delivered. ".repeat(20)
    );
    let both = json!({
        "type": "user",
        "message": { "role": "user", "content": [
            { "type": "text", "text": notice },
            { "type": "text", "text": "Leave it to the other" },
        ]},
        "origin": { "kind": "human" },
        "timestamp": "2026-12-17T10:00:00.000Z",
    })
    .to_string();
    let alone = json!({
        "type": "user",
        "message": { "role": "user", "content": notice },
        "origin": { "kind": "human" },
        "timestamp": "2026-12-17T10:01:00.000Z",
    })
    .to_string();
    let path = write_temp(
        dir.path(),
        "notices.jsonl",
        &[
            r#"{"type":"user","message":{"role":"user","content":"Publish it"},"origin":{"kind":"human"},"timestamp":"2026-12-17T09:00:00.000Z"}"#,
            &both,
            &alone,
        ],
    );
    let run = parse(&path);
    let prompts: Vec<(&str, &str, Option<u32>)> = run
        .events
        .iter()
        .map(|event| (event.label.as_str(), event.summary.as_str(), event.turn))
        .collect();
    assert_eq!(prompts.len(), 3, "every message keeps its event");
    assert_eq!(prompts[0], ("user/prompt", "Publish it", Some(1)));
    assert_eq!(
        prompts[1],
        ("user/prompt", "Leave it to the other", Some(2))
    );
    assert_eq!(prompts[2].0, "user/meta", "a notice alone isn't a prompt");
    assert_eq!(prompts[2].2, Some(2), "nor a turn");
    let info = &run.outcome.state.info;
    assert_eq!(info.last_prompt.as_deref(), Some("Leave it to the other"));
    assert_eq!(info.turns, 2);
}

/// Grace's note on where the person left off in another AI (spec §8.5). It's
/// longer than what Grace keeps of a prompt.
fn note() -> String {
    format!(
        "Please carry on with my work in Maple & Moss, from where I left off. Grace wrote this note on 2026-12-17 12:00 UTC.\n\
         Last asked: “Add a price to every item”\n\
         In progress: “{}”.\n\
         Next step: carry on with what I last asked.\n\
         Grace hand-off 7K2F",
        "Price the teas. ".repeat(80)
    )
}

#[test]
fn a_prompt_with_graces_note_is_a_hand_off() {
    let dir = tempfile::tempdir().unwrap();
    let said = |kind: &str, content: Value| {
        json!({
            "type": kind,
            "message": { "role": kind, "content": content },
            "timestamp": "2026-12-17T12:00:00.000Z",
        })
    };
    let quoted = json!([{ "type": "text", "text": note() }]);
    let mut added = said("user", json!(note()));
    added["isMeta"] = true.into();
    let short: String = note().replace('\n', " ").chars().take(200).collect();
    let last = json!({ "type": "last-prompt", "lastPrompt": format!("{short}…") });
    let pasted = format!(
        "<pasted_content id=\"a1\">\n{}\n</pasted_content>\nUse whole rupees.",
        note().replace("7K2F", "3B4C")
    );
    let lines = [
        said("user", json!(note())),
        last,
        // Only the person can hand work over.
        said("assistant", quoted.clone()),
        added,
        said(
            "user",
            json!([{ "type": "tool_result", "tool_use_id": "t", "content": quoted }]),
        ),
        said("user", json!(pasted)),
    ]
    .map(|line| line.to_string());
    let lines = lines.each_ref().map(String::as_str);
    let run = parse(&write_temp(dir.path(), "note.jsonl", &lines));

    let changes = run.boundaries.iter();
    let changes: Vec<_> = changes
        .map(|change| (change.kind, change.line_no, change.detail["mark"].as_str()))
        .collect();
    assert_eq!(
        changes,
        [
            (BoundaryKind::SessionStart, 1, None),
            (BoundaryKind::Handoff, 1, Some("7K2F")),
            (BoundaryKind::Handoff, 6, Some("3B4C")),
        ]
    );
    let first: Vec<_> = run.events[..2]
        .iter()
        .map(|event| (event.kind, event.turn, event.summary.as_str()))
        .collect();
    assert_eq!(
        first,
        [
            (EventKind::Handoff, Some(1), "Grace's note, hand-off 7K2F"),
            (EventKind::UserMessage, Some(1), "Add a price to every item"),
        ]
    );
    assert_eq!(run.boundaries[1].event_seq, run.events[0].seq);
    // The chat is about what the note says the person asked, or adds to it.
    let info = &run.outcome.state.info;
    assert_eq!(info.title.as_deref(), Some("Add a price to every item"));
    assert_eq!(info.last_prompt.as_deref(), Some("Use whole rupees."));
    assert_eq!(info.turns, 2);
}

#[test]
fn a_prompt_after_a_very_long_notice_still_counts() {
    let dir = tempfile::tempdir().unwrap();
    let text = format!(
        "<system-reminder>\n{}\n</system-reminder>\nFix the login page",
        "a long notice ".repeat(3_000)
    );
    let line = json!({
        "type": "user",
        "message": { "role": "user", "content": text },
        "origin": { "kind": "human" },
        "timestamp": "2026-12-17T10:00:00.000Z",
    })
    .to_string();
    let run = parse(&write_temp(dir.path(), "long.jsonl", &[&line]));
    let info = &run.outcome.state.info;
    assert_eq!(info.last_prompt.as_deref(), Some("Fix the login page"));
    assert_eq!(info.turns, 1);
}

#[test]
fn a_session_that_visits_a_parent_folder_goes_back_to_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let project = |name: &str, folders: &[&str]| {
        let lines: Vec<String> = folders
            .iter()
            .map(|cwd| {
                json!({
                    "type": "user",
                    "message": { "role": "user", "content": "Go on" },
                    "origin": { "kind": "human" },
                    "cwd": cwd,
                })
                .to_string()
            })
            .collect();
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        let run = parse(&write_temp(dir.path(), name, &lines));
        run.outcome.state.info.project_path.unwrap()
    };
    let (repo, app) = (r"C:\dev\shop", r"C:\dev\shop\app");
    assert_eq!(project("back.jsonl", &[app, repo, app]), app);
    let below = r"C:\dev\shop\app\src";
    assert_eq!(project("below.jsonl", &[app, repo, below]), app);
    assert_eq!(project("moved.jsonl", &[app, repo]), repo, "it moved there");
}

#[test]
fn a_session_belongs_to_the_folder_it_moved_to() {
    let dir = tempfile::tempdir().unwrap();
    let line = |cwd: &str, minute: u32| {
        json!({
            "type": "user",
            "message": { "role": "user", "content": format!("Prompt {minute}") },
            "origin": { "kind": "human" },
            "cwd": cwd,
            "timestamp": format!("2026-12-17T10:{minute:02}:00.000Z"),
        })
        .to_string()
    };
    // Moved from OneDrive to C:\dev mid-session, with `cd` into subfolders
    // on both sides, then into a worktree inside the project.
    let lines = [
        line(r"C:\Users\Test User\OneDrive\Desktop\Grace", 0),
        line(r"C:\Users\Test User\OneDrive\Desktop\Grace\ui", 1),
        line(r"C:\dev\grace\ui", 2),
        line(r"C:\dev\grace", 3),
        line(r"C:\DEV\grace\crates", 4),
        line(r"C:\dev\grace\.claude\worktrees\m3", 5),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let path = write_temp(dir.path(), "moved.jsonl", &lines);
    let run = parse(&path);
    assert_eq!(
        run.outcome.state.info.project_path.as_deref(),
        Some(r"C:\dev\grace"),
        "the folder it moved to, not the subfolders it went into"
    );

    let stays = write_temp(dir.path(), "stays.jsonl", &lines[..2]);
    assert_eq!(
        parse(&stays).outcome.state.info.project_path.as_deref(),
        Some(r"C:\Users\Test User\OneDrive\Desktop\Grace")
    );
}

#[test]
fn discovers_top_level_sessions_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("proj-a/aaa/subagents")).unwrap();
    fs::create_dir_all(root.join("proj b & c")).unwrap();
    fs::write(root.join("proj-a/aaa.jsonl"), "{}\n").unwrap();
    fs::write(root.join("proj-a/aaa/subagents/sub.jsonl"), "{}\n").unwrap();
    fs::write(root.join("proj b & c/bbb.jsonl"), "{}\n").unwrap();
    fs::write(root.join("proj b & c/notes.txt"), "x").unwrap();
    fs::File::options()
        .write(true)
        .open(root.join("proj-a/aaa.jsonl"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();

    let found = ClaudeCode::new(root.to_path_buf()).discover();
    assert!(found.unlisted.is_empty(), "{:?}", found.unlisted);
    let found = found.sessions;
    let ids: Vec<_> = found.iter().map(|s| s.session_id.as_str()).collect();
    assert_eq!(ids, ["bbb", "aaa"]);
    assert!(
        found
            .iter()
            .all(|s| s.tool == ToolId::ClaudeCode && s.size == 3)
    );
}

#[test]
fn missing_folder_means_no_sessions() {
    let found = ClaudeCode::new(PathBuf::from("definitely/not/here")).discover();
    assert!(found.sessions.is_empty());
    assert!(found.unlisted[0].missing, "{:?}", found.unlisted);
}

#[test]
fn never_reads_credential_files() {
    assert!(is_credential_file(Path::new(".codex/auth.json")));
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(dir.path(), "auth.json", &["{}"]);
    let err = ClaudeCode::new(dir.path().to_path_buf())
        .parse(&session_ref(&path), None, &Redactor::default(), &mut |_| {
            Ok(())
        })
        .unwrap_err();
    assert!(err.to_string().contains("credential"), "{err}");
}

/// A message blob whose 400th byte, counted after its type, falls inside "—"
/// (three bytes in UTF-8). A real transcript had one, and cutting the line
/// there to look for the hash crashed the whole scan.
#[test]
fn a_blob_with_a_wide_character_at_byte_400_is_indexed() {
    let dir = tempfile::tempdir().unwrap();
    let prefix = r#"{"type":"api-request-blob""#;
    let start = r#","sessionId":"s","hash":"h-wide","message":{"role":"user","content":""#;
    let pad = "a".repeat(399 - start.len());
    let line = format!(r#"{prefix}{start}{pad}— and more"}}}}"#);
    assert!(!line[prefix.len()..].is_char_boundary(400));
    let path = write_temp(dir.path(), "wide.jsonl", &[&line]);

    let mut hashes = Vec::new();
    ClaudeCode::new(dir.path().to_path_buf())
        .parse(
            &session_ref(&path),
            None,
            &Redactor::default(),
            &mut |item| {
                if let Parsed::Blob(blob) = item {
                    hashes.push(blob.hash);
                }
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(hashes, ["h-wide"]);
}

#[test]
#[ignore = "speed check: cargo test --release -p grace-core -- --ignored"]
fn parses_100mb_under_10s() {
    use std::io::BufWriter;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.jsonl");
    let template = fs::read_to_string(fixture("basic.jsonl")).unwrap();
    let big_output = "lorem ipsum dolor sit amet ".repeat(150);
    let mut file = BufWriter::new(fs::File::create(&path).unwrap());
    let mut written = 0usize;
    let mut block = 0usize;
    while written < 100 * 1024 * 1024 {
        for line in template.lines() {
            writeln!(file, "{line}").unwrap();
            written += line.len() + 1;
        }
        let extra = [
            format!(
                r#"{{"type":"api-request-blob","sessionId":"s","hash":"h{block}","message":{{"role":"user","content":"{big_output}"}}}}"#
            ),
            format!(
                r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_0001","content":"{big_output}"}}]}},"uuid":"r{block}"}}"#
            ),
        ];
        for line in extra {
            writeln!(file, "{line}").unwrap();
            written += line.len() + 1;
        }
        block += 1;
    }
    drop(file);

    let start = std::time::Instant::now();
    let mut items = 0u64;
    ClaudeCode::new(dir.path().to_path_buf())
        .parse(&session_ref(&path), None, &Redactor::default(), &mut |_| {
            items += 1;
            Ok(())
        })
        .unwrap();
    let elapsed = start.elapsed();
    eprintln!("parsed {written} bytes into {items} items in {elapsed:?}");
    assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
}
