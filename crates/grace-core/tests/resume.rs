//! Where you left off (spec §8.4): Home's cards, the suggested next step,
//! uncommitted changes and the brief for a new session. No AI anywhere.

mod common;

use common::{Fixture, NOW, SECRET, Spec, ms};
use grace_core::manifest::{self, Check, Delivery, Manifest, Status};
use grace_core::resume::{
    self, Cite, FileChange, LostRule, NeedsALook, NextStep, Uncommitted, UncommittedFile,
};
use grace_core::store::SessionQuery;
use grace_core::{BoundaryKind, TaskStatus, ToolId, incidents};
use std::fs;
use std::path::Path;
use std::process::Command;

fn keep_r1(project: &Path) {
    fs::create_dir_all(project.join(".grace")).unwrap();
    fs::write(
        project.join(".grace").join("keep.toml"),
        "version = 1\n[[rules]]\nid = \"R1\"\ntext = \"Use pnpm, never npm.\"\n",
    )
    .unwrap();
}

fn two_files() -> Uncommitted {
    Uncommitted {
        files: vec![
            UncommittedFile {
                path: "notes.md".into(),
                change: FileChange::Untracked,
            },
            UncommittedFile {
                path: "src/main.rs".into(),
                change: FileChange::Modified,
            },
        ],
    }
}

#[test]
fn home_has_a_card_for_each_project_worked_on_in_the_last_30_days() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let fern = f.project("Fern");
    let oak = f.project("Old Oak");
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-16T10:00:00.000Z",
            prompts: &[("Sketch the menu", 3)],
            ..Spec::default()
        },
    );
    f.session(
        &fern,
        Spec {
            id: "f1",
            started: "2026-12-17T08:40:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            prompts: &[("Plan the beds", 2), ("Water the ferns daily", 9)],
            ..Spec::default()
        },
    );
    f.session(
        &maple,
        Spec {
            id: "m2",
            started: "2026-12-17T07:00:00.000Z",
            ended: "2026-12-17T07:30:00.000Z",
            prompts: &[("Price the teas", 5)],
            ..Spec::default()
        },
    );
    f.session(
        &oak,
        Spec {
            id: "o1",
            started: "2026-11-10T09:00:00.000Z",
            ended: "2026-11-10T10:00:00.000Z",
            prompts: &[("Prune it", 2)],
            ..Spec::default()
        },
    );

    let home = f.home();
    let names: Vec<&str> = home
        .cards
        .iter()
        .map(|card| card.project.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["Fern", "Maple & Moss"],
        "Old Oak was last worked on 37 days ago"
    );

    let card = &home.cards[0];
    assert_eq!(card.last_session.session_id, "f1");
    assert_eq!(card.last_session.tool, ToolId::ClaudeCode);
    assert_eq!(card.last_session.duration_ms, Some(80 * 60_000));
    assert_eq!(card.last_session.turns, 2);
    let asked = card.last_asked.as_ref().unwrap();
    assert_eq!(asked.text, "Water the ferns daily");
    assert_eq!(
        asked.at,
        Cite {
            session_ref: card.last_session.session_ref,
            line_no: 9,
            turn: Some(2),
        }
    );
    assert_eq!(
        home.cards[1].last_session.session_id, "m2",
        "a project's newest session"
    );
    assert_eq!(home.needs_a_look, []);
    assert!(!home.all_reached_today, "no rules were checked today");
}

#[test]
fn a_card_lists_the_files_its_last_session_changed() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let outside = f
        .dir
        .path()
        .join("elsewhere")
        .join("notes.txt")
        .display()
        .to_string();
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-16T10:00:00.000Z",
            edits: &[("old.rs", 4)],
            ..Spec::default()
        },
    );
    f.session(
        &maple,
        Spec {
            id: "m2",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            edits: &[
                ("src/main.rs", 4),
                ("notes.md", 8),
                (outside.as_str(), 10),
                ("src/main.rs", 12),
            ],
            ..Spec::default()
        },
    );

    let card = f.card("Maple & Moss");
    let files: Vec<(&str, u32, u64)> = card
        .files_changed
        .recent
        .iter()
        .map(|file| (file.path.as_str(), file.edits, file.at.line_no))
        .collect();
    let outside = outside.replace('\\', "/");
    assert_eq!(
        files,
        [
            ("src/main.rs", 2, 12),
            (outside.as_str(), 1, 10),
            ("notes.md", 1, 8),
        ],
        "paths inside the project are relative to it, most recent first"
    );
    assert_eq!(card.files_changed.total, 3);
}

#[test]
fn open_tasks_come_from_the_last_week_of_work_in_progress_first() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    f.session(
        &maple,
        Spec {
            id: "old",
            started: "2026-12-06T09:00:00.000Z",
            ended: "2026-12-06T10:00:00.000Z",
            tasks: &[("An old idea", TaskStatus::Pending, 3)],
            ..Spec::default()
        },
    );
    let earlier = f.session(
        &maple,
        Spec {
            id: "earlier",
            started: "2026-12-15T09:00:00.000Z",
            ended: "2026-12-15T10:00:00.000Z",
            tasks: &[
                ("Plan it", TaskStatus::Completed, 4),
                ("Write docs", TaskStatus::Pending, 6),
            ],
            ..Spec::default()
        },
    );
    let last = f.session(
        &maple,
        Spec {
            id: "last",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            tasks: &[
                ("Date the changelog", TaskStatus::Completed, 20),
                ("Tag v0.3.0", TaskStatus::InProgress, 20),
                ("Run the checklist", TaskStatus::Pending, 21),
            ],
            ..Spec::default()
        },
    );

    let card = f.card("Maple & Moss");
    let tasks: Vec<(&str, TaskStatus, i64, u64)> = card
        .open_tasks
        .iter()
        .map(|task| {
            (
                task.text.as_str(),
                task.status,
                task.at.session_ref,
                task.at.line_no,
            )
        })
        .collect();
    assert_eq!(
        tasks,
        [
            ("Tag v0.3.0", TaskStatus::InProgress, last, 20),
            ("Run the checklist", TaskStatus::Pending, last, 21),
            ("Write docs", TaskStatus::Pending, earlier, 6),
        ],
        "An old idea was left 11 days before the last session"
    );
}

#[test]
fn an_older_copy_of_a_session_adds_no_tasks() {
    // The desktop app can leave a copy of a session's transcript behind when
    // the session moves into a worktree.
    let mut f = Fixture::new();
    let grace = f.project("grace");
    f.session(
        &grace,
        Spec {
            id: "s1",
            file: Some("left behind"),
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-16T19:21:00.000Z",
            tasks: &[
                ("Reader v4", TaskStatus::InProgress, 10),
                ("Resume", TaskStatus::Pending, 10),
            ],
            ..Spec::default()
        },
    );
    let current = f.session(
        &grace,
        Spec {
            id: "s1",
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            tasks: &[
                ("Reader v4", TaskStatus::Completed, 10),
                ("Resume", TaskStatus::InProgress, 30),
            ],
            ..Spec::default()
        },
    );

    let card = f.card("grace");
    let tasks: Vec<(&str, i64)> = card
        .open_tasks
        .iter()
        .map(|task| (task.text.as_str(), task.at.session_ref))
        .collect();
    assert_eq!(tasks, [("Resume", current)]);
}

/// An AI that carries on from another one often takes over its task list. What
/// became of a task there is what counts.
#[test]
fn a_task_in_two_lists_counts_once_as_the_newest_left_it() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let first = f.session(
        &maple,
        Spec {
            id: "first",
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            tasks: &[
                ("Price the teas", TaskStatus::InProgress, 4),
                ("Price the cakes", TaskStatus::Pending, 5),
                ("Write docs", TaskStatus::Pending, 6),
            ],
            ..Spec::default()
        },
    );
    let next = f.session(
        &maple,
        Spec {
            id: "next",
            started: "2026-12-17T09:30:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            tasks: &[
                ("Price the teas", TaskStatus::Completed, 8),
                ("price the  cakes.", TaskStatus::InProgress, 9),
            ],
            ..Spec::default()
        },
    );

    let card = f.card("Maple & Moss");
    let tasks: Vec<(&str, TaskStatus, i64)> = card
        .open_tasks
        .iter()
        .map(|task| (task.text.as_str(), task.status, task.at.session_ref))
        .collect();
    assert_eq!(
        tasks,
        [
            ("price the  cakes.", TaskStatus::InProgress, next),
            ("Write docs", TaskStatus::Pending, first),
        ]
    );
}

#[test]
fn an_older_copy_of_a_session_isnt_listed_again() {
    let mut f = Fixture::new();
    let (grace, moved) = (f.project("grace"), f.project("m3"));
    let mut copy = |folder: &Path, file: &'static str, ended: &'static str| {
        let spec = Spec {
            id: "s1",
            file: Some(file),
            started: "2026-12-16T09:00:00.000Z",
            ended,
            ..Spec::default()
        };
        f.session(folder, spec)
    };
    let first = copy(&grace, "before the move", "2026-12-16T19:21:00.000Z");
    copy(&moved, "after the move", "2026-12-17T10:00:00.000Z");
    let current = copy(&moved, "after a restart", "2026-12-17T11:00:00.000Z");

    let listed = |project: Option<&Path>| -> Vec<i64> {
        let query = SessionQuery {
            project: project.map(|folder| folder.to_string_lossy().into_owned()),
            ..SessionQuery::default()
        };
        let rows = f.store.list_sessions(&query).unwrap();
        rows.iter().map(|row| row.id).collect()
    };
    assert_eq!(listed(None), [current]);
    assert_eq!(listed(Some(&moved)), [current]);
    // What happened in the first folder still counts there.
    assert_eq!(listed(Some(&grace)), [first]);
    let counts = f.store.list_projects().unwrap();
    let counts: Vec<_> = counts
        .iter()
        .map(|p| (p.name.as_str(), p.sessions))
        .collect();
    assert_eq!(counts, [("m3", 1), ("grace", 1)]);
}

#[test]
fn the_next_step_is_an_open_problem_first() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    keep_r1(&maple);
    let last = f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            prompts: &[("Install the packages", 3)],
            tasks: &[("Tag v0.3.0", TaskStatus::InProgress, 3)],
            ..Spec::default()
        },
    );
    let incident =
        incidents::flag(&mut f.store, last, 1, "R1", Some("it ran npm install")).unwrap();

    let home = f.home();
    let mut card = home.cards.into_iter().next().unwrap();
    assert_eq!(
        home.needs_a_look,
        [NeedsALook::Problem {
            incident_id: incident,
            rule_id: "R1".into(),
            rule_text: "Use pnpm, never npm.".into(),
            project_id: card.project.id,
            project: "Maple & Moss".into(),
        }]
    );
    assert_eq!(card.open_problems.len(), 1);
    assert_eq!(card.open_problems[0].incident_id, incident);
    let expected = NextStep::Problem {
        incident_id: incident,
        rule_id: "R1".into(),
        rule_text: "Use pnpm, never npm.".into(),
    };
    assert_eq!(card.next_step, expected);
    assert_eq!(
        card.next_step.sentence(),
        "Look at why “Use pnpm, never npm” (R1) broke."
    );
    resume::with_uncommitted(&mut card, Some(two_files()));
    assert_eq!(
        card.next_step, expected,
        "a problem comes before uncommitted changes"
    );
}

#[test]
fn the_next_step_is_the_task_in_progress_without_a_problem() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let last = f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            prompts: &[("Ship it", 3)],
            tasks: &[
                ("Plan it", TaskStatus::Completed, 4),
                ("Tag v0.3.0", TaskStatus::InProgress, 7),
                ("Write docs", TaskStatus::Pending, 7),
            ],
            ..Spec::default()
        },
    );

    let mut card = f.card("Maple & Moss");
    let expected = NextStep::Task {
        text: "Tag v0.3.0".into(),
        at: Cite {
            session_ref: last,
            line_no: 7,
            turn: Some(1),
        },
    };
    assert_eq!(card.next_step, expected);
    assert_eq!(card.next_step.sentence(), "Carry on with “Tag v0.3.0”.");
    resume::with_uncommitted(&mut card, Some(two_files()));
    assert_eq!(
        card.next_step, expected,
        "a task in progress comes before uncommitted changes"
    );
}

#[test]
fn the_next_step_is_uncommitted_changes_without_a_task_in_progress() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let last = f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            prompts: &[("Write the docs", 3)],
            tasks: &[("Write docs", TaskStatus::Pending, 3)],
            ..Spec::default()
        },
    );

    let mut card = f.card("Maple & Moss");
    let asked = NextStep::LastAsked {
        text: "Write the docs".into(),
        at: Cite {
            session_ref: last,
            line_no: 3,
            turn: Some(1),
        },
    };
    assert_eq!(card.next_step, asked, "before Grace has asked git");
    resume::with_uncommitted(&mut card, Some(two_files()));
    assert_eq!(card.next_step, NextStep::Uncommitted { files: 2 });
    assert_eq!(
        card.next_step.sentence(),
        "Check the 2 changed files, then save them in git (commit)."
    );
    resume::with_uncommitted(&mut card, Some(Uncommitted { files: Vec::new() }));
    assert_eq!(card.next_step, asked, "nothing left to commit");
}

#[test]
fn the_next_step_is_what_you_last_asked_otherwise() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let fern = f.project("Fern");
    let last = f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            prompts: &[("Sketch the menu", 3), ("Price the teas", 8)],
            ..Spec::default()
        },
    );
    let quiet = f.session(
        &fern,
        Spec {
            id: "f1",
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T08:10:00.000Z",
            ..Spec::default()
        },
    );

    let card = f.card("Maple & Moss");
    assert_eq!(
        card.next_step,
        NextStep::LastAsked {
            text: "Price the teas".into(),
            at: Cite {
                session_ref: last,
                line_no: 8,
                turn: Some(2),
            },
        }
    );
    assert_eq!(
        card.next_step.sentence(),
        "Pick up from what you last asked: “Price the teas”"
    );
    let card = f.card("Fern");
    assert_eq!(
        card.next_step,
        NextStep::OpenSession { session_ref: quiet },
        "a session with no prompt"
    );
}

/// One context change's deliveries: rule, pinned, and what reached the AI.
type Found<'a> = Vec<(&'a str, bool, Status)>;

fn deliveries(session_ref: i64, checks: Vec<(i64, Found<'_>)>) -> Manifest {
    Manifest {
        session_ref,
        checks: checks
            .into_iter()
            .map(|(boundary_idx, found)| Check {
                boundary_idx,
                kind: "session_start".into(),
                line_no: 1,
                request_line: Some(2),
                files_loaded: Vec::new(),
                deliveries: found
                    .into_iter()
                    .map(|(rule_id, pinned, status)| Delivery {
                        rule_id: rule_id.into(),
                        rule_text: "Use pnpm, never npm.".into(),
                        pinned,
                        status,
                        line_no: 2,
                    })
                    .collect(),
                missing: None,
            })
            .collect(),
        shadowing: None,
    }
}

#[test]
fn home_says_whether_every_rule_reached_your_ais_today() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let yesterday = f.session(
        &maple,
        Spec {
            id: "yesterday",
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-16T10:00:00.000Z",
            ..Spec::default()
        },
    );
    let save = |f: &Fixture, manifest: Manifest| manifest::save(&f.store, &manifest).unwrap();
    save(
        &f,
        deliveries(yesterday, vec![(0, vec![("R1", true, Status::Lost)])]),
    );
    let home = f.home();
    assert_eq!(home.needs_a_look, [], "yesterday's lost rule isn't today's");
    assert!(!home.all_reached_today, "nothing was checked today");

    let today = f.session(
        &maple,
        Spec {
            id: "today",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            ..Spec::default()
        },
    );
    save(
        &f,
        deliveries(
            today,
            vec![
                (0, vec![("R1", true, Status::Lost)]),
                (
                    1,
                    vec![
                        ("R1", true, Status::Reached),
                        ("R2", false, Status::Reached),
                    ],
                ),
            ],
        ),
    );
    let home = f.home();
    assert_eq!(home.needs_a_look, []);
    assert!(
        home.all_reached_today,
        "every rule reached after the latest context change"
    );

    save(
        &f,
        deliveries(
            today,
            vec![(
                1,
                vec![
                    ("R1", true, Status::Reached),
                    ("R2", false, Status::CutShort),
                ],
            )],
        ),
    );
    let home = f.home();
    assert_eq!(
        home.needs_a_look,
        [],
        "only a lost pinned rule needs a look"
    );
    assert!(!home.all_reached_today, "R2 was cut short");
}

#[test]
fn home_names_the_pinned_rules_lost_today_and_where() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let session = f.session(
        &maple,
        Spec {
            id: "today",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            boundaries: &[
                (BoundaryKind::SessionStart, 1, "2026-12-17T09:00:00.000Z"),
                (BoundaryKind::Compaction, 5, "2026-12-17T09:30:00.000Z"),
            ],
            ..Spec::default()
        },
    );
    let mut found = deliveries(
        session,
        vec![(
            1,
            vec![
                ("R1", true, Status::Lost),
                ("R2", false, Status::Lost),
                ("R3", true, Status::Lost),
                ("R4", true, Status::Reached),
            ],
        )],
    );
    found.checks[0].deliveries[2].rule_text = "Never edit files in migrations/.".into();
    manifest::save(&f.store, &found).unwrap();

    let home = f.home();
    let project_id = home.cards[0].project.id;
    let lost = |rule_id: &str, rule_text: &str| LostRule {
        rule_id: rule_id.into(),
        rule_text: rule_text.into(),
    };
    assert_eq!(
        home.needs_a_look,
        [NeedsALook::Lost {
            rules: vec![
                lost("R1", "Use pnpm, never npm."),
                lost("R3", "Never edit files in migrations/."),
            ],
            project_id,
            project: "Maple & Moss".into(),
            change: BoundaryKind::Compaction,
            at: Cite {
                session_ref: session,
                line_no: 2,
                turn: None
            },
        }],
        "lost together, so one thing to look at; R2 isn't pinned"
    );
    assert!(!home.all_reached_today);

    // The next session got every rule, so nothing needs a look any more.
    let next = f.session(
        &maple,
        Spec {
            id: "next",
            started: "2026-12-17T10:30:00.000Z",
            ended: "2026-12-17T11:00:00.000Z",
            ..Spec::default()
        },
    );
    manifest::save(
        &f.store,
        &deliveries(next, vec![(0, vec![("R1", true, Status::Reached)])]),
    )
    .unwrap();
    let home = f.home();
    assert_eq!(home.needs_a_look, []);
    assert!(!home.all_reached_today, "R1 was lost earlier today");
}

#[test]
fn a_rule_lost_earlier_in_a_session_is_not_everything_reached() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    keep_r1(&maple);
    let session = f.session(
        &maple,
        Spec {
            id: "today",
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            boundaries: &[
                (BoundaryKind::SessionStart, 1, "2026-12-16T09:00:00.000Z"),
                (BoundaryKind::Compaction, 5, "2026-12-17T09:30:00.000Z"),
                (BoundaryKind::Compaction, 9, "2026-12-17T09:45:00.000Z"),
            ],
            ..Spec::default()
        },
    );
    let found = |at: [Status; 3]| {
        let checks = at.into_iter().enumerate();
        deliveries(
            session,
            checks
                .map(|(idx, status)| (idx as i64, vec![("R1", true, status)]))
                .collect(),
        )
    };
    let reached = Status::Reached;
    manifest::save(&f.store, &found([reached, Status::Lost, reached])).unwrap();
    let home = f.home();
    assert_eq!(home.needs_a_look, [], "the latest context change kept R1");
    assert!(!home.all_reached_today, "R1 was lost at 09:30");

    manifest::save(&f.store, &found([Status::Lost, reached, reached])).unwrap();
    assert!(f.home().all_reached_today, "yesterday's loss isn't today's");
}

#[test]
fn a_lost_rule_that_also_broke_needs_one_look() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    keep_r1(&maple);
    let session = f.session(
        &maple,
        Spec {
            id: "today",
            started: "2026-12-17T09:00:00.000Z",
            ended: "2026-12-17T10:00:00.000Z",
            prompts: &[("Install the packages", 3)],
            ..Spec::default()
        },
    );
    manifest::save(
        &f.store,
        &deliveries(session, vec![(0, vec![("R1", true, Status::Lost)])]),
    )
    .unwrap();
    incidents::flag(&mut f.store, session, 1, "R1", None).unwrap();
    let home = f.home();
    assert!(
        matches!(home.needs_a_look[..], [NeedsALook::Problem { .. }]),
        "why it broke already says R1 was lost: {:?}",
        home.needs_a_look
    );
}

/// The tray's status line when nothing needs a look (DESIGN §3).
#[test]
fn the_tray_says_where_you_last_worked() {
    let mut f = Fixture::new();
    assert_eq!(resume::last_worked(&f.store, ms(NOW)).unwrap(), None);
    for (name, id, ended) in [
        ("Maple & Moss", "m1", "2026-12-17T10:00:00.000Z"),
        ("Fern", "f1", "2026-12-16T10:00:00.000Z"),
    ] {
        let folder = f.project(name);
        f.session(
            &folder,
            Spec {
                id,
                started: "2026-12-16T09:00:00.000Z",
                ended,
                prompts: &[("Go on", 2)],
                ..Spec::default()
            },
        );
    }
    assert_eq!(
        resume::last_worked(&f.store, ms(NOW)).unwrap().as_deref(),
        Some("Last worked in Maple & Moss, 2 hours ago")
    );
}

#[test]
fn the_brief_says_where_you_left_off_within_300_tokens() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let prompt = "Make the tea menu printable, with prices, allergens and the seasonal blends, \
                  then check it on a phone and in dark mode before it goes to the café owners";
    let words: Vec<(String, TaskStatus)> = (1..=12)
        .map(|n| {
            let status = match n {
                1 | 2 => TaskStatus::Completed,
                3 => TaskStatus::InProgress,
                _ => TaskStatus::Pending,
            };
            (
                format!("Step {n}: check every price on the long autumn menu twice"),
                status,
            )
        })
        .collect();
    let tasks: Vec<(&str, TaskStatus, u64)> = words
        .iter()
        .map(|(text, status)| (text.as_str(), *status, 40))
        .collect();
    let paths: Vec<String> = (1..=30)
        .map(|n| format!("src/module_{n}/a_rather_long_file_name_{n}.rs"))
        .collect();
    let edits: Vec<(&str, u64)> = paths
        .iter()
        .enumerate()
        .map(|(index, path)| (path.as_str(), 50 + index as u64))
        .collect();
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[("Start", 2), (prompt, 30)],
            tasks: &tasks,
            edits: &edits,
            ..Spec::default()
        },
    );

    let card = f.card("Maple & Moss");
    assert_eq!(card.files_changed.total, 30);
    assert_eq!(card.files_changed.recent.len(), 10, "a card names 10 files");
    let brief = resume::brief(&card, ms(NOW));
    assert!(
        resume::estimate_tokens(&brief) <= resume::BRIEF_TOKENS,
        "{} tokens: {brief}",
        resume::estimate_tokens(&brief)
    );
    assert!(
        brief.starts_with("Where you left off in Maple & Moss"),
        "{brief}"
    );
    assert!(brief.contains("written 2026-12-17 12:00 UTC"), "{brief}");
    assert!(
        brief.contains("2026-12-17 08:49 to 10:09 UTC (1 h 20 min)"),
        "{brief}"
    );
    assert!(brief.contains("Step 3"), "the task in progress: {brief}");
    assert!(brief.contains("a_rather_long_file_name_30.rs"), "{brief}");
    assert!(
        brief.contains("Suggested next step: Carry on with “Step 3"),
        "{brief}"
    );
}

/// The person types nothing in a session that another session or a schedule
/// started. A real session read "0 turns" as work that had hardly begun.
#[test]
fn the_brief_leaves_out_turns_when_the_person_typed_nothing() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            tasks: &[("Add a price to every item", TaskStatus::InProgress, 4)],
            ..Spec::default()
        },
    );
    let card = f.card("Maple & Moss");
    assert_eq!(card.last_session.turns, 0);
    let brief = resume::brief(&card, ms(NOW));
    assert!(
        brief.contains("08:49 to 10:09 UTC (1 h 20 min).\n"),
        "{brief}"
    );
    assert!(!brief.contains("turn"), "{brief}");
}

#[test]
fn the_brief_counts_other_scripts_carefully() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let prompt = "お茶のメニューを印刷できるようにして、値段とアレルギー表示と季節のブレンドを入れてから、\
                  スマートフォンとダークモードで確認してください。";
    let prompt = prompt.repeat(3);
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[(prompt.as_str(), 4)],
            tasks: &[(prompt.as_str(), TaskStatus::InProgress, 4)],
            ..Spec::default()
        },
    );
    let brief = resume::brief(&f.card("Maple & Moss"), ms(NOW));
    assert!(
        resume::estimate_tokens(&brief) <= resume::BRIEF_TOKENS,
        "{} tokens: {brief}",
        resume::estimate_tokens(&brief)
    );
    assert!(brief.contains("お茶のメニュー"), "{brief}");
}

#[test]
fn the_brief_never_carries_a_secret() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    // As if an older reader had stored it without redacting.
    let prompt = format!("Deploy with {SECRET} tonight");
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[(prompt.as_str(), 4)],
            ..Spec::default()
        },
    );
    let brief = resume::brief(&f.card("Maple & Moss"), ms(NOW));
    assert!(!brief.contains("sk-ant-api03"), "{brief}");
    assert!(brief.contains("[redacted:api-key]"), "{brief}");
}

#[test]
fn tokens_are_estimated_on_the_safe_side() {
    assert_eq!(resume::estimate_tokens(""), 0);
    assert_eq!(resume::estimate_tokens("abcdef"), 2);
    assert_eq!(resume::estimate_tokens("abcdefg"), 3);
    assert_eq!(resume::estimate_tokens("お茶"), 2);
}

#[test]
fn durations_read_as_plain_words() {
    assert_eq!(resume::duration_text(20_000), "under a minute");
    assert_eq!(resume::duration_text(60_000), "1 min");
    assert_eq!(resume::duration_text(45 * 60_000), "45 min");
    assert_eq!(resume::duration_text(60 * 60_000), "1 h");
    assert_eq!(resume::duration_text(80 * 60_000), "1 h 20 min");
    assert_eq!(resume::duration_text(26 * 3_600_000), "1 day");
    assert_eq!(resume::duration_text(3 * 86_400_000 + 5), "3 days");
}

fn has_git() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

fn git(folder: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[test]
fn uncommitted_changes_come_from_git() {
    if !has_git() {
        eprintln!("git isn't installed, so this test can't run");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("Maple & Moss");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("src").join("main.rs"), "fn main() {}\n").unwrap();
    git(&repo, &["add", "src/main.rs"]);
    fs::write(repo.join("notes.md"), "tea\n").unwrap();

    let found = resume::uncommitted(&repo).unwrap();
    let files: Vec<(&str, FileChange)> = found
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.change))
        .collect();
    assert_eq!(
        files,
        [
            ("src/main.rs", FileChange::Added),
            ("notes.md", FileChange::Untracked),
        ],
        "as git lists them: changes to tracked files first"
    );

    let plain = dir.path().join("plain folder");
    fs::create_dir_all(&plain).unwrap();
    assert_eq!(resume::uncommitted(&plain), None, "not a repository");
    assert_eq!(resume::uncommitted(&dir.path().join("gone")), None);
}

#[test]
fn reading_uncommitted_changes_runs_nothing_the_repository_names() {
    if !has_git() {
        eprintln!("git isn't installed, so this test can't run");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    // A repository's own settings can name a program for `git status` to run.
    git(
        &repo,
        &["config", "core.fsmonitor", "echo ran > ../ran.txt"],
    );
    fs::write(repo.join("a.txt"), "a\n").unwrap();

    let found = resume::uncommitted(&repo).unwrap();
    assert_eq!(found.files.len(), 1);
    assert!(
        !dir.path().join("ran.txt").exists(),
        "git ran the repository's fsmonitor program"
    );
}

#[test]
fn uncommitted_changes_are_the_projects_own() {
    if !has_git() {
        eprintln!("git isn't installed, so this test can't run");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (web, api) = (dir.path().join("web"), dir.path().join("api"));
    git(dir.path(), &["init", "-q"]);
    for folder in [&web, &api] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(api.join("a.txt"), "a\n").unwrap();
    assert_eq!(resume::uncommitted(&web).unwrap().files, []);
    assert_eq!(resume::uncommitted(&api).unwrap().files.len(), 1);
}

#[test]
fn reading_uncommitted_changes_runs_no_filter_the_repository_names() {
    if !has_git() {
        eprintln!("git isn't installed, so this test can't run");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join(".gitattributes"), "*.txt filter=tea\n").unwrap();
    fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&repo, &["add", "."]);
    // The same size with a new time, so git has to read the file again.
    for (name, asks) in [
        ("tea", ["clean", "process"]),
        ("te=a", ["clean", "process"]),
    ] {
        fs::write(
            repo.join(".gitattributes"),
            format!("*.txt filter={name}\n"),
        )
        .unwrap();
        for ask in asks {
            let key = format!("filter.{name}.{ask}");
            git(&repo, &["config", &key, "echo ran > ../ran.txt"]);
            std::thread::sleep(std::time::Duration::from_millis(20));
            fs::write(repo.join("a.txt"), "b\n").unwrap();
            resume::uncommitted(&repo);
            assert!(
                !dir.path().join("ran.txt").exists(),
                "git ran the repository's {key}"
            );
        }
    }
}
