//! Tasks (spec §8.4): each session's task list as its agent left it, next
//! to the tasks people add themselves.

mod common;

use common::{Fixture, NOW, SECRET, Spec, ms};
use grace_core::{TaskStatus, resume, tasks};

/// Your tasks as the list shows them: open first, then done.
fn yours(f: &Fixture, project: &str) -> Vec<String> {
    tasks::list(&f.store, project)
        .unwrap()
        .yours
        .into_iter()
        .map(|task| match task.done_at {
            Some(_) => format!("done: {}", task.text),
            None => task.text,
        })
        .collect()
}

#[test]
fn your_tasks_can_be_added_finished_and_deleted_with_undo() {
    let f = Fixture::new();
    let project = f.project("Maple & Moss").display().to_string();
    let first = tasks::add(&f.store, &project, "Write the changelog").unwrap();
    let second = tasks::add(&f.store, &project, "  Call the café  ").unwrap();
    assert_eq!(second.text, "Call the café");
    assert_eq!(
        yours(&f, &project),
        ["Write the changelog", "Call the café"]
    );

    let done = tasks::set_done(&f.store, first.id, true).unwrap().unwrap();
    assert!(done.done_at.is_some());
    assert_eq!(
        yours(&f, &project),
        ["Call the café", "done: Write the changelog"],
        "open tasks first"
    );
    tasks::set_done(&f.store, first.id, false).unwrap().unwrap();
    assert_eq!(
        yours(&f, &project),
        ["Write the changelog", "Call the café"]
    );

    let deleted = tasks::delete(&f.store, second.id).unwrap().unwrap();
    assert_eq!(deleted.text, "Call the café");
    assert_eq!(yours(&f, &project), ["Write the changelog"]);
    tasks::restore(&f.store, second.id).unwrap().unwrap();
    assert_eq!(
        yours(&f, &project),
        ["Write the changelog", "Call the café"],
        "Undo brings a deleted task back"
    );

    assert!(tasks::set_done(&f.store, 999, true).unwrap().is_none());
    assert!(tasks::delete(&f.store, 999).unwrap().is_none());
    let other = f.project("Fern").display().to_string();
    assert!(yours(&f, &other).is_empty(), "each project has its own");
}

#[test]
fn a_task_is_kept_on_one_line_without_secrets() {
    let f = Fixture::new();
    let project = f.project("Maple & Moss").display().to_string();
    let task = tasks::add(
        &f.store,
        &project,
        &format!("Rotate {SECRET}\nthen tell the team"),
    )
    .unwrap();
    assert_eq!(task.text, "Rotate [redacted:api-key] then tell the team");
    let error = tasks::add(&f.store, &project, "  \n ").unwrap_err();
    assert_eq!(error.to_string(), "Write the task first.");
}

/// A task as the list shows it: words, status and line.
type Shown<'a> = (&'a str, TaskStatus, u64);

#[test]
fn the_list_has_each_sessions_latest_task_list() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let fern = f.project("Fern");
    f.session(
        &maple,
        Spec {
            id: "old",
            started: "2026-11-01T09:00:00.000Z",
            ended: "2026-11-01T10:00:00.000Z",
            tasks: &[("An old idea", TaskStatus::Pending, 2)],
            ..Spec::default()
        },
    );
    f.session(
        &maple,
        Spec {
            id: "a",
            file: Some("left behind"),
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-16T19:21:00.000Z",
            tasks: &[("Stale", TaskStatus::InProgress, 3)],
            ..Spec::default()
        },
    );
    let a = f.session(
        &maple,
        Spec {
            id: "a",
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            tasks: &[
                ("Plan it", TaskStatus::Completed, 4),
                ("Build it", TaskStatus::InProgress, 9),
            ],
            ..Spec::default()
        },
    );
    f.session(
        &maple,
        Spec {
            id: "b",
            started: "2026-12-16T07:00:00.000Z",
            ended: "2026-12-16T08:00:00.000Z",
            tasks: &[("Write docs", TaskStatus::Pending, 6)],
            ..Spec::default()
        },
    );
    f.session(
        &maple,
        Spec {
            id: "no list",
            started: "2026-12-17T10:30:00.000Z",
            ended: "2026-12-17T11:00:00.000Z",
            ..Spec::default()
        },
    );
    f.session(
        &fern,
        Spec {
            id: "fern",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T09:30:00.000Z",
            tasks: &[("Water it", TaskStatus::Pending, 2)],
            ..Spec::default()
        },
    );

    let list = tasks::list(&f.store, &maple.display().to_string()).unwrap();
    let sessions: Vec<(&str, Vec<Shown>)> = list
        .sessions
        .iter()
        .map(|session| {
            let tasks = session
                .tasks
                .iter()
                .map(|task| (task.text.as_str(), task.status, task.at.line_no))
                .collect();
            (session.session_id.as_str(), tasks)
        })
        .collect();
    assert_eq!(
        sessions,
        [
            (
                "a",
                vec![
                    ("Plan it", TaskStatus::Completed, 4),
                    ("Build it", TaskStatus::InProgress, 9),
                ]
            ),
            ("b", vec![("Write docs", TaskStatus::Pending, 6)]),
        ],
        "newest session first; not a copy left behind, nor one from more than 30 days before"
    );
    assert_eq!(list.sessions[0].session_ref, a);
    assert_eq!(list.sessions[0].tasks[1].at.session_ref, a);
}

#[test]
fn a_card_and_its_brief_show_your_open_tasks() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            prompts: &[("Price the teas", 3)],
            ..Spec::default()
        },
    );
    let project = maple.display().to_string();
    let first = tasks::add(&f.store, &project, "Write the changelog").unwrap();
    tasks::add(&f.store, &project, "Call the café").unwrap();
    tasks::set_done(&f.store, first.id, true).unwrap();

    let card = f.card("Maple & Moss");
    let open: Vec<&str> = card
        .your_tasks
        .iter()
        .map(|task| task.text.as_str())
        .collect();
    assert_eq!(open, ["Call the café"]);
    let brief = resume::brief(&card, ms(NOW));
    assert!(
        brief.contains("To-dos the person added: “Call the café”."),
        "{brief}"
    );
    assert!(!brief.contains("Write the changelog"), "{brief}");
}
