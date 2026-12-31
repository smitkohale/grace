//! Codex adapter tests on made-up samples, one per way Codex has written its
//! sessions, that mimic versions 0.98 to 0.180.

mod chat;
mod reading;

use chat::{
    Line, call, called, compacted, edited, item, model, program, program_said, prompt, ran,
    replaced, said, wrapped, you,
};
use grace_core::adapters::{Adapter, Codex, ParseState, SessionRef};
use grace_core::fingerprint::fnv1a64;
use grace_core::{BoundaryKind, Event, EventKind, Redactor, TaskStatus, ToolId};
use reading::{Run, fixture, render, write_temp};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// Commands and edits with a record each (0.180), called directly (0.146),
/// inside programs without records (0.176), and the older format (0.98).
const SAMPLES: [&str; 4] = [
    "items.jsonl",
    "direct.jsonl",
    "programs.jsonl",
    "legacy.jsonl",
];
/// The samples' project, as Codex in VS Code writes it.
const PROJECT: &str = r"c:\Users\Test User\Projects\Maple & Moss";

fn reader(path: &Path) -> Codex {
    Codex::new(path.parent().unwrap().to_path_buf())
}

fn parse_with(path: &Path, state: Option<ParseState>) -> Run {
    reading::read(&reader(path), path, state)
}

fn parse(path: &Path) -> Run {
    parse_with(path, None)
}

fn sample(name: &str) -> Run {
    parse(&fixture("codex", name))
}

/// A session of these payloads, after a header like the samples'.
fn session(header: Value, lines: &[Line]) -> Run {
    let dir = tempfile::tempdir().unwrap();
    parse(&write_session(dir.path(), header, lines))
}

fn write_session(dir: &Path, header: Value, lines: &[Line]) -> PathBuf {
    let path = dir.join("rollout.jsonl");
    fs::write(&path, chat::text(PROJECT, &header, lines)).unwrap();
    path
}

fn calls(run: &Run) -> Vec<&str> {
    summaries(run, EventKind::ToolCall)
}

fn summaries(run: &Run, kind: EventKind) -> Vec<&str> {
    let events = run.events.iter().filter(|event| event.kind == kind);
    events.map(|event| event.summary.as_str()).collect()
}

fn of_kind(run: &Run, kind: EventKind) -> Vec<&Event> {
    let events = run.events.iter();
    events.filter(|event| event.kind == kind).collect()
}

#[test]
fn reads_commands_and_edits_from_their_own_records() {
    insta::assert_snapshot!(render(&sample("items.jsonl")));
}

#[test]
fn reads_direct_calls() {
    insta::assert_snapshot!(render(&sample("direct.jsonl")));
}

#[test]
fn reads_small_programs_without_records() {
    insta::assert_snapshot!(render(&sample("programs.jsonl")));
}

#[test]
fn reads_the_older_format() {
    insta::assert_snapshot!(render(&sample("legacy.jsonl")));
}

/// Codex writes while Grace reads. Wherever a read stops, also inside a line
/// or between a call and its result, the next one carries on as if it had
/// been read in one go.
fn reads_the_same_in_two_parts(name: &str) {
    let bytes = fs::read(fixture("codex", name)).unwrap();
    reads_the_same_in_parts(name, &bytes);
}

fn reads_the_same_in_parts(name: &str, bytes: &[u8]) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, bytes).unwrap();
    let whole = parse(&path);
    let ends: Vec<usize> = (0..bytes.len()).filter(|i| bytes[*i] == b'\n').collect();
    for (index, end) in ends.iter().enumerate() {
        for extra in [1, 21] {
            let cut = (end + extra).min(bytes.len());
            fs::write(&path, &bytes[..cut]).unwrap();
            let first = parse(&path);
            assert_eq!(first.outcome.state.line_no, index as u64 + 1);
            // Grace keeps the state as JSON between reads.
            let kept = serde_json::to_string(&first.outcome.state).unwrap();
            fs::write(&path, bytes).unwrap();
            let second = parse_with(&path, Some(serde_json::from_str(&kept).unwrap()));

            let at = format!("{name}, cut after line {}", index + 1);
            assert_eq!([first.events, second.events].concat(), whole.events, "{at}");
            let boundaries = [first.boundaries, second.boundaries].concat();
            assert_eq!(boundaries, whole.boundaries, "{at}");
            assert_eq!([first.tasks, second.tasks].concat(), whole.tasks, "{at}");
            assert_eq!([first.edits, second.edits].concat(), whole.edits, "{at}");
            assert_eq!(second.outcome.state, whole.outcome.state, "{at}");
        }
    }
}

#[test]
fn reads_records_the_same_in_two_parts() {
    reads_the_same_in_two_parts("items.jsonl");
}

#[test]
fn reads_direct_calls_the_same_in_two_parts() {
    reads_the_same_in_two_parts("direct.jsonl");
}

#[test]
fn reads_programs_the_same_in_two_parts() {
    reads_the_same_in_two_parts("programs.jsonl");
}

#[test]
fn reads_the_older_format_the_same_in_two_parts() {
    reads_the_same_in_two_parts("legacy.jsonl");
}

#[test]
fn keeps_no_account_details() {
    for name in SAMPLES {
        let text = fs::read_to_string(fixture("codex", name)).unwrap();
        let run = sample(name);
        let kept = format!(
            "{:?}{:?}{:?}{:?}{}",
            run.events,
            run.boundaries,
            run.edits,
            run.tasks,
            serde_json::to_string(&run.outcome.state).unwrap()
        );
        assert!(!kept.contains("DO-NOT-KEEP"), "{name}");
        // The samples do hold them, apart from the one from before Codex did.
        assert_eq!(text.contains("DO-NOT-KEEP"), name != "direct.jsonl");
    }
}

#[test]
fn never_opens_the_sign_in_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_temp(dir.path(), "auth.json", &["{}"]);
    let session = reading::session_ref(&reader(&path), &path);
    let codex = reader(&path);
    let refused = [
        codex
            .parse(&session, None, &Redactor::default(), &mut |_| Ok(()))
            .unwrap_err(),
        codex.wanted(&session).unwrap_err(),
    ];
    for err in refused {
        assert!(err.to_string().contains("credential"), "{err}");
    }
}

#[test]
fn a_prompt_is_the_persons_words_without_the_editors_context() {
    let asked = "# Context from my IDE setup:\n\n## Active file: menu.md\n\n## My request for Codex:\nAdd the prices.\n";
    let run = session(json!({}), &[prompt(asked), prompt("And the cakes?")]);
    assert_eq!(
        summaries(&run, EventKind::UserMessage),
        ["Add the prices.", "And the cakes?"]
    );
    let info = &run.outcome.state.info;
    assert_eq!(info.title.as_deref(), Some("Add the prices."));
    assert_eq!(info.last_prompt.as_deref(), Some("And the cakes?"));
    assert_eq!(info.turns, 2);
}

#[test]
fn a_prompt_with_graces_note_is_a_hand_off() {
    let note = "Please carry on with my work in Maple & Moss, from where I left off. Grace wrote this note on 2026-12-29 09:59 UTC.\n\
        Last asked: “Add a price to every item”\n\
        Next step: carry on with what I last asked.\n\
        Grace hand-off 7K2F";
    let asked = format!(
        "# Context from my IDE setup:\n\n## Active file: menu.md\n\n## My request for Codex:\n{note}\n"
    );
    let run = session(
        json!({}),
        &[
            you(&asked),
            prompt(&asked),
            said("assistant", note),
            prompt("And the cakes?"),
        ],
    );
    let changes = run.boundaries.iter();
    let changes: Vec<_> = changes
        .map(|change| (change.kind, change.line_no, change.detail.to_string()))
        .collect();
    assert_eq!(
        changes,
        [
            (BoundaryKind::SessionStart, 3, "{}".to_string()),
            (BoundaryKind::Handoff, 3, r#"{"mark":"7K2F"}"#.to_string()),
        ]
    );
    let handed = of_kind(&run, EventKind::Handoff);
    assert_eq!((handed[0].turn, handed[0].line_no), (Some(1), 3));
    assert_eq!(handed[0].seq, run.boundaries[1].event_seq);
    assert_eq!(
        summaries(&run, EventKind::UserMessage),
        ["Add a price to every item", "And the cakes?"]
    );
    let info = &run.outcome.state.info;
    assert_eq!(info.title.as_deref(), Some("Add a price to every item"));
    assert_eq!(info.turns, 2);
}

/// Codex adds its own messages in the person's name. They aren't prompts.
#[test]
fn what_codex_adds_in_the_persons_name_is_not_a_prompt() {
    let old = |kind: &str| json!({ "type": "user_message", "message": "Added", "kind": kind });
    let run = session(
        json!({ "history_mode": "legacy" }),
        &[
            said("user", "<environment_context>\n</environment_context>"),
            ("event_msg", old("environment_context")),
            ("event_msg", old("user_instructions")),
            said("user", "Add the prices."),
            ("event_msg", old("plain")),
        ],
    );
    assert_eq!(summaries(&run, EventKind::UserMessage), ["Added"]);
    assert_eq!(run.outcome.state.info.turns, 1);
}

#[test]
fn a_prompt_that_is_only_a_picture_still_starts_a_turn() {
    let picture = json!({ "type": "local_image", "path": "C:\\menu.png" });
    let run = session(
        json!({}),
        &[
            item(json!({ "type": "UserMessage", "id": "u", "content": [picture] })),
            prompt("Now the prices."),
        ],
    );
    assert_eq!(
        summaries(&run, EventKind::UserMessage),
        ["(an image)", "Now the prices."]
    );
    let info = &run.outcome.state.info;
    assert_eq!(info.turns, 2);
    assert_eq!(info.title.as_deref(), Some("Now the prices."));
}

#[test]
fn an_edit_counts_once_it_worked() {
    let edited = |name| {
        let edits = sample(name).edits.into_iter();
        edits
            .map(|edit| (edit.path, edit.line_no))
            .collect::<Vec<_>>()
    };
    let capital = PROJECT.replacen('c', "C", 1);
    assert_eq!(
        edited("items.jsonl"),
        [
            (format!(r"{capital}\menu.md"), 20),
            (format!(r"{capital}\prices.md"), 20)
        ]
    );
    // The second edit, to cakes.md, didn't match the file.
    assert_eq!(
        edited("direct.jsonl"),
        [(format!(r"{PROJECT}\menu.md"), 13)]
    );
    assert_eq!(
        edited("programs.jsonl"),
        [(format!(r"{PROJECT}\menu.md"), 9)]
    );
    // One added, one moved and changed, one deleted.
    let here = "/home/test user/projects/maple-moss";
    assert_eq!(
        edited("legacy.jsonl"),
        ["prices.md", "menu.md", "old/menu.txt"].map(|file| (format!("{here}/{file}"), 15))
    );
}

#[test]
fn an_edit_the_person_turned_down_changed_nothing() {
    let change = json!({ "C:\\x\\menu.md": { "type": "add", "content": "Rs 40" } });
    let file_change = |status: &str| {
        item(json!({ "type": "FileChange", "id": status, "changes": change, "status": status }))
    };
    let run = session(
        json!({}),
        &[
            prompt("Go"),
            file_change("declined"),
            file_change("failed"),
            file_change("completed"),
        ],
    );
    assert_eq!(calls(&run).len(), 3);
    assert_eq!(run.edits.len(), 1);
    let errors: Vec<_> = of_kind(&run, EventKind::ToolResult)
        .iter()
        .map(|event| event.detail["is_error"].clone())
        .collect();
    assert_eq!(errors, [true, true, false]);
}

#[test]
fn keeps_the_plan_as_it_was_left() {
    let left = |name| {
        let tasks = sample(name).outcome.state.tasks.into_iter();
        tasks
            .map(|task| (task.text, task.status, task.line_no))
            .collect::<Vec<_>>()
    };
    let task = |text: &str, status, line| (text.to_string(), status, line);
    assert_eq!(
        left("direct.jsonl"),
        [
            task("Look at the menu", TaskStatus::Completed, 20),
            task("Add the prices", TaskStatus::InProgress, 20)
        ]
    );
    assert_eq!(
        left("programs.jsonl"),
        [
            task("Add the prices", TaskStatus::Completed, 11),
            task("Check the tests", TaskStatus::InProgress, 11)
        ]
    );
}

/// A plan has no record of its own, so it comes from the program, also in the
/// versions that keep a record of everything else.
#[test]
fn a_plan_inside_a_program_counts_next_to_records() {
    let code = r#"await tools.update_plan({plan: [{step: "Add the prices", status: "pending"}]});
const r = await tools.exec_command({cmd: "git status"});"#;
    let run = session(
        json!({}),
        &[
            prompt("Go"),
            program("call-1", code),
            ran("exec-1", &["bash", "-lc", "git status"], 0),
            program_said("call-1", "Script completed\nWall time 0 seconds\nOutput:\n"),
        ],
    );
    assert_eq!(run.outcome.state.tasks[0].text, "Add the prices");
    assert_eq!(calls(&run), ["update_plan", "Bash: git status"]);
}

#[test]
fn a_refused_command_is_marked() {
    let results = sample("items.jsonl").events;
    let refused: Vec<_> = results
        .iter()
        .filter(|event| event.detail["refused"] == true)
        .map(|event| (event.kind, event.line_no, &event.detail["tool_use_id"]))
        .collect();
    assert_eq!(
        refused,
        [(EventKind::ToolResult, 23, &json!("call-4"))],
        "the npm install"
    );

    // Called directly, and with Codex's other wording for other tools.
    let run = session(
        json!({}),
        &[
            prompt("Go"),
            call("call-1", "exec_command", json!({ "cmd": "npm install" })),
            called("call-1", json!("Command blocked by PreToolUse hook: R1")),
            call("call-2", "notes", json!({ "text": "x" })),
            called(
                "call-2",
                json!("Tool call blocked by PreToolUse hook: R1. Tool: notes"),
            ),
        ],
    );
    for result in of_kind(&run, EventKind::ToolResult) {
        assert_eq!(result.detail["refused"], true, "{}", result.summary);
        assert_eq!(result.detail["is_error"], true);
    }
}

/// Of a program's commands, only the one that didn't run was refused, and
/// those after it never started.
#[test]
fn a_refusal_names_the_command_that_did_not_run() {
    let code = r#"await tools.exec_command({cmd: "git status"});
await tools.exec_command({cmd: "npm install"});
await tools.exec_command({cmd: "git push"});"#;
    let run = session(
        json!({}),
        &[
            prompt("Go"),
            program("call-1", code),
            ran("exec-1", &["bash", "-lc", "git status"], 0),
            program_said(
                "call-1",
                "Script failed\nWall time 0 seconds\nOutput:\nScript error:\nCommand blocked by PreToolUse hook: R1",
            ),
        ],
    );
    assert_eq!(calls(&run), ["Bash: git status", "PowerShell: npm install"]);
    let last = run.events.last().unwrap();
    assert_eq!(last.detail["refused"], true);
    assert_eq!(last.detail["tool_use_id"], "call-1#2");
}

/// A program can print a log about refusals. That refused nothing.
#[test]
fn words_about_a_refusal_refuse_nothing() {
    let run = session(
        json!({ "history_mode": "legacy" }),
        &[
            program(
                "call-1",
                r#"text(await tools.exec_command({cmd: "npm install"}));"#,
            ),
            program_said(
                "call-1",
                "Script completed\nWall time 1 seconds\nOutput:\nThe log says: blocked by PreToolUse hook: R1",
            ),
        ],
    );
    let last = run.events.last().unwrap();
    assert_eq!(last.kind, EventKind::ToolResult);
    assert_ne!(last.detail["refused"], true);
}

#[test]
fn a_program_that_ran_nothing_adds_nothing_next_to_records() {
    let run = session(
        json!({}),
        &[
            prompt("Go"),
            program(
                "call-1",
                r#"if (false) await tools.exec_command({cmd: "npm install"});"#,
            ),
            program_said("call-1", "Script completed\nWall time 0 seconds\nOutput:\n"),
        ],
    );
    assert_eq!(calls(&run), [""; 0]);
}

/// The older format keeps no record of commands, so a program's own words
/// are all there is. Its edits do have one, and count once.
#[test]
fn a_program_in_the_older_format_is_read_from_its_words() {
    let code = r#"await tools.exec_command({cmd: "npm test"});
await tools.apply_patch("*** Begin Patch\n*** Add File: menu.md\n+Rs 40\n*** End Patch");"#;
    let change = json!({ format!(r"{PROJECT}\menu.md"): { "type": "add", "content": "Rs 40\n" } });
    let run = session(
        json!({ "history_mode": "legacy" }),
        &[
            (
                "event_msg",
                json!({ "type": "user_message", "message": "Go" }),
            ),
            program("call-1", code),
            (
                "event_msg",
                json!({ "type": "patch_apply_end", "call_id": "exec-1", "stdout": "Success.",
                    "stderr": "", "success": true, "changes": change, "status": "completed" }),
            ),
            program_said(
                "call-1",
                "Script completed\nWall time 0 seconds\nOutput:\nok",
            ),
        ],
    );
    let menu = format!(r"apply_patch: {PROJECT}\menu.md");
    assert_eq!(calls(&run), [menu.as_str(), "PowerShell: npm test"]);
    assert_eq!(run.edits.len(), 1);
}

/// A long program answers first that it's still running. Its commands count
/// once it's done, which a later `wait` says.
#[test]
fn a_long_program_is_read_when_it_ends() {
    let running = "Script running with cell ID 7\nWall time 10.0 seconds\nOutput:\n";
    let mut lines = vec![
        prompt("Go"),
        program("call-1", r#"await tools.exec_command({cmd: "npm test"});"#),
        program_said("call-1", running),
        call("call-2", "wait", json!({ "cell_id": "7" })),
        called("call-2", json!(running)),
        call("call-3", "wait", json!({ "cell_id": "7" })),
    ];
    let header = json!({ "cli_version": "0.176.0-alpha.10" });
    assert_eq!(calls(&session(header.clone(), &lines)), [""; 0]);

    let done = json!([
        { "type": "input_text", "text": "Script completed\nWall time 0.1 seconds\nOutput:\n" },
        { "type": "input_text", "text": "3 tests passed" },
    ]);
    lines.push(called("call-3", done));
    let run = session(header, &lines);
    assert_eq!(calls(&run), ["PowerShell: npm test"]);
    assert_eq!(
        summaries(&run, EventKind::ToolResult),
        ["PowerShell result: 3 tests passed"]
    );
    assert_eq!(of_kind(&run, EventKind::ToolCall)[0].line_no, 3);
}

/// Stopped before it answered: the person's next prompt ends the wait.
#[test]
fn an_unanswered_program_counts_at_the_next_prompt() {
    let lines = [
        prompt("Go"),
        program("call-1", r#"await tools.exec_command({cmd: "npm test"});"#),
        prompt("Stop"),
    ];
    let run = session(json!({ "cli_version": "0.176.0-alpha.10" }), &lines);
    let kinds: Vec<_> = run.events.iter().map(|e| (e.kind, e.turn)).collect();
    assert_eq!(
        kinds,
        [
            (EventKind::UserMessage, Some(1)),
            (EventKind::ToolCall, Some(1)),
            (EventKind::UserMessage, Some(2)),
        ]
    );
}

#[test]
fn what_the_person_ran_is_not_the_ais() {
    let run = sample("items.jsonl");
    assert!(!render(&run).contains("npm --version"));
}

#[test]
fn names_the_shell_that_ran_a_command() {
    let run = session(
        json!({}),
        &[
            prompt("Go"),
            ran(
                "e1",
                &[r"C:\W\powershell.exe", "-NoProfile", "-Command", "dir"],
                0,
            ),
            ran("e2", &["/usr/bin/bash", "-lc", "ls -la"], 0),
            ran("e3", &["pwsh", "-Command", "ls"], 0),
            ran("e4", &["cmd.exe", "/c", "dir"], 0),
            ran("e5", &["/bin/zsh", "-c", "ls"], 0),
            ran("e6", &["git", "commit", "-m", "Add the prices"], 0),
            // Codex sets PowerShell's output to UTF-8 first; the AI didn't.
            ran(
                "e7",
                &[
                    "pwsh",
                    "-Command",
                    "try { [Console]::OutputEncoding=[System.Text.Encoding]::UTF8 } catch {}\nls",
                ],
                0,
            ),
        ],
    );
    assert_eq!(
        calls(&run),
        [
            "PowerShell: dir",
            "Bash: ls -la",
            "PowerShell: ls",
            "PowerShell: dir",
            "Bash: ls",
            "Bash: git commit -m 'Add the prices'",
            "PowerShell: ls",
        ]
    );
}

/// With no word on the shell, a folder on a drive means Windows.
#[test]
fn guesses_the_shell_from_the_folder() {
    let command = || {
        [
            prompt("Go"),
            call("c1", "shell_command", json!({ "command": "ls" })),
        ]
    };
    assert_eq!(calls(&session(json!({}), &command())), ["PowerShell: ls"]);
    let linux = json!({ "cwd": "/home/test/maple" });
    assert_eq!(calls(&session(linux, &command())), ["Bash: ls"]);
}

/// Typing into a running program is a call; only looking whether it's done
/// isn't.
#[test]
fn polling_is_not_a_call() {
    let run = session(
        json!({}),
        &[
            prompt("Go"),
            call("c1", "write_stdin", json!({ "session_id": 1, "chars": "" })),
            called("c1", json!("Process running with session ID 1")),
            call(
                "c2",
                "write_stdin",
                json!({ "session_id": 1, "chars": "y\n" }),
            ),
            called("c2", json!("Process exited with code 0\nOutput:\nok")),
        ],
    );
    assert_eq!(calls(&run), ["write_stdin: y"]);
    assert_eq!(
        summaries(&run, EventKind::ToolResult),
        ["write_stdin result: ok"]
    );
}

fn agents(text: &str) -> String {
    wrapped(PROJECT, text)
}

/// Each time Codex gives its model the rules, with what the text was.
fn loads(run: &Run) -> Vec<(u64, u64, &str)> {
    let loads = of_kind(run, EventKind::InstructionLoad).into_iter();
    loads
        .map(|load| {
            let chars = load.detail["chars"].as_u64().unwrap();
            (load.line_no, chars, load.detail["hash"].as_str().unwrap())
        })
        .collect()
}

#[test]
fn follows_the_rules_through_a_session() {
    let run = session(
        json!({}),
        &[
            said("user", &agents("One")),
            prompt("Go"),
            compacted(&[said("user", &agents("One"))]),
            said("user", &agents(&replaced("Three"))),
            said("user", chat::REMOVED),
        ],
    );
    let (one, three, none) = (fnv1a64(b"One"), fnv1a64(b"Three"), fnv1a64(b""));
    assert_eq!(
        loads(&run),
        [
            (2, 3, &*one),
            (4, 3, &*one),
            (5, 5, &*three),
            (6, 0, &*none)
        ]
    );
    let details: Vec<_> = of_kind(&run, EventKind::InstructionLoad)
        .iter()
        .map(|load| (load.detail["path"].clone(), load.detail["removed"].clone()))
        .collect();
    let path = json!(format!(r"{PROJECT}\AGENTS.md"));
    assert_eq!(details[2], (path, Value::Null));
    assert_eq!(details[3], (json!("AGENTS.md"), json!(true)));
}

/// Each context change: what it was, and its line.
fn changes(run: &Run) -> Vec<(BoundaryKind, u64)> {
    let changes = run.boundaries.iter();
    changes
        .map(|change| (change.kind, change.line_no))
        .collect()
}

/// Codex gives its model a changed AGENTS.md in the middle of a chat. Once
/// the model has been at work with the old one, that's a context change.
#[test]
fn a_changed_agents_md_is_a_context_change() {
    use BoundaryKind::{Compaction, InstructionsChanged, SessionStart};
    let one = said("user", &agents("One"));
    let two = said("user", &agents(&replaced("Two")));
    let three = said("user", &agents(&replaced("Three")));
    let removed = said("user", chat::REMOVED);
    let answer = said("assistant", "Done.");
    let after = |more: &[&Line]| {
        let mut lines = vec![one.clone(), prompt("Go"), answer.clone()];
        lines.extend(more.iter().copied().cloned());
        changes(&session(json!({}), &lines))
    };
    let start = (SessionStart, 2);

    assert_eq!(after(&[&two]), [start, (InstructionsChanged, 5)]);
    assert_eq!(after(&[&removed]), [start, (InstructionsChanged, 5)]);
    // Codex can also send the same rules again.
    assert_eq!(after(&[&one]), [start]);
    // Two changes before the model goes on are one to it.
    assert_eq!(after(&[&two, &three]), [start, (InstructionsChanged, 5)]);
    assert_eq!(
        after(&[&two, &answer, &three]),
        [start, (InstructionsChanged, 5), (InstructionsChanged, 7)]
    );
    // What comes with a compaction belongs to it.
    let made_room = compacted(std::slice::from_ref(&two));
    assert_eq!(after(&[&made_room]), [start, (Compaction, 5)]);
    let made_room = compacted(&[]);
    assert_eq!(after(&[&made_room, &two]), [start, (Compaction, 5)]);
}

#[test]
fn a_first_agents_md_can_come_late() {
    use BoundaryKind::{InstructionsChanged, SessionStart};
    let one = said("user", &agents("One"));
    let run = session(
        json!({}),
        &[prompt("Go"), said("assistant", "Done."), one.clone()],
    );
    assert_eq!(changes(&run), [(SessionStart, 2), (InstructionsChanged, 4)]);
    // The change comes with the rules it brought.
    let load = of_kind(&run, EventKind::InstructionLoad)[0];
    let change = &run.boundaries[1];
    assert_eq!((change.event_seq, change.line_no), (load.seq, load.line_no));

    // One that never applied can't stop applying.
    let removed = said("user", chat::REMOVED);
    let run = session(
        json!({}),
        &[prompt("Go"), said("assistant", "Done."), removed],
    );
    assert_eq!(changes(&run), [(SessionStart, 2)]);
}

#[test]
fn a_new_model_and_new_rules_are_two_changes() {
    use BoundaryKind::{InstructionsChanged, ModelSwitch, SessionStart};
    let run = session(
        json!({}),
        &[
            model("gpt-6-luna"),
            said("user", &agents("One")),
            prompt("Go"),
            said("assistant", "Done."),
            model("gpt-6-terra"),
            said("user", &agents(&replaced("Two"))),
        ],
    );
    assert_eq!(
        changes(&run),
        [
            (SessionStart, 3),
            (ModelSwitch, 6),
            (InstructionsChanged, 7)
        ]
    );
}

/// The record of a command can come long after the model asked for it. What
/// the model knew when it asked is what counts.
#[test]
fn a_record_says_when_its_command_was_asked_for() {
    let npm = ran("exec-1", &["bash", "-lc", "npm install"], 0);
    let over = "Script completed\nWall time 10.1 seconds\nOutput:\n";
    let install = chat::runs("call-1", "npm install");
    let asked = |lines: &[&Line]| {
        let lines: Vec<Line> = lines.iter().copied().cloned().collect();
        let run = session(json!({}), &lines);
        let calls = of_kind(&run, EventKind::ToolCall);
        assert_eq!(calls.len(), 1, "{calls:?}");
        (calls[0].line_no, calls[0].detail["asked"].as_u64())
    };
    let go = prompt("Go");

    // The program waits for it.
    let done = program_said("call-1", over);
    assert_eq!(asked(&[&go, &install, &npm, &done]), (4, Some(3)));
    // It goes on after its program is over, also into the next turn.
    let room = compacted(&[]);
    assert_eq!(asked(&[&go, &install, &done, &room, &npm]), (6, Some(3)));
    assert_eq!(asked(&[&go, &install, &go, &npm]), (5, Some(3)));
    // Called without a program, it's on the line where it was asked for.
    let direct = call("exec-1", "exec_command", json!({ "cmd": "npm install" }));
    assert_eq!(asked(&[&go, &direct, &npm]), (3, None));
}

/// The rules changed, and a command still ran when its program was over.
#[test]
fn reads_a_changing_chat_the_same_in_two_parts() {
    let lines = [
        said("user", &agents("One")),
        prompt("Go"),
        chat::runs("call-1", "npm install"),
        program_said(
            "call-1",
            "Script completed\nWall time 10.1 seconds\nOutput:\n",
        ),
        said("user", &agents(&replaced("Two"))),
        ran("exec-1", &["bash", "-lc", "npm install"], 0),
        said("user", &agents("Two")),
        said("assistant", "Done."),
        said("user", chat::REMOVED),
        edited(
            "exec-2",
            json!({ "menu.md": { "type": "delete", "content": "" } }),
        ),
    ];
    let text = chat::text(PROJECT, &json!({}), &lines);
    reads_the_same_in_parts("rollout.jsonl", text.as_bytes());
}

#[test]
fn reads_the_rules_in_their_oldest_wrapping() {
    let text = "<user_instructions>\n\nOne\n\n</user_instructions>";
    let run = session(json!({}), &[said("user", text)]);
    assert_eq!(loads(&run), [(2, 3, &*fnv1a64(b"One"))]);
}

#[test]
fn a_forked_chat_starts_with_a_context_change() {
    let run = session(
        json!({ "forked_from_id": "01a2c000-0000-7000-8000-000000000001" }),
        &[prompt("Go")],
    );
    let kinds: Vec<_> = run.boundaries.iter().map(|b| b.kind).collect();
    assert_eq!(kinds, [BoundaryKind::SessionStart, BoundaryKind::Resume]);
    assert_eq!(
        run.boundaries[1].detail["from_session"],
        "01a2c000-0000-7000-8000-000000000001"
    );
}

/// Going back in a chat makes a new file, which keeps the chat's id and goes
/// on from part of the first file.
#[test]
fn a_chat_that_went_back_continues_its_first_file() {
    let first = "01a2c000-0000-7000-8000-000000000001";
    let base = json!({ "thread_id": first, "end_ordinal_exclusive": 9, "end_byte_offset": 900 });
    let run = session(
        json!({ "id": first, "history_base": base }),
        &[prompt("Go")],
    );
    assert_eq!(
        run.boundaries[1].detail,
        json!({ "from_session": first, "via": "revert" })
    );
    // What rules it had there isn't in this file, but that they went is.
    let run = session(
        json!({ "history_base": base }),
        &[
            prompt("Go"),
            said("assistant", "Done."),
            said("user", chat::REMOVED),
        ],
    );
    let last = run.boundaries.last().unwrap();
    assert_eq!(last.kind, BoundaryKind::InstructionsChanged);
}

/// Older forks repeat the first chat's header after their own.
#[test]
fn only_the_first_header_counts() {
    let other =
        json!({ "id": "other", "cwd": "C:\\Other", "cli_version": "0.1.0", "forked_from_id": "x" });
    let run = session(json!({}), &[("session_meta", other), prompt("Go")]);
    let info = &run.outcome.state.info;
    assert_eq!(info.project_path.as_deref(), Some(PROJECT));
    assert_eq!(info.version.as_deref(), Some("0.180.0"));
    assert_eq!(run.boundaries.len(), 1);
}

#[test]
fn hides_secrets() {
    let key = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    let patch = format!("*** Begin Patch\n*** Add File: {key}.md\n+{key}\n*** End Patch");
    let run = session(
        json!({ "cli_version": "0.176.0-alpha.10" }),
        &[
            prompt(&format!("My key is {key}")),
            call(
                "c1",
                "exec_command",
                json!({ "cmd": format!("echo {key}") }),
            ),
            called(
                "c1",
                json!(format!("Process exited with code 0\nOutput:\n{key}")),
            ),
            program(
                "c2",
                &format!("await tools.exec_command({{cmd: \"echo {key}\"}});"),
            ),
            call("c3", "apply_patch", json!({ "input": patch })),
            call(
                "c4",
                "update_plan",
                json!({ "plan": [{ "step": key, "status": "pending" }] }),
            ),
        ],
    );
    // The program still waits for its answer, in the state.
    let state = serde_json::to_string(&run.outcome.state).unwrap();
    assert!(state.contains("echo [redacted"), "{state}");
    let kept = format!("{:?}{:?}{state}", run.events, run.tasks);
    assert!(!kept.contains("AbCdEf0123456789"), "{kept}");
}

#[test]
fn counts_what_it_does_not_know_and_reads_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_session(
        dir.path(),
        json!({}),
        &[
            ("future_line", json!({ "text": "x" })),
            ("event_msg", json!({ "type": "future_event" })),
            item(json!({ "type": "FutureItem", "id": "f" })),
            ("response_item", json!({ "type": "future_call" })),
            prompt("Go"),
        ],
    );
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replacen('\n', "\nnot json\n[1]\n{}\n", 1)).unwrap();
    let run = parse(&path);
    assert_eq!(summaries(&run, EventKind::UserMessage), ["Go"]);
    let stats = &run.outcome.stats;
    assert_eq!(stats.bad_lines, 2);
    let unknown: Vec<_> = stats.unknown.keys().map(String::as_str).collect();
    assert_eq!(
        unknown,
        [
            "(no type)",
            "event/future_event",
            "future_line",
            "item/FutureItem",
            "response_item/future_call"
        ]
    );
}

fn header(fields: Value) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let path = write_session(dir.path(), fields, &[]);
    let codex = reader(&path);
    codex.wanted(&reading::session_ref(&codex, &path)).unwrap()
}

/// Codex runs chats of its own beside the person's: helpers, reviews of
/// risky commands, and its memory. They aren't the person's sessions.
#[test]
fn leaves_out_the_chats_codex_runs_on_the_side() {
    for theirs in [
        json!({}),
        json!({ "thread_source": "user" }),
        json!({ "thread_source": "tui_side_chat" }),
        json!({ "source": "cli" }),
        json!({ "source": { "custom": "my-tool" } }),
    ] {
        assert!(header(theirs.clone()), "{theirs}");
    }
    for side in [
        json!({ "thread_source": "guardian_review" }),
        json!({ "thread_source": "subagent" }),
        json!({ "thread_source": "memory_consolidation" }),
        json!({ "source": { "subagent": "review" } }),
        json!({ "source": { "subagent": { "thread_spawn": { "depth": 1 } } } }),
        json!({ "source": { "internal": "memory_consolidation" } }),
    ] {
        assert!(!header(side.clone()), "{side}");
    }
}

#[test]
fn a_header_still_being_written_decides_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = write_session(dir.path(), json!({}), &[]);
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, &text[..text.len() - 20]).unwrap();
    let codex = reader(&path);
    let session = reading::session_ref(&codex, &path);
    assert!(!codex.wanted(&session).unwrap());
}

const ID: &str = "01a2c0fa-e8a7-7bb0-b77f-1ac0e68ce5bf";

#[test]
fn finds_sessions_by_day_and_archived_ones() {
    let dir = tempfile::tempdir().unwrap();
    let day = dir.path().join("sessions/2026/12/29");
    let archive = dir.path().join("archived_sessions");
    fs::create_dir_all(&day).unwrap();
    fs::create_dir_all(&archive).unwrap();
    let old = ID.replacen("01", "00", 1);
    let name = |id: &str| format!("rollout-2026-12-29T14-16-41-{id}.jsonl");
    fs::write(day.join(name(ID)), "{}\n").unwrap();
    fs::write(day.join("notes.jsonl"), "{}\n").unwrap();
    fs::write(archive.join(name(&old)), "{}\n").unwrap();
    fs::write(dir.path().join("auth.json"), "{}").unwrap();
    // Codex can compress old sessions. Grace can't read those, but knows them.
    let packed = ID.replacen("01", "0f", 1);
    fs::write(day.join(format!("{}.zst", name(&packed))), "x").unwrap();

    let found = Codex::new(dir.path().to_path_buf()).discover();
    assert!(found.unlisted.is_empty(), "{:?}", found.unlisted);
    let mut ids: Vec<_> = found.sessions.iter().map(|s| &*s.session_id).collect();
    ids.sort();
    assert_eq!(ids, [old.as_str(), ID]);
    assert!(found.sessions.iter().all(|s| s.tool == ToolId::Codex));
    assert_eq!(found.compressed, [packed]);
}

#[test]
fn missing_folders_are_named() {
    let dir = tempfile::tempdir().unwrap();
    let named = |home: PathBuf| -> Vec<PathBuf> {
        let found = Codex::new(home).discover();
        assert!(found.sessions.is_empty());
        assert!(found.unlisted.iter().all(|folder| folder.missing));
        found.unlisted.into_iter().map(|f| f.folder).collect()
    };
    // Codex makes the archive the first time someone archives a chat.
    let home = dir.path().to_path_buf();
    assert_eq!(named(home.clone()), [home.join("sessions")]);
    // With all of Codex's folder away, archived chats may be away with it.
    let away = home.join("away");
    let both = ["sessions", "archived_sessions"].map(|name| away.join(name));
    assert_eq!(named(away), both);
}

#[test]
#[ignore = "speed check: cargo test --release -p grace-core -- --ignored"]
fn parses_100mb_of_codex_under_10s() {
    use std::io::{BufWriter, Write};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("big.jsonl");
    let samples = SAMPLES.map(|name| fs::read_to_string(fixture("codex", name)).unwrap());
    let output = "lorem ipsum dolor sit amet ".repeat(150);
    let big = [
        json!({ "timestamp": "t", "type": "world_state", "payload": { "state": output } }),
        json!({ "timestamp": "t", "type": "response_item", "payload":
            { "type": "function_call_output", "call_id": "x", "output": output } }),
    ];
    let mut file = BufWriter::new(fs::File::create(&path).unwrap());
    let mut written = 0usize;
    while written < 100 * 1024 * 1024 {
        for text in &samples {
            file.write_all(text.as_bytes()).unwrap();
            written += text.len();
        }
        for line in &big {
            let line = format!("{line}\n");
            file.write_all(line.as_bytes()).unwrap();
            written += line.len();
        }
    }
    drop(file);

    let codex = reader(&path);
    let session: SessionRef = reading::session_ref(&codex, &path);
    let start = std::time::Instant::now();
    let mut items = 0u64;
    codex
        .parse(&session, None, &Redactor::default(), &mut |_| {
            items += 1;
            Ok(())
        })
        .unwrap();
    let elapsed = start.elapsed();
    eprintln!("parsed {written} bytes into {items} items in {elapsed:?}");
    assert!(elapsed.as_secs() < 10, "took {elapsed:?}");
}
