//! The SQLite store: migrations, writes, queries and drift records.

use grace_core::adapters::{
    Discovered, EditRef, ParseOutcome, ParseState, ParseStats, Parsed, SessionRef, TaskItem,
};
use grace_core::store::{SessionQuery, Store};
use grace_core::{Boundary, BoundaryKind, Event, EventKind, TaskStatus, ToolId};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::PathBuf;

const PROJECT: &str = r"C:\Users\Test User\Projects\Maple & Moss";

/// Named by its file, as Claude Code's are.
fn session(path: &str) -> SessionRef {
    let path = PathBuf::from(path);
    SessionRef {
        tool: ToolId::ClaudeCode,
        session_id: path.file_stem().unwrap().to_string_lossy().into_owned(),
        path,
        size: 100,
        mtime_ms: Some(1),
    }
}

fn event(seq: u64) -> Event {
    Event {
        seq,
        kind: EventKind::UserMessage,
        label: "user/prompt".into(),
        line_no: seq + 1,
        turn: Some(1),
        timestamp: Some(format!("2026-11-23T07:45:0{}.000Z", seq % 10)),
        uuid: None,
        parent_uuid: None,
        model: None,
        summary: format!("prompt {seq}"),
        detail: json!({}),
    }
}

fn outcome(session: &SessionRef, title: &str, next_seq: u64) -> ParseOutcome {
    let mut state = ParseState::new(&session.session_id);
    state.seq = next_seq;
    state.info.project_path = Some(PROJECT.into());
    state.info.title = Some(title.into());
    state.info.first_prompt = Some("Fix the sprite sheet loader".into());
    state.info.turns = 1;
    state.info.last_active_at = Some("2026-11-23T07:46:00.000Z".into());
    ParseOutcome {
        state,
        stats: ParseStats::default(),
    }
}

fn write(store: &mut Store, path: &str, events: u64) -> u64 {
    let session = session(path);
    store
        .write_session(&session, Some("4:abcd"), false, |writer, _| {
            writer.push(Parsed::Boundary(Boundary {
                kind: BoundaryKind::SessionStart,
                event_seq: 0,
                line_no: 1,
                timestamp: None,
                detail: json!({}),
            }))?;
            for seq in 0..events {
                writer.push(Parsed::Event(event(seq)))?;
            }
            Ok(outcome(&session, "Fix the sprite sheet", events))
        })
        .unwrap()
        .events_added
}

#[test]
fn migrations_are_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("new folder").join("grace.db");
    {
        let store = Store::open(&path).unwrap();
        assert_eq!(store.schema_version().unwrap(), 13);
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.schema_version().unwrap(), 13);
}

/// On a first run, a scan and a screen open the new database at the same
/// moment. Both must get a migrated store; in CI the scan once lost this race,
/// stored nothing, and the fixture project never appeared.
#[test]
fn a_new_database_opened_twice_at_once_is_migrated_once() {
    use std::sync::{Arc, Barrier};
    for round in 0..40 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grace.db");
        let start = Arc::new(Barrier::new(2));
        let openers: Vec<_> = (0..2)
            .map(|_| {
                let (path, start) = (path.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    Store::open(&path).and_then(|store| store.schema_version())
                })
            })
            .collect();
        for opener in openers {
            let version = opener
                .join()
                .unwrap()
                .unwrap_or_else(|err| panic!("round {round}: {err:#}"));
            assert_eq!(version, 13);
        }
    }
}

/// The desktop app can scan from two places at once (its own check, and a scan
/// the window asked for). Each writer must wait its turn instead of failing.
#[test]
fn two_scans_writing_at_once_both_finish() {
    use std::sync::{Arc, Barrier};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grace.db");
    drop(Store::open(&path).unwrap());
    let start = Arc::new(Barrier::new(2));
    let scans: Vec<_> = ["a", "b"]
        .into_iter()
        .map(|name| {
            let (path, start) = (path.clone(), start.clone());
            std::thread::spawn(move || -> anyhow::Result<()> {
                let mut store = Store::open(&path)?;
                start.wait();
                for n in 0..50 {
                    let session = session(&format!("{name}{n}.jsonl"));
                    store.write_session(&session, Some("4:abcd"), false, |writer, _| {
                        for seq in 0..20 {
                            writer.push(Parsed::Event(event(seq)))?;
                        }
                        Ok(outcome(&session, "Fix the sprite sheet", 20))
                    })?;
                }
                Ok(())
            })
        })
        .collect();
    for scan in scans {
        scan.join().unwrap().unwrap_or_else(|err| panic!("{err:#}"));
    }
    let store = Store::open(&path).unwrap();
    assert_eq!(store.list_projects().unwrap()[0].sessions, 100);
}

#[test]
fn write_and_list_roundtrip() {
    let mut store = Store::open_in_memory().unwrap();
    assert_eq!(write(&mut store, "/tmp/a.jsonl", 2), 2);
    let rows = store.list_sessions(&SessionQuery::default()).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.title.as_deref(), Some("Fix the sprite sheet"));
    assert_eq!(row.event_count, 2);
    assert_eq!(row.turns, 1);
    assert_eq!(row.tool, ToolId::ClaudeCode);
    let stored = store.stored("/tmp/a.jsonl").unwrap().expect("stored");
    assert_eq!(stored.file_size, 100);
    assert_eq!(stored.state.unwrap().seq, 2);
}

#[test]
fn paths_with_spaces_roundtrip() {
    let mut store = Store::open_in_memory().unwrap();
    let file = r"C:\Users\Test User\.claude\projects\C--Maple---Moss\s1.jsonl";
    write(&mut store, file, 1);
    let rows = store.list_sessions(&SessionQuery::default()).unwrap();
    assert_eq!(rows[0].project_path.as_deref(), Some(PROJECT));
    assert_eq!(rows[0].project_name.as_deref(), Some("Maple & Moss"));
    assert_eq!(rows[0].source_file, file);
    assert!(store.stored(file).unwrap().is_some());
    let by_project = store
        .list_sessions(&SessionQuery {
            project: Some(PROJECT.into()),
            ..SessionQuery::default()
        })
        .unwrap();
    assert_eq!(by_project.len(), 1);
}

#[test]
fn search_matches_title_prompt_and_project() {
    let mut store = Store::open_in_memory().unwrap();
    write(&mut store, "/tmp/a.jsonl", 1);
    let find = |q: &str| {
        store
            .list_sessions(&SessionQuery {
                q: Some(q.into()),
                ..SessionQuery::default()
            })
            .unwrap()
            .len()
    };
    assert_eq!(find("sprite"), 1);
    assert_eq!(find("LOADER"), 1);
    assert_eq!(find("maple &"), 1);
    assert_eq!(find("nothing like this"), 0);
    assert_eq!(find("50%_off"), 0);
}

#[test]
fn detail_pages_events() {
    let mut store = Store::open_in_memory().unwrap();
    write(&mut store, "/tmp/a.jsonl", 5);
    let id = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    let seqs = |after: Option<u64>| {
        let detail = store.session_detail(id, after, 2).unwrap().unwrap();
        (
            detail.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            detail.next_after,
            detail.boundaries.len(),
        )
    };
    assert_eq!(seqs(None), (vec![0, 1], Some(1), 1));
    assert_eq!(seqs(Some(1)), (vec![2, 3], Some(3), 1));
    assert_eq!(seqs(Some(3)), (vec![4], None, 1));
    assert!(store.session_detail(999, None, 10).unwrap().is_none());
}

#[test]
fn removing_missing_sessions_cascades() {
    let mut store = Store::open_in_memory().unwrap();
    write(&mut store, "/tmp/a.jsonl", 3);
    let found = Discovered {
        sessions: vec![session("/tmp/b.jsonl")],
        ..Discovered::default()
    };
    assert_eq!(store.remove_missing(ToolId::ClaudeCode, &found).unwrap(), 1);
    assert!(
        store
            .list_sessions(&SessionQuery::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn drift_is_recorded() {
    let store = Store::open_in_memory().unwrap();
    let unknown = BTreeMap::from([("future-thing".to_string(), 2u64)]);
    store
        .record_drift(ToolId::ClaudeCode, Some("2.1.330"), &unknown)
        .unwrap();
    store
        .record_drift(ToolId::ClaudeCode, Some("2.1.330"), &unknown)
        .unwrap();
    let rows = store.drift().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "future-thing");
    assert_eq!(rows[0].count, 4);
    assert_eq!(rows[0].version, "2.1.330");
}

#[test]
fn lists_projects_with_their_sessions() {
    let mut store = Store::open_in_memory().unwrap();
    write(&mut store, "a.jsonl", 1);
    write(&mut store, "b.jsonl", 1);
    let projects = store.list_projects().unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].name, "Maple & Moss");
    assert_eq!(projects[0].path, PROJECT);
    assert_eq!(projects[0].sessions, 2);
    assert_eq!(
        projects[0].last_active_at.as_deref(),
        Some("2026-11-23T07:46:00.000Z")
    );
    assert_eq!(
        store.project(projects[0].id).unwrap().unwrap().name,
        "Maple & Moss"
    );
    assert!(store.project(999).unwrap().is_none());
}

/// Where you left off (M3) reads each session's task list as the agent last
/// left it, and the files its edits changed, from the store. A new list
/// replaces the old one; each file is kept once, with its edit count and its
/// latest edit. Reading a session again from the start clears both.
#[test]
fn keeps_each_sessions_latest_tasks_and_its_edits() {
    let mut store = Store::open_in_memory().unwrap();
    let task = |text: &str, status, line_no| TaskItem {
        text: text.into(),
        status,
        line_no,
        turn: Some(1),
        timestamp: Some("2026-12-17T10:00:00.000Z".into()),
        key: None,
    };
    let edit = |path: &str, line_no| EditRef {
        path: path.into(),
        line_no,
        turn: Some(1),
        timestamp: None,
    };
    let session = session("a.jsonl");
    store
        .write_session(&session, None, false, |writer, _| {
            writer.push(Parsed::Tasks(vec![task("Plan", TaskStatus::InProgress, 2)]))?;
            writer.push(Parsed::Edit(edit("/p/a.rs", 3)))?;
            writer.push(Parsed::Tasks(vec![
                task("Plan", TaskStatus::Completed, 4),
                task("Build", TaskStatus::InProgress, 4),
            ]))?;
            writer.push(Parsed::Edit(edit("/p/a.rs", 5)))?;
            writer.push(Parsed::Edit(edit("/p/b.rs", 6)))?;
            Ok(outcome(&session, "Tasks", 0))
        })
        .unwrap();
    let id = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;

    let tasks: Vec<_> = store
        .session_tasks(id)
        .unwrap()
        .into_iter()
        .map(|t| (t.text, t.status, t.line_no))
        .collect();
    assert_eq!(
        tasks,
        [
            ("Plan".to_string(), TaskStatus::Completed, 4),
            ("Build".to_string(), TaskStatus::InProgress, 4),
        ]
    );
    let edits: Vec<_> = store
        .session_edits(id)
        .unwrap()
        .into_iter()
        .map(|e| (e.path, e.edits, e.line_no))
        .collect();
    // The most recently edited file first.
    assert_eq!(
        edits,
        [("/p/b.rs".to_string(), 1, 6), ("/p/a.rs".to_string(), 2, 5)]
    );

    store
        .write_session(&session, None, true, |_, _| {
            Ok(outcome(&session, "Tasks", 0))
        })
        .unwrap();
    assert!(store.session_tasks(id).unwrap().is_empty());
    assert!(store.session_edits(id).unwrap().is_empty());
}

/// Grace's folder holds what the person and their AIs wrote, so it's theirs
/// alone, also where one is there already.
#[cfg(unix)]
#[test]
fn graces_folder_is_the_persons_alone() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let rights =
        |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let home = dir.path().join("new");
    Store::open(&home.join("grace.db")).unwrap();
    assert_eq!(rights(&home), 0o700);

    std::fs::set_permissions(&home, PermissionsExt::from_mode(0o755)).unwrap();
    Store::open(&home.join("grace.db")).unwrap();
    assert_eq!(rights(&home), 0o700);

    // Something else can need the folder before the database is there.
    let home = dir.path().join("config first");
    grace_core::config::Config::default().save(&home).unwrap();
    assert_eq!(rights(&home), 0o700);
    let cli = dir.path().join("grace");
    std::fs::write(&cli, "grace").unwrap();
    let home = dir.path().join("hooks first");
    grace_core::sidecar::install(&cli, &home).unwrap();
    assert_eq!(rights(&home), 0o700);
}
