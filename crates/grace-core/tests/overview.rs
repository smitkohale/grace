//! The project page's Overview (spec §8.4): the last 7 days as a timeline,
//! each item citing where it came from.

mod common;

use common::{Fixture, NOW, Spec, ms};
use grace_core::overview::{self, Happened, TimelineItem};
use grace_core::resume::Cite;
use grace_core::{BoundaryKind, TaskStatus, ToolId, incidents, tasks};
use std::fs;
use std::path::Path;

fn timeline(f: &Fixture, project: &Path) -> Vec<TimelineItem> {
    let path = project.display().to_string();
    let projects = f.store.list_projects().unwrap();
    let id = projects.iter().find(|row| row.path == path).unwrap().id;
    overview::overview(&f.store, id, ms(NOW))
        .unwrap()
        .unwrap()
        .items
}

#[test]
fn the_overview_is_the_last_7_days_newest_first() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    fs::create_dir_all(maple.join(".grace")).unwrap();
    fs::write(
        maple.join(".grace").join("keep.toml"),
        "version = 1\n[[rules]]\nid = \"R1\"\ntext = \"Use pnpm, never npm.\"\n\
         [[decisions]]\nid = \"D1\"\ndate = 2026-12-15\ntext = \"Sell loose-leaf only.\"\n\
         [[decisions]]\nid = \"D2\"\ndate = 2026-11-01\ntext = \"An old one.\"\n",
    )
    .unwrap();
    f.session(
        &maple,
        Spec {
            id: "old",
            started: "2026-11-20T09:00:00.000Z",
            ended: "2026-11-20T10:00:00.000Z",
            prompts: &[("Long ago", 2)],
            ..Spec::default()
        },
    );
    let s1 = f.session(
        &maple,
        Spec {
            id: "s1",
            // Started before the 7 days, and still worked on in them.
            started: "2026-12-02T09:00:00.000Z",
            ended: "2026-12-16T10:00:00.000Z",
            prompts: &[("Price the teas", 3)],
            edits: &[("menu.md", 4), ("teas.md", 4), ("menu.md", 5)],
            boundaries: &[
                (BoundaryKind::SessionStart, 1, "2026-12-02T09:00:00.000Z"),
                (BoundaryKind::Compaction, 5, "2026-12-16T09:30:00.000Z"),
            ],
            ..Spec::default()
        },
    );
    let project = maple.display().to_string();
    let incident = incidents::flag(&mut f.store, s1, 1, "R1", None).unwrap();
    let task = tasks::add(&f.store, &project, "Call the café").unwrap();

    let items = timeline(&f, &maple);
    // The problem and the task were made just now, after NOW.
    assert_eq!(items.len(), 5, "{items:?}");
    let just_now: Vec<&Happened> = items[..2].iter().map(|item| &item.what).collect();
    assert!(just_now.contains(&&Happened::Problem {
        incident_id: incident,
        rule_id: "R1".into(),
        rule_text: "Use pnpm, never npm.".into(),
    }));
    assert!(just_now.contains(&&Happened::TaskAdded {
        task_id: task.id,
        text: "Call the café".into(),
    }));
    assert_eq!(
        items[2..],
        [
            TimelineItem {
                at: "2026-12-16T10:00:00.000Z".into(),
                what: Happened::Session {
                    session_ref: s1,
                    tool: ToolId::ClaudeCode,
                    title: None,
                    last_prompt: Some("Price the teas".into()),
                    // Two weeks and an hour.
                    duration_ms: Some(337 * 60 * 60 * 1000),
                    files_changed: 2,
                },
            },
            TimelineItem {
                at: "2026-12-16T09:30:00.000Z".into(),
                what: Happened::ContextChange {
                    change: BoundaryKind::Compaction,
                    source: Cite {
                        session_ref: s1,
                        line_no: 5,
                        turn: None,
                    },
                },
            },
            // A decision has a day, not a time.
            TimelineItem {
                at: "2026-12-15".into(),
                what: Happened::Decision {
                    id: "D1".into(),
                    text: "Sell loose-leaf only.".into(),
                },
            },
        ]
    );

    tasks::set_done(&f.store, task.id, true).unwrap();
    let done = Happened::TaskDone {
        text: "Call the café".into(),
        source: None,
    };
    assert!(timeline(&f, &maple).iter().any(|item| item.what == done));
    let missing = overview::overview(&f.store, 999, ms(NOW)).unwrap();
    assert!(missing.is_none());
}

#[test]
fn the_overview_shows_what_an_agent_finished_and_where() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let s1 = f.session(
        &maple,
        Spec {
            id: "s1",
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-16T10:00:00.000Z",
            tasks: &[
                ("Fix the loader", TaskStatus::Completed, 7),
                ("Add a test", TaskStatus::InProgress, 8),
                ("Tidy up", TaskStatus::Pending, 8),
            ],
            ..Spec::default()
        },
    );
    let done: Vec<Happened> = timeline(&f, &maple)
        .into_iter()
        .map(|item| item.what)
        .filter(|what| matches!(what, Happened::TaskDone { .. }))
        .collect();
    assert_eq!(
        done,
        [Happened::TaskDone {
            text: "Fix the loader".into(),
            source: Some(Cite {
                session_ref: s1,
                line_no: 7,
                turn: Some(1),
            }),
        }]
    );
}

#[test]
fn an_older_copy_of_a_session_adds_nothing_to_the_overview() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let copy = |file, ended, boundaries| Spec {
        id: "moved",
        file: Some(file),
        started: "2026-12-16T09:00:00.000Z",
        ended,
        prompts: &[("Price the teas", 3)],
        tasks: &[("Fix the loader", TaskStatus::Completed, 7)],
        boundaries,
        ..Spec::default()
    };
    let compacted = (BoundaryKind::Compaction, 5, "2026-12-16T09:10:00.000Z");
    let resumed = (BoundaryKind::Resume, 9, "2026-12-16T09:40:00.000Z");
    let (before, after) = ([compacted], [compacted, resumed]);
    f.session(&maple, copy("left", "2026-12-16T09:30:00.000Z", &before));
    let latest = f.session(&maple, copy("latest", "2026-12-16T10:00:00.000Z", &after));
    let items = timeline(&f, &maple);
    let refs: Vec<i64> = items
        .iter()
        .map(|item| match &item.what {
            Happened::Session { session_ref, .. } => *session_ref,
            Happened::ContextChange { source, .. } => source.session_ref,
            Happened::TaskDone { source, .. } => source.unwrap().session_ref,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(refs, [latest; 4], "{items:?}");
}

#[test]
fn a_session_that_moved_still_happened_in_its_first_folder() {
    let mut f = Fixture::new();
    let (maple, moved) = (f.project("Maple & Moss"), f.project("m3"));
    let compacted = [(BoundaryKind::Compaction, 5, "2026-12-16T09:10:00.000Z")];
    let mut copy = |folder: &Path, file, ended| {
        let spec = Spec {
            id: "moved",
            file: Some(file),
            started: "2026-12-16T09:00:00.000Z",
            ended,
            tasks: &[("Fix the loader", TaskStatus::Completed, 7)],
            boundaries: &compacted,
            ..Spec::default()
        };
        f.write(folder, spec);
    };
    copy(&maple, "older", "2026-12-16T09:20:00.000Z");
    copy(&maple, "left behind", "2026-12-16T09:30:00.000Z");
    copy(&moved, "latest", "2026-12-16T10:00:00.000Z");
    assert_eq!(timeline(&f, &maple).len(), 3, "each thing once");
    assert_eq!(timeline(&f, &moved).len(), 3);
}
