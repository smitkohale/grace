//! The delivery check on synthetic sessions: a rule lost at compaction, and
//! CLAUDE.md shadowing AGENTS.md.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::keep::Rule;
use grace_core::manifest::{self, Manifest, Status};
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use std::fs;
use std::path::{Path, PathBuf};

struct Setup {
    dir: tempfile::TempDir,
    store: Store,
    session: i64,
}

fn fixture(name: &str) -> String {
    fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code")
            .join(name),
    )
    .unwrap()
    .replace("\r\n", "\n")
}

fn scanned(name: &str) -> Setup {
    scanned_text(&fixture(name))
}

fn scanned_text(text: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("grace.db")).unwrap();
    let mut setup = Setup {
        dir,
        store,
        session: 0,
    };
    fs::create_dir_all(setup.transcript().parent().unwrap()).unwrap();
    setup.write(text);
    setup.session = setup.store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    setup
}

impl Setup {
    fn root(&self) -> PathBuf {
        self.dir.path().join("projects")
    }

    fn transcript(&self) -> PathBuf {
        self.root()
            .join("C--Users-Test-User-Projects-Maple---Moss")
            .join("session.jsonl")
    }

    /// Writes the transcript, and reads it as Grace's next scan would.
    fn write(&mut self, text: &str) {
        fs::write(self.transcript(), text).unwrap();
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(self.root()))];
        let report = scan(
            &mut self.store,
            &adapters,
            &Redactor::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    /// Checks the session and saves the results, as every caller does.
    fn check(&self, rules: &[Rule]) -> anyhow::Result<Manifest> {
        let found = manifest::check_session(&self.store, self.session, rules, None)?;
        manifest::save(&self.store, &found)?;
        Ok(found)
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
            .map(|saved| &saved.delivery)
            .any(|d| d.rule_id == "R2" && d.status == Status::Lost && d.line_no == 17)
    );
}

#[test]
fn a_rule_that_arrived_is_not_looked_up_again() {
    let s = scanned("delivery.jsonl");
    let r1 = &rules()[..1];
    let found = s.check(r1).unwrap();
    assert_eq!(statuses(&found.checks[1]), [("R1", Status::Reached, 17)]);

    // Without its transcript, only a remembered answer is possible.
    fs::remove_file(s.transcript()).unwrap();
    assert_eq!(s.check(r1).unwrap(), found);
    assert_eq!(s.check(r1).unwrap(), found, "still remembered");

    // A rule with new words hasn't been checked yet.
    let mut reworded = r1.to_vec();
    reworded[0].text = "Use yarn, never npm.".into();
    assert!(s.check(&reworded).is_err());
}

#[test]
fn a_rule_with_new_words_is_checked_again() {
    let s = scanned("delivery.jsonl");
    s.check(&rules()).unwrap();
    let mut reworded = rules();
    reworded[0].text = "Always add a changelog line.".into();
    let found = s.check(&reworded).unwrap();
    assert_eq!(
        statuses(&found.checks[0]),
        [("R1", Status::Lost, 5), ("R2", Status::Reached, 5)]
    );
    assert_eq!(found.checks[0].deliveries[0].rule_text, reworded[0].text);
}

#[test]
fn a_lost_rule_is_looked_up_again_when_its_message_turns_up() {
    // Claude Code can write a message's copy after the request that used it.
    let text = fixture("delivery.jsonl");
    let (copy, rest): (Vec<&str>, Vec<&str>) = text
        .lines()
        .partition(|line| line.contains("\"dblob05\",\"message\""));
    assert_eq!(copy.len(), 1);
    let rest = rest.join("\n") + "\n";
    let mut s = scanned_text(&rest);
    let found = s.check(&rules()).unwrap();
    assert_eq!(found.checks[1].deliveries[1].status, Status::Lost);

    let late = copy[0].replace(
        "[R1] Use pnpm, never npm.",
        "[R2] Never edit files in migrations/.",
    );
    s.write(&format!("{rest}{late}\n"));
    let found = s.check(&rules()).unwrap();
    assert_eq!(found.checks[1].deliveries[1].status, Status::Reached);
}

#[test]
fn a_lost_rule_is_settled_once_the_context_changes_again() {
    let text = fixture("delivery.jsonl");
    // The same compaction again an hour later, this time keeping R2.
    let again: String = text
        .lines()
        .skip(10)
        .take(7)
        .map(|line| {
            line.replace("2026-11-25T09:", "2026-11-25T10:")
                .replace("3000000-0000", "4000000-0000")
                .replace("dblob05", "dblob07")
                .replace("dblob06", "dblob08")
                .replace("dreq-03", "dreq-05")
                .replace(
                    "never npm.\\n",
                    "never npm.\\n- [R2] Never edit files in migrations/.\\n",
                )
                + "\n"
        })
        .collect();
    let s = scanned_text(&format!("{text}{again}"));
    let found = s.check(&rules()).unwrap();
    let r2: Vec<Status> = found
        .checks
        .iter()
        .map(|c| c.deliveries[1].status)
        .collect();
    assert_eq!(r2, [Status::Reached, Status::Lost, Status::Reached]);

    fs::remove_file(s.transcript()).unwrap();
    assert_eq!(s.check(&rules()).unwrap(), found);
}

#[test]
fn a_replaced_transcript_is_checked_again() {
    let text = fixture("delivery.jsonl");
    let mut s = scanned_text(&text);
    let r1 = &rules()[..1];
    let found = s.check(r1).unwrap();
    assert_eq!(statuses(&found.checks[0]), [("R1", Status::Reached, 5)]);

    // The same lines, but this time the rule was never sent.
    s.write(&text.replace("Use pnpm, never npm.", "Tea."));
    let found = s.check(r1).unwrap();
    assert_eq!(statuses(&found.checks[0]), [("R1", Status::Lost, 5)]);
}
