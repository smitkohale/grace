//! Finding things in Grace's own data (spec §8.6).

mod common;

use common::{Fixture, SECRET, Spec};
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::keep::Keep;
use grace_core::search::{self, Found, FoundKind};
use grace_core::store::Store;
use grace_core::{Redactor, scan, tasks};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::time::Instant;

fn find(store: &Store, question: &str) -> Vec<Found> {
    search::search(store, question, None, 8, &Redactor::default()).unwrap()
}

/// A Claude Code session on disk: each entry is who spoke and what they said.
fn transcript(home: &Path, id: &str, cwd: &str, said: &[(&str, &str)]) {
    let folder = home.join("projects").join("a-project");
    fs::create_dir_all(&folder).unwrap();
    let lines: Vec<String> = said
        .iter()
        .enumerate()
        .map(|(at, (who, text))| {
            let mut entry = json!({
                "type": who, "sessionId": id, "cwd": cwd, "version": "2.1.330",
                "uuid": format!("{id}-{at}"),
                "timestamp": format!("2026-12-12T10:{:02}:00.000Z", at % 60),
                "message": { "role": who, "content": [{ "type": "text", "text": text }] },
            });
            if *who == "assistant" {
                entry["message"]["model"] = "claude-opus-5-5".into();
            }
            entry.to_string()
        })
        .collect();
    fs::write(folder.join(format!("{id}.jsonl")), lines.join("\n") + "\n").unwrap();
}

fn scanned(home: &Path, store: &mut Store) {
    let claude: Box<dyn Adapter> = Box::new(ClaudeCode::new(home.join("projects")));
    scan::scan(store, &[claude], &Redactor::default(), &mut |_| {}).unwrap();
}

#[test]
fn finds_what_was_said_deep_in_a_long_message_and_where() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("Maple & Moss").display().to_string();
    let long = format!(
        "{}\nWe stopped using npm because installs were slow. The key was {SECRET}.",
        "Here is the plan for the shop page. ".repeat(20)
    );
    transcript(
        dir.path(),
        "s1",
        &cwd,
        &[("user", "Please look at the build"), ("assistant", &long)],
    );
    let mut store = Store::open_in_memory().unwrap();
    scanned(dir.path(), &mut store);
    let found = find(&store, "Why did we stop using npm?");
    assert_eq!(found.len(), 1, "{found:?}");
    let one = &found[0];
    assert_eq!(one.kind, FoundKind::Answered);
    assert!(one.text.contains("stopped using npm"), "{}", one.text);
    assert!(!one.text.contains(SECRET), "{}", one.text);
    assert_eq!((one.line_no, one.turn), (Some(2), Some(1)));
    assert!(one.file.as_ref().unwrap().ends_with("s1.jsonl"));
    assert_eq!(one.project_name, "Maple & Moss");
}

#[test]
fn a_session_that_grows_changes_or_goes_is_found_as_it_is_now() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = "/work/shop";
    let mut store = Store::open_in_memory().unwrap();
    let first = [("user", "Paint the harbour mural")];
    transcript(dir.path(), "s1", cwd, &first);
    scanned(dir.path(), &mut store);
    assert_eq!(find(&store, "harbour").len(), 1);

    transcript(
        dir.path(),
        "s1",
        cwd,
        &[first[0], ("assistant", "The lighthouse is next")],
    );
    scanned(dir.path(), &mut store);
    assert_eq!(find(&store, "harbour").len(), 1, "read once");
    assert_eq!(find(&store, "lighthouse").len(), 1);

    transcript(
        dir.path(),
        "s1",
        cwd,
        &[("user", "Something else entirely")],
    );
    scanned(dir.path(), &mut store);
    assert!(find(&store, "harbour lighthouse").is_empty());

    fs::remove_file(dir.path().join("projects/a-project/s1.jsonl")).unwrap();
    scanned(dir.path(), &mut store);
    assert!(find(&store, "entirely").is_empty());
}

#[test]
fn finds_rules_decisions_and_tasks_first() {
    let mut fixture = Fixture::new();
    let project = fixture.project("Maple & Moss");
    let mut keep = Keep::create(&project, "Maple & Moss");
    keep.add_rule("Use pnpm, never npm.", true).unwrap();
    keep.add_decision("We chose pnpm because installs were slow.", "2026-12-12")
        .unwrap();
    keep.save().unwrap();
    fixture.session(
        &project,
        Spec {
            id: "s1",
            started: "2026-12-16T10:00:00.000Z",
            ended: "2026-12-16T11:00:00.000Z",
            prompts: &[("Install with pnpm", 3)],
            ..Spec::default()
        },
    );
    let path = project.display().to_string();
    let task = tasks::add(&fixture.store, &path, "Remove the slow installs note").unwrap();

    let found = find(&fixture.store, "why pnpm? slow installs?");
    let kinds: Vec<_> = found.iter().map(|one| one.kind).collect();
    assert_eq!(kinds[0], FoundKind::Decision, "{found:?}");
    assert_eq!(found[0].at.as_deref(), Some("2026-12-12"));
    assert!(found[0].file.as_ref().unwrap().ends_with("keep.toml"));
    for kind in [FoundKind::Rule, FoundKind::Task] {
        assert!(kinds[..3].contains(&kind), "{kinds:?}");
    }
    let found_task = found.iter().find(|one| one.kind == FoundKind::Task);
    assert_eq!(found_task.unwrap().id, Some(task.id.to_string()));
    assert_eq!(
        kinds.last(),
        Some(&FoundKind::Asked),
        "the session comes last"
    );

    let elsewhere = search::search(
        &fixture.store,
        "pnpm",
        Some("/another"),
        8,
        &Redactor::default(),
    );
    assert!(elsewhere.unwrap().is_empty());
}

#[test]
fn any_characters_are_safe() {
    let store = Store::open_in_memory().unwrap();
    for question in [
        "",
        "\"",
        "a AND (",
        "NEAR(x y)",
        "words:*",
        "'; DROP TABLE x; --",
        "日本 ñ",
    ] {
        assert!(find(&store, question).is_empty(), "{question}");
    }
}

/// 100 MB of sessions: a result takes under 100 ms (docs/plans/m5.md, Task 2).
/// Run by hand: `cargo test --release --test search -- --ignored --nocapture`.
#[test]
#[ignore = "writes 100 MB"]
fn search_is_quick_on_100_mb() {
    let dir = tempfile::tempdir().unwrap();
    let words: Vec<String> = (0..5000)
        .map(|n| format!("w{:x}ord", n * 7919 % 100_003))
        .collect();
    let mut at = 1usize;
    for session in 0..20 {
        let said: Vec<(&str, String)> = (0..2000)
            .map(|n| {
                let text: Vec<&str> = (0..260)
                    .map(|_| {
                        at = at.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                        words[(at >> 33) % words.len()].as_str()
                    })
                    .collect();
                (
                    if n % 4 == 0 { "user" } else { "assistant" },
                    text.join(" "),
                )
            })
            .collect();
        let said: Vec<(&str, &str)> = said
            .iter()
            .map(|(who, text)| (*who, text.as_str()))
            .collect();
        transcript(dir.path(), &format!("s{session}"), "/work/big", &said);
    }
    let path = dir.path().join("grace.db");
    let mut store = Store::open(&path).unwrap();
    let start = Instant::now();
    scanned(dir.path(), &mut store);
    println!(
        "read in {:?}, database {} MB",
        start.elapsed(),
        fs::metadata(&path).unwrap().len() >> 20
    );
    let mut took = Vec::new();
    for n in 0..20 {
        let question = format!(
            "why {} and {} with {}",
            words[n * 3],
            words[n * 7 + 1],
            words[n * 11 + 2]
        );
        let start = Instant::now();
        assert!(!find(&store, &question).is_empty());
        took.push(start.elapsed());
    }
    took.sort();
    println!("search p50 {:?}, slowest {:?}", took[10], took[19]);
    assert!(took[19].as_millis() < 100, "{took:?}");
}

#[test]
fn a_notice_from_the_app_isnt_what_the_person_asked() {
    let dir = tempfile::tempdir().unwrap();
    let said = "<system-reminder>npm npm: hidden words</system-reminder>\nWhy is npm slow?";
    let cwd = dir.path().join("shop").display().to_string();
    transcript(dir.path(), "s1", &cwd, &[("user", said)]);
    let mut store = Store::open_in_memory().unwrap();
    scanned(dir.path(), &mut store);
    let found = find(&store, "npm");
    assert_eq!(found[0].text, "Why is npm slow?");
}

#[test]
fn a_big_project_doesnt_crowd_out_a_small_one() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name).display().to_string();
    let texts: Vec<String> = (0..450).map(|n| format!("test failed {n}")).collect();
    let big: Vec<(&str, &str)> = texts.iter().map(|text| ("user", text.as_str())).collect();
    transcript(dir.path(), "s1", &at("big"), &big);
    let small = format!("{} the test failed here", "Many other words. ".repeat(20));
    transcript(dir.path(), "s2", &at("small"), &[("user", &small)]);
    let mut store = Store::open_in_memory().unwrap();
    scanned(dir.path(), &mut store);
    let redactor = Redactor::default();
    let found = search::search(&store, "test failed", Some(&at("small")), 8, &redactor).unwrap();
    assert_eq!(found.len(), 1, "{found:?}");
}
