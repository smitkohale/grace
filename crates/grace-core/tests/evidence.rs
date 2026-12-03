//! Reading back what the model received: instruction files and rebuilt requests.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::evidence::{self, Message};
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use std::fs;
use std::path::Path;

struct Setup {
    _dir: tempfile::TempDir,
    store: Store,
    session: i64,
}

fn scanned(fixture: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let project = root.join("C--Users-Test-User-Projects-Maple---Moss");
    fs::create_dir_all(&project).unwrap();
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code")
            .join(fixture),
    )
    .unwrap()
    .replace("\r\n", "\n");
    fs::write(
        project.join("33333333-3333-4333-8333-333333333333.jsonl"),
        text,
    )
    .unwrap();
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(root))];
    let report = scan(&mut store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let session = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    Setup {
        _dir: dir,
        store,
        session,
    }
}

fn message(role: &str, text: &str) -> Message {
    Message {
        role: role.into(),
        text: text.into(),
    }
}

#[test]
fn lists_requests_in_order() {
    let s = scanned("delivery.jsonl");
    let ids: Vec<String> = evidence::requests(&s.store, s.session)
        .unwrap()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(ids, ["dreq-01", "dreq-02", "dreq-03", "dreq-04"]);
}

#[test]
fn rebuilds_a_request_from_its_base_keep_and_tail() {
    let s = scanned("delivery.jsonl");
    let request = evidence::request_messages(&s.store, s.session, "dreq-02").unwrap();
    assert_eq!(request.unavailable, 0);
    let messages = request.messages;
    assert_eq!(messages.len(), 4);
    assert!(
        messages[0]
            .text
            .contains("- [R2] Never edit files in migrations/.")
    );
    assert_eq!(
        messages[1..],
        [
            message("user", "Set up the build"),
            message("assistant", "Done."),
            message("user", "Now the tests")
        ]
    );
}

#[test]
fn a_fresh_request_after_compaction_has_only_what_was_sent_again() {
    let s = scanned("delivery.jsonl");
    let messages = evidence::request_messages(&s.store, s.session, "dreq-03")
        .unwrap()
        .messages;
    assert_eq!(messages.len(), 2);
    assert!(messages[0].text.contains("- [R1] Use pnpm, never npm."));
    assert!(!messages[0].text.contains("[R2]"));
    assert!(evidence::request_messages(&s.store, s.session, "no-such-request").is_err());
}

#[test]
fn reads_back_loaded_instruction_files() {
    let s = scanned("delivery.jsonl");
    let loads = evidence::instruction_loads(&s.store, s.session).unwrap();
    assert_eq!(loads.len(), 2);
    assert_eq!((loads[0].line_no, loads[1].line_no), (1, 13));
    assert!(loads[0].path.ends_with("AGENTS.md"));
    assert_eq!(loads[0].kind, "Project");
    let before = evidence::instruction_text(&s.store, s.session, &loads[0]).unwrap();
    let after = evidence::instruction_text(&s.store, s.session, &loads[1]).unwrap();
    assert!(before.contains("[R2] Never edit files in migrations/."));
    assert!(after.contains("[R1] Use pnpm") && !after.contains("[R2]"));
}

// Claude Code writes a blob only for messages that aren't already chat entries
// (seen on 2.1.330), so a request can point at messages with no blob.
#[test]
fn counts_messages_the_transcript_keeps_no_copy_of() {
    let s = scanned("delivery.jsonl");
    let request = evidence::request_messages(&s.store, s.session, "dreq-04").unwrap();
    assert_eq!(request.messages.len(), 2);
    assert_eq!(request.unavailable, 1);
}
