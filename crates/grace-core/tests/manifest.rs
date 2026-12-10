//! The delivery check on synthetic sessions: a rule lost at compaction, and
//! CLAUDE.md shadowing AGENTS.md.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::keep::Rule;
use grace_core::manifest::{self, Status};
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use std::fs;
use std::path::{Path, PathBuf};

struct Setup {
    dir: tempfile::TempDir,
    store: Store,
    session: i64,
}

fn scanned(fixture: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let folder = root.join("C--Users-Test-User-Projects-Maple---Moss");
    fs::create_dir_all(&folder).unwrap();
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code")
            .join(fixture),
    )
    .unwrap()
    .replace("\r\n", "\n");
    fs::write(folder.join("session.jsonl"), text).unwrap();
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(root))];
    let report = scan(&mut store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let session = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    Setup {
        dir,
        store,
        session,
    }
}

fn rules() -> Vec<Rule> {
    vec![
        Rule {
            id: "R1".into(),
            text: "Use pnpm, never npm.".into(),
            pinned: false,
            applies_to: vec![],
            check: None,
        },
        Rule {
            id: "R2".into(),
            text: "Never edit files in migrations/.".into(),
            pinned: true,
            applies_to: vec![],
            check: None,
        },
    ]
}

fn statuses(check: &manifest::Check) -> Vec<(&str, Status, u64)> {
    check
        .deliveries
        .iter()
        .map(|d| (d.rule_id.as_str(), d.status, d.line_no))
        .collect()
}

#[test]
fn flags_a_rule_lost_at_compaction_at_the_right_line() {
    let s = scanned("delivery.jsonl");
    let found = manifest::check_session(&s.store, s.session, &rules(), None).unwrap();
    assert_eq!(found.checks.len(), 2);

    let start = &found.checks[0];
    assert_eq!(start.kind, "session_start");
    assert_eq!(start.request_line, Some(5));
    assert_eq!(
        statuses(start),
        [("R1", Status::Reached, 5), ("R2", Status::Reached, 5)]
    );

    let compaction = &found.checks[1];
    assert_eq!(
        (compaction.kind.as_str(), compaction.line_no),
        ("compaction", 11)
    );
    assert_eq!(compaction.files_loaded, ["AGENTS.md"]);
    assert_eq!(
        statuses(compaction),
        [("R1", Status::Reached, 17), ("R2", Status::Lost, 17)]
    );

    let lost: Vec<&str> = found
        .pinned_lost()
        .iter()
        .map(|d| d.rule_id.as_str())
        .collect();
    assert_eq!(lost, ["R2"]);
    assert_eq!(found.shadowing, None);
}

#[test]
fn explains_claude_md_shadowing_agents_md() {
    let s = scanned("shadowing.jsonl");
    let project: PathBuf = s.dir.path().join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    fs::write(project.join("AGENTS.md"), "- [R1] Use pnpm, never npm.\n").unwrap();

    let found = manifest::check_session(&s.store, s.session, &rules(), Some(&project)).unwrap();
    assert_eq!(
        statuses(&found.checks[0]),
        [("R1", Status::Lost, 4), ("R2", Status::Lost, 4)]
    );
    let note = found.shadowing.expect("shadowing should be flagged");
    assert!(
        note.contains("CLAUDE.md") && note.contains("@AGENTS.md"),
        "{note}"
    );
}

#[test]
fn saves_results_per_session() {
    let s = scanned("delivery.jsonl");
    let found = manifest::check_session(&s.store, s.session, &rules(), None).unwrap();
    manifest::save(&s.store, &found).unwrap();
    manifest::save(&s.store, &found).unwrap(); // replacing, not duplicating
    let saved = manifest::saved(&s.store, s.session).unwrap();
    assert_eq!(saved.len(), 4);
    assert!(
        saved
            .iter()
            .any(|d| d.rule_id == "R2" && d.status == Status::Lost && d.line_no == 17)
    );
}
