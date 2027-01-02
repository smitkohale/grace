//! Antigravity's chats, from made-up databases and logs.

mod agy;
mod reading;

use agy::{added, call, chat, earlier, failed, id, pb, result, run, said, sent, used, you};
use grace_core::adapters::{Adapter, Antigravity};
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, SessionRow, Store};
use grace_core::{BoundaryKind, EventKind, Redactor, TaskStatus, ToolId};
use reading::Run;
use rusqlite::Connection;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

const WINDOWS_PROJECT: &str = r"C:\work\Maple & Moss";

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Home {
        Home {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    /// Antigravity's own folder: `antigravity`, `antigravity-cli`, …
    fn product(&self, name: &str) -> PathBuf {
        self.dir.path().join(".gemini").join(name)
    }

    fn app(&self) -> PathBuf {
        self.product("antigravity")
    }

    fn adapter(&self) -> Antigravity {
        Antigravity::new(self.dir.path().join(".gemini"))
    }

    fn read(&self, chat: &agy::Chat) -> Run {
        let path = chat.write(&self.app());
        reading::read(&self.adapter(), &path, None)
    }

    fn ids(&self) -> Vec<String> {
        let found = self.adapter().discover();
        let mut ids: Vec<_> = found
            .sessions
            .into_iter()
            .map(|one| one.session_id)
            .collect();
        ids.sort();
        ids
    }

    fn scanned(&self) -> (Store, Vec<SessionRow>) {
        let mut store = Store::open_in_memory().unwrap();
        self.scan(&mut store);
        let rows = store.list_sessions(&SessionQuery::default()).unwrap();
        (store, rows)
    }

    fn scan(&self, store: &mut Store) -> grace_core::scan::ScanReport {
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(self.adapter())];
        scan(store, &adapters, &Redactor::default(), &mut |_| {}).unwrap()
    }
}

fn summaries(run: &Run, kind: EventKind) -> Vec<&str> {
    let events = run.events.iter().filter(|event| event.kind == kind);
    events.map(|event| event.summary.as_str()).collect()
}

fn simple(n: u32) -> agy::Chat {
    let test = run("call_1", "npm test");
    chat(
        n,
        vec![
            you("Add a blue button"),
            added(98, ""),
            used(
                said("I'll run the tests.", std::slice::from_ref(&test)),
                1200,
                800,
            ),
            result(&test, "sample output"),
            used(said("The button is blue.", &[]), 1300, 800),
        ],
    )
    .gens(vec![
        earlier(&[2], "sample-model"),
        sent(&[4], "You are a sample.", &["Add a blue button"]),
    ])
}

// --- Where they are ---

#[test]
fn finds_the_chats_of_every_product() {
    let home = Home::new();
    for (n, product) in ["antigravity", "antigravity-cli", "antigravity-ide"]
        .into_iter()
        .enumerate()
    {
        simple(n as u32).write(&home.product(product));
    }
    assert_eq!(home.ids(), [id(0), id(1), id(2)]);
}

#[test]
fn a_chat_with_only_a_log_counts_too() {
    let home = Home::new();
    let log = simple(1).write_log(&home.app());
    let found = home.adapter().discover();
    assert_eq!(found.sessions.len(), 1);
    assert_eq!(found.sessions[0].path, log);
    assert_eq!(found.sessions[0].session_id, id(1));
}

#[test]
fn a_database_of_a_version_it_doesnt_know_leaves_the_log() {
    let home = Home::new();
    let mut newer = simple(1);
    newer.version = 2;
    newer.write(&home.app());
    let found = home.adapter().discover();
    assert_eq!(found.sessions[0].path, newer.log(&home.app()));
    let run = reading::read(&home.adapter(), &found.sessions[0].path, None);
    assert_eq!(
        summaries(&run, EventKind::UserMessage),
        ["Add a blue button"]
    );
}

/// Without a log, nothing says what's in it, and the scan says why.
#[test]
fn a_newer_database_without_a_log_is_reported() {
    let home = Home::new();
    let mut newer = simple(1);
    newer.version = 2;
    newer.write_db(&home.app());
    let mut store = Store::open_in_memory().unwrap();
    let report = home.scan(&mut store);
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(
        report.errors[0].contains("version 2"),
        "{:?}",
        report.errors
    );
}

#[test]
fn leaves_out_helper_chats() {
    let home = Home::new();
    simple(1).write(&home.app());
    simple(2).write(&home.app());
    for version in [3, 4] {
        agy::write_index(
            &home.app(),
            version,
            &[(&id(1), "", "", ""), (&id(2), &id(1), "", "")],
        );
        assert_eq!(home.ids(), [id(1)], "index version {version}");
    }
}

/// Without it, a helper's words could pass for the person's.
#[test]
fn reads_no_new_chats_while_the_index_cant_be_read() {
    let home = Home::new();
    simple(1).write(&home.app());
    let (mut store, rows) = home.scanned();
    assert_eq!(rows.len(), 1);
    simple(2).write(&home.app());
    agy::write_index(&home.app(), 3, &[(&id(2), &id(1), "", "")]);
    let index = home.app().join("conversation_summaries.db");
    fs::write(&index, [&b"SQLite format 3\0"[..], &[9; 500]].concat()).unwrap();
    let report = home.scan(&mut store);
    assert_eq!(report.unread.len(), 1, "{report:?}");
    let rows = store.list_sessions(&SessionQuery::default()).unwrap();
    assert_eq!(rows.len(), 1, "what she read before stays");
    assert_eq!(rows[0].session_id, id(1));
}

#[test]
fn never_opens_anything_but_chats() {
    let home = Home::new();
    simple(1).write(&home.app());
    let chats = home.app().join("conversations");
    for name in ["oauth_creds.db", "token.db", "notes.txt"] {
        fs::write(chats.join(name), "SENTINEL").unwrap();
    }
    fs::write(home.dir.path().join(".gemini/oauth_creds.json"), "{}").unwrap();
    assert_eq!(home.ids(), [id(1)]);
}

// --- The database ---

#[test]
fn reads_a_chat_from_its_database() {
    let home = Home::new();
    let run = home.read(&simple(1));
    assert_eq!(
        summaries(&run, EventKind::UserMessage),
        ["Add a blue button"]
    );
    assert_eq!(
        summaries(&run, EventKind::AssistantMessage),
        [
            "(thinking, 16 characters)",
            "I'll run the tests.",
            "(thinking, 16 characters)",
            "The button is blue."
        ]
    );
    assert_eq!(
        summaries(&run, EventKind::ToolCall),
        ["PowerShell: npm test"]
    );
    assert_eq!(
        summaries(&run, EventKind::ToolResult),
        ["PowerShell result: sample output"]
    );
    let info = &run.outcome.state.info;
    assert_eq!(info.project_path.as_deref(), Some(WINDOWS_PROJECT));
    assert_eq!(info.models, ["sample-model"]);
    assert_eq!(info.turns, 1);
    assert_eq!(info.started_at.as_deref(), Some("2026-01-02T03:04:05.000Z"));
    assert_eq!(
        info.last_active_at.as_deref(),
        Some("2026-01-02T03:04:09.000Z")
    );
    assert_eq!(info.title.as_deref(), Some("Add a blue button"));
    assert_eq!(run.boundaries.len(), 1);
    assert_eq!(run.boundaries[0].kind, BoundaryKind::SessionStart);
    assert!(
        run.outcome.stats.unknown.is_empty(),
        "{:?}",
        run.outcome.stats
    );
    // Each event says which step it's from.
    let steps: Vec<u64> = run.events.iter().map(|event| event.line_no).collect();
    assert_eq!(steps, [0, 2, 2, 2, 3, 4, 4]);
    let ids: Vec<_> = run
        .events
        .iter()
        .filter_map(|e| e.detail["tool_use_id"].as_str())
        .collect();
    assert_eq!(ids, ["call_1", "call_1"]);
}

/// The newest steps of a chat in use are only in its `-wal` file.
#[test]
fn reads_a_database_in_use_and_writes_nothing_beside_it() {
    let home = Home::new();
    let simple = simple(1);
    let path = simple.write(&home.app());
    fs::remove_file(&path).unwrap();
    let live = Connection::open(&path).unwrap();
    live.pragma_update(None, "journal_mode", "WAL").unwrap();
    live.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
    simple.fill(&live);
    let before = agy::everything_in(&home.app());
    assert!(
        before.iter().any(|(path, bytes, _)| {
            path.to_string_lossy().ends_with("-wal") && !bytes.is_empty()
        })
    );

    assert_eq!(home.ids(), [id(1)]);
    let run = reading::read(&home.adapter(), &path, None);
    assert_eq!(
        summaries(&run, EventKind::ToolCall),
        ["PowerShell: npm test"]
    );
    assert_eq!(agy::everything_in(&home.app()), before);
}

/// Nobody left a `-wal` or `-shm` behind, and neither does she.
#[test]
fn writes_nothing_beside_a_database_at_rest() {
    let home = Home::new();
    let path = simple(1).write(&home.app());
    let db = Connection::open(&path).unwrap();
    db.pragma_update(None, "journal_mode", "WAL").unwrap();
    drop(db);
    let before = agy::everything_in(&home.app());
    assert_eq!(before.len(), 2, "the database and the log");
    home.read_back(&path);
    assert_eq!(agy::everything_in(&home.app()), before);
}

impl Home {
    fn read_back(&self, path: &Path) -> Run {
        reading::read(&self.adapter(), path, None)
    }
}

#[test]
fn reads_steps_again_that_changed_since() {
    let home = Home::new();
    let mut chat = simple(1);
    let whole = chat.clone();
    chat.steps.truncate(4);
    chat.steps[2] = said("I'll", &[]);
    chat.steps[3].status = 2;
    chat.write(&home.app());
    let (mut store, rows) = home.scanned();
    let first = rows[0].id;
    whole.write(&home.app());
    // A file's time can stay the same this quickly.
    let report = home.scan(&mut store);
    assert_eq!(report.parsed, 1);
    let rows = store.list_sessions(&SessionQuery::default()).unwrap();
    assert_eq!((rows.len(), rows[0].id), (1, first));
    let detail = store.session_detail(first, None, 100).unwrap().unwrap();
    let said: Vec<_> = detail.events.iter().map(|e| e.summary.as_str()).collect();
    assert!(said.contains(&"I'll run the tests."), "{said:?}");
    assert!(!said.contains(&"I'll"), "{said:?}");
    assert_eq!(home.scan(&mut store).skipped, 1);
}

/// An event keeps its number when steps before it fill up, so a call that was
/// judged is never judged again, and a new one is never passed over.
#[test]
fn an_events_number_comes_from_its_step() {
    let home = Home::new();
    let whole = home.read(&simple(1));
    let mut partly = simple(1);
    partly.steps[2] = said("", &[run("call_1", "npm test")]);
    partly.steps[2].payload = pb().msg(
        20,
        pb().msg(
            7,
            pb().text(1, "call_1").text(2, "run_command").text(3, "{}"),
        ),
    );
    let partly = home.read(&partly);
    let call = |run: &Run| {
        let mut events = run.events.iter();
        events.find(|e| e.kind == EventKind::ToolCall).unwrap().seq
    };
    assert_eq!(call(&whole), call(&partly));
    let seqs: Vec<u64> = whole.events.iter().map(|e| e.seq).collect();
    assert!(seqs.is_sorted_by(|a, b| a < b), "{seqs:?}");
}

#[test]
fn damaged_data_never_crashes_and_leaves_what_can_be_read() {
    let home = Home::new();
    let whole = simple(1);
    let path = whole.write_db(&home.app());
    let db = Connection::open(&path).unwrap();
    for (n, bytes) in [
        vec![0xff; 40],                        // a number that never ends
        vec![0xa2, 0x01, 0xff, 0xff, 0x03, 1], // a length past the end
        vec![0x0b; 100_000],                   // groups, which nothing here uses
        vec![0x0a, 0x00],
        Vec::<u8>::new(),
    ]
    .into_iter()
    .enumerate()
    {
        db.execute(
            "INSERT INTO steps (idx, step_type, status, metadata, step_payload) VALUES (?1, 15, 3, ?2, ?2)",
            rusqlite::params![10 + n as i64, bytes],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO steps (idx, step_type, status, step_payload) VALUES (-5, 15, 3, 'text'), (9000000000, 15, 3, 7)",
        [],
    )
    .unwrap();
    drop(db);
    let run = home.read_back(&path);
    assert_eq!(
        summaries(&run, EventKind::ToolCall),
        ["PowerShell: npm test"]
    );
    assert!(run.outcome.stats.bad_lines >= 3, "{:?}", run.outcome.stats);
    assert!(run.events.iter().all(|event| event.line_no < 20));
}

#[test]
fn a_ruined_database_gives_way_to_the_log() {
    let home = Home::new();
    let chat = simple(1);
    let path = chat.write(&home.app());
    let mut bytes = fs::read(&path).unwrap();
    let len = bytes.len();
    bytes[100..len].fill(0x5a);
    fs::write(&path, bytes).unwrap();
    let run = home.read_back(&path);
    let shell = if cfg!(windows) { "PowerShell" } else { "Bash" };
    assert_eq!(
        summaries(&run, EventKind::ToolCall),
        [format!("{shell}: npm test")]
    );

    fs::remove_file(chat.log(&home.app())).unwrap();
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(home.scan(&mut store).errors.len(), 1);
}

#[test]
fn a_kind_of_step_it_doesnt_know_is_counted() {
    let home = Home::new();
    let mut chat = simple(1);
    chat.steps.push(agy::step(77, "SYSTEM"));
    let run = home.read(&chat);
    assert_eq!(run.outcome.stats.unknown["step_type/77"], 1);
}

// --- The log ---

#[test]
fn the_log_says_the_same_as_the_database() {
    let home = Home::new();
    let chat = simple(1);
    let from_db = home.read(&chat);
    let log = chat.write_log(&home.app());
    let from_log = home.read_back(&log);
    let told = |run: &Run| -> Vec<(EventKind, u64, String, Option<String>)> {
        let all = run.events.iter();
        all.map(|e| {
            (
                e.kind,
                e.line_no,
                e.summary.replace("PowerShell", "Bash"),
                e.timestamp.clone(),
            )
        })
        .collect()
    };
    assert_eq!(told(&from_db), told(&from_log));
}

#[test]
fn reads_a_log_out_of_order_with_broken_and_unfinished_lines() {
    let home = Home::new();
    let log = simple(1).write_log(&home.app());
    let text = fs::read_to_string(&log).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    lines.reverse();
    lines.insert(2, "{broken");
    let text = lines.join("\n") + "\n" + r#"{"step_index":9,"type":"USER_INP"#;
    fs::write(&log, text).unwrap();
    let run = home.read_back(&log);
    assert_eq!(run.events.len(), 7);
    assert!(run.events.is_sorted_by_key(|event| event.line_no));
    assert_eq!(run.outcome.stats.bad_lines, 1);
}

// --- What's in them ---

#[test]
fn the_voice_agents_words_arent_the_persons() {
    let home = Home::new();
    let run = home.read(&chat(
        1,
        vec![
            you("<talker_agent_context>\nThe user sounds happy.\n</talker_agent_context>\nMake it green"),
            said("Green it is.", &[]),
            you("<talker_agent_context>Only this.</talker_agent_context>"),
        ],
    ));
    let said = summaries(&run, EventKind::UserMessage);
    assert_eq!(said, ["Make it green", "(no text)"]);
    let info = &run.outcome.state.info;
    assert_eq!(info.turns, 2);
    assert_eq!(info.last_prompt.as_deref(), Some("Make it green"));
}

#[test]
fn a_fork_leaves_out_what_its_first_chat_has() {
    let home = Home::new();
    let first = simple(1);
    first.write(&home.app());
    let mut fork = simple(2);
    fork.steps.push(you("Now a red one"));
    fork.steps.push(said("Red.", &[]));
    fork.parent = Some(id(1));
    fork.log_from = 5;
    for with_log in [true, false] {
        let path = fork.write(&home.app());
        if !with_log {
            fs::remove_file(fork.log(&home.app())).unwrap();
        }
        let run = home.read_back(&path);
        assert_eq!(summaries(&run, EventKind::UserMessage), ["Now a red one"]);
        assert!(summaries(&run, EventKind::ToolCall).is_empty());
        let kinds: Vec<_> = run.boundaries.iter().map(|b| (b.kind, b.line_no)).collect();
        assert_eq!(
            kinds,
            [(BoundaryKind::SessionStart, 5), (BoundaryKind::Resume, 5)]
        );
        assert_eq!(run.boundaries[1].detail["from_session"], id(1));
        assert_eq!(
            run.outcome.state.info.title.as_deref(),
            Some("Now a red one")
        );
    }
}

#[test]
fn a_fork_with_nothing_new_says_nothing_yet() {
    let home = Home::new();
    let mut fork = simple(2);
    fork.parent = Some(id(1));
    fork.log_from = 5;
    let path = fork.write_db(&home.app());
    let run = home.read_back(&path);
    assert!(run.events.is_empty(), "{:?}", run.events);
    assert_eq!(run.outcome.state.info.last_prompt, None);
}

#[test]
fn a_models_name_is_short_and_clean() {
    let home = Home::new();
    let chat = simple(1).gens(vec![earlier(&[2], &"x".repeat(5_000))]);
    assert!(home.read(&chat).outcome.state.info.models.is_empty());
}

#[test]
fn commands_and_edits_go_by_the_names_the_checks_know() {
    let home = Home::new();
    let file = "c:\\work\\Maple & Moss\\menu.md";
    let calls = [
        call(
            "1",
            "write_to_file",
            json!({ "TargetFile": file, "CodeContent": "Chai" }),
        ),
        call(
            "2",
            "replace_file_content",
            json!({ "TargetFile": file, "TargetContent": "Chai", "ReplacementContent": "Tea" }),
        ),
        call(
            "3",
            "write_file",
            json!({ "Path": file, "Content": "Chai" }),
        ),
        call(
            "4",
            "edit_file",
            json!({ "Path": file, "SomethingElse": "Tea" }),
        ),
        call("5", "view_file", json!({ "AbsolutePath": file })),
    ];
    let mut steps = vec![you("Write the menu"), said("", &calls)];
    steps.extend(calls.iter().map(|call| result(call, "ok")));
    steps[4] = failed(steps[4].clone());
    let run = home.read(&chat(1, steps));
    let tools: Vec<_> = run
        .events
        .iter()
        .filter(|e| e.kind == EventKind::ToolCall)
        .map(|e| e.detail["tool"].as_str().unwrap())
        .collect();
    assert_eq!(tools, ["Write", "Edit", "Write", "Edit", "view_file"]);
    // The one that failed changed nothing, and looking isn't an edit.
    let edits: Vec<u64> = run.edits.iter().map(|edit| edit.line_no).collect();
    assert_eq!(edits, [1, 1, 1]);
    assert!(run.edits.iter().all(|edit| edit.path == file));
    assert_eq!(run.outcome.stats.unknown["tool_input/edit_file"], 1);
}

#[test]
fn keeps_the_task_list() {
    let home = Home::new();
    let plan = call(
        "1",
        "update_steps",
        json!({ "steps": [
            { "Title": "Read the menu", "Status": "STATUS_DONE" },
            { "description": "Add tea", "status": "IN_PROGRESS" },
            { "step": "Add prices", "status": "pending" },
        ] }),
    );
    let run = home.read(&chat(
        1,
        vec![
            you("Go"),
            said("", std::slice::from_ref(&plan)),
            result(&plan, "ok"),
        ],
    ));
    let tasks: Vec<_> = run
        .tasks
        .last()
        .unwrap()
        .iter()
        .map(|t| (t.text.as_str(), t.status))
        .collect();
    assert_eq!(
        tasks,
        [
            ("Read the menu", TaskStatus::Completed),
            ("Add tea", TaskStatus::InProgress),
            ("Add prices", TaskStatus::Pending)
        ]
    );
}

#[test]
fn another_model_is_a_context_change() {
    let home = Home::new();
    let run = home.read(
        &chat(
            1,
            vec![
                you("Hi"),
                said("Hello.", &[]),
                you("More"),
                said("Sure.", &[]),
            ],
        )
        .gens(vec![earlier(&[1], "one"), earlier(&[3], "two")]),
    );
    let last = run.boundaries.last().unwrap();
    assert_eq!((last.kind, last.line_no), (BoundaryKind::ModelSwitch, 3));
    assert_eq!(run.outcome.state.info.models, ["one", "two"]);
}

#[test]
fn a_checkpoint_is_a_compaction_only_when_the_context_shrank() {
    let home = Home::new();
    let with = |after: Option<u64>| {
        let mut steps = vec![
            you("Hi"),
            used(said("Hello.", &[]), 1_000, 60_000),
            added(23, "{{ CHECKPOINT 1 }} Earlier parts have been truncated."),
            said("No count here.", &[]),
        ];
        steps.extend(after.map(|after| used(said("On.", &[]), 1_000, after)));
        home.read(&chat(1, steps))
    };
    for (after, compactions) in [
        (Some(18_000), 1),
        (Some(62_000), 0),
        (Some(50_000), 0),
        (None, 0),
    ] {
        let run = with(after);
        assert_eq!(run.outcome.state.info.compactions, compactions, "{after:?}");
        let found: Vec<_> = run
            .boundaries
            .iter()
            .filter(|b| b.kind == BoundaryKind::Compaction)
            .collect();
        assert_eq!(found.len() as u32, compactions);
        assert!(found.iter().all(|b| b.line_no == 2));
        assert!(run.outcome.stats.unknown.is_empty());
    }
}

#[test]
fn takes_title_and_folder_from_the_index_when_the_chat_has_none() {
    let home = Home::new();
    let mut chat = simple(1);
    chat.folder = None;
    chat.write(&home.app());
    agy::write_index(
        &home.app(),
        3,
        &[(&id(1), "", "Blue button", "file:///c:/work/shop")],
    );
    let (_, rows) = home.scanned();
    assert_eq!(rows[0].title.as_deref(), Some("Blue button"));
    assert_eq!(rows[0].project_path.as_deref(), Some(r"C:\work\shop"));
    assert_eq!(rows[0].tool, ToolId::Antigravity);
}

#[test]
fn hides_secrets() {
    let home = Home::new();
    let secret = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    let login = run("1", &format!("login {secret}"));
    let run = home.read(&chat(
        1,
        vec![
            you(&format!("My key is {secret}")),
            said(
                &format!("Your key is {secret}"),
                std::slice::from_ref(&login),
            ),
            result(&login, secret),
        ],
    ));
    let all = reading::render(&run) + &serde_json::to_string(&run.outcome.state).unwrap();
    assert!(!all.contains(secret), "{all}");
}

/// How long a first scan of many chats takes, and the next one with nothing
/// new. `cargo test --release -p grace-core --test antigravity -- --ignored
/// --nocapture`
#[test]
#[ignore = "speed check: run in release with --ignored"]
fn scans_many_chats_within_budget() {
    let home = Home::new();
    let (mut bytes, words) = (0, "Sample words of an answer. ".repeat(40));
    for n in 0..200 {
        let mut steps = Vec::new();
        for turn in 0..40 {
            steps.push(you(&format!("Request {turn}: {words}")));
            for _ in 0..4 {
                let id = format!("call_{}", steps.len());
                let test = run(&id, "npm test");
                steps.push(used(said(&words, std::slice::from_ref(&test)), 900, 9_000));
                steps.push(result(&test, &words.repeat(2)));
            }
        }
        let last = steps.len() as u64 - 2;
        let request = vec![sent(&[last], &words.repeat(100), &[&words.repeat(100)])];
        let chat = chat(n, steps).gens(request);
        let db = chat.write(&home.app());
        for file in [db, chat.log(&home.app())] {
            bytes += fs::metadata(file).unwrap().len();
        }
    }
    let megabytes = bytes as f64 / 1e6;
    let mut store = Store::open(&home.dir.path().join("grace.db")).unwrap();
    let report = home.scan(&mut store);
    assert_eq!((report.parsed, report.errors.len()), (200, 0));
    println!("200 chats, {megabytes:.0} MB: {} ms", report.duration_ms);
    let again = home.scan(&mut store);
    assert_eq!(again.skipped, 200);
    println!("nothing new: {} ms", again.duration_ms);
    let limit = 10_000.0 * (megabytes / 100.0).max(1.0);
    assert!((report.duration_ms as f64) < limit, "over {limit} ms");

    let path = home
        .app()
        .join("conversations")
        .join(format!("{}.db", id(7)));
    Connection::open(path)
        .unwrap()
        .execute("UPDATE steps SET status = 7 WHERE idx = 2", [])
        .unwrap();
    let one = home.scan(&mut store);
    assert_eq!(one.parsed, 1);
    println!("one chat changed: {} ms", one.duration_ms);
}
