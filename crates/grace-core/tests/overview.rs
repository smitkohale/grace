//! The project page's Overview (spec §8.4): the last 7 days as a timeline,
//! each item citing where it came from.

mod common;

use common::{Fixture, NOW, Spec, ms};
use grace_core::{BoundaryKind, incidents, overview, tasks};
use std::fs;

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
            started: "2026-12-16T09:00:00.000Z",
            ended: "2026-12-16T10:00:00.000Z",
            prompts: &[("Price the teas", 3)],
            boundaries: &[(BoundaryKind::Compaction, 5, "2026-12-16T09:30:00.000Z")],
            ..Spec::default()
        },
    );
    let project = maple.display().to_string();
    let incident = incidents::flag(&mut f.store, s1, 1, "R1", None).unwrap();
    let task = tasks::add(&f.store, &project, "Call the café").unwrap();
    let project_id = f.card("Maple & Moss").project.id;

    let view = overview::overview(&f.store, project_id, ms(NOW))
        .unwrap()
        .unwrap();
    let items: Vec<(&str, &str)> = view
        .items
        .iter()
        .map(|item| (item.kind.as_str(), item.text.as_str()))
        .collect();
    // The problem and the task were made just now, after NOW.
    assert_eq!(items.len(), 5, "{items:?}");
    assert!(
        items[..2].contains(&("problem", "R1 Use pnpm, never npm.")),
        "{items:?}"
    );
    assert!(
        items[..2].contains(&("task_added", "Call the café")),
        "{items:?}"
    );
    assert_eq!(
        items[2..],
        [
            ("context_change", "Context compacted"),
            ("session", "Price the teas"),
            ("decision", "D1 Sell loose-leaf only."),
        ]
    );
    let compacted = &view.items[2];
    assert_eq!(compacted.session_ref, Some(s1));
    assert_eq!(compacted.line_no, Some(5));
    let problem = view
        .items
        .iter()
        .find(|item| item.kind == "problem")
        .unwrap();
    assert_eq!(problem.incident_id, Some(incident));
    let added = view
        .items
        .iter()
        .find(|item| item.kind == "task_added")
        .unwrap();
    assert_eq!(added.task_id, Some(task.id));

    tasks::set_done(&f.store, task.id, true).unwrap();
    let view = overview::overview(&f.store, project_id, ms(NOW))
        .unwrap()
        .unwrap();
    assert!(view.items.iter().any(|item| item.kind == "task_done"));
    assert!(
        overview::overview(&f.store, 999, ms(NOW))
            .unwrap()
            .is_none()
    );
}
