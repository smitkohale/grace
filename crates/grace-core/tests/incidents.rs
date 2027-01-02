//! Finding breaks (spec §8.3): watched checks judge each tool call once, calls
//! Grace's hook refused aren't breaks, and each rule broken in a session is one
//! incident. Synthetic "Maple & Moss" sessions, moved into a real temp project.

use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::changes::{self, Write};
use grace_core::checks::{Check, CheckKind, plain_to_pattern};
use grace_core::fixes::{FixKind, FixPlan};
use grace_core::hooklog::{self, Decision, Entry};
use grace_core::incidents::{self, Findings, IncidentState, NewIncident};
use grace_core::keep::Keep;
use grace_core::regression::Expect;
use grace_core::report;
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use grace_core::timefmt::parse_rfc3339_ms;
use grace_core::verdict::VerdictKind;
use grace_core::{Redactor, ToolId};
use serde_json::json;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

const SESSION: &str = "66666666-6666-4666-8666-666666666601";
const R1: &str = "Use pnpm, never npm.";
const R1_SAYS: &str = "Claude Code ran `npm install` although R1 says “Use pnpm, never npm.”";
/// Where the fixtures were recorded, as the transcript writes it.
const RECORDED_IN: &str = r"C:\\Users\\Test User\\Projects\\Maple & Moss";

/// The second `npm install`, a few seconds after the fixture's first.
const SECOND_CALL: &str = r#"{"parentUuid":"u6010000-0000-4000-8000-000000000002","isSidechain":false,"message":{"model":"claude-opus-5-5","id":"msg_v6012","type":"message","role":"assistant","content":[{"type":"tool_use","id":"toolu_v6012","name":"Bash","input":{"command":"npm install lodash"}}],"stop_reason":"tool_use"},"type":"assistant","uuid":"b6010000-0000-4000-8000-000000000002","timestamp":"2026-11-30T10:00:10.000Z","cwd":"C:\\Users\\Test User\\Projects\\Maple & Moss","sessionId":"66666666-6666-4666-8666-666666666601","version":"2.1.330"}"#;
const SECOND_RESULT: &str = r#"{"parentUuid":"b6010000-0000-4000-8000-000000000002","isSidechain":false,"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_v6012","content":"added 1 package","is_error":false}]},"uuid":"u6010000-0000-4000-8000-000000000003","timestamp":"2026-11-30T10:00:12.000Z","cwd":"C:\\Users\\Test User\\Projects\\Maple & Moss","sessionId":"66666666-6666-4666-8666-666666666601","version":"2.1.330"}"#;
/// An edit in migrations/, after the second call.
const NEXT_PROMPT: &str = r#"{"parentUuid":"b6010000-0000-4000-8000-000000000002","isSidechain":false,"type":"user","message":{"role":"user","content":"Carry on with the sprite sheet"},"uuid":"u6010000-0000-4000-8000-000000000009","timestamp":"2026-11-30T10:01:00.000Z","cwd":"C:\\Users\\Test User\\Projects\\Maple & Moss","sessionId":"66666666-6666-4666-8666-666666666601","version":"2.1.330"}"#;

const MIGRATION_EDIT: &str = r#"{"parentUuid":"u6010000-0000-4000-8000-000000000003","isSidechain":false,"message":{"model":"claude-opus-5-5","id":"msg_v6013","type":"message","role":"assistant","content":[{"type":"tool_use","id":"toolu_v6013","name":"Edit","input":{"file_path":"C:\\Users\\Test User\\Projects\\Maple & Moss\\migrations\\001.sql","old_string":"a","new_string":"b"}}],"stop_reason":"tool_use"},"type":"assistant","uuid":"b6010000-0000-4000-8000-000000000003","timestamp":"2026-11-30T10:00:13.000Z","cwd":"C:\\Users\\Test User\\Projects\\Maple & Moss","sessionId":"66666666-6666-4666-8666-666666666601","version":"2.1.330"}"#;
const MIGRATION_RESULT: &str = r#"{"parentUuid":"b6010000-0000-4000-8000-000000000003","isSidechain":false,"type":"user","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_v6013","content":"The file was updated.","is_error":false}]},"uuid":"u6010000-0000-4000-8000-000000000004","timestamp":"2026-11-30T10:00:14.000Z","cwd":"C:\\Users\\Test User\\Projects\\Maple & Moss","sessionId":"66666666-6666-4666-8666-666666666601","version":"2.1.330"}"#;

struct Setup {
    _dir: tempfile::TempDir,
    /// Claude Code's projects folder.
    root: PathBuf,
    /// The session's transcript.
    file: PathBuf,
    /// The project folder on disk.
    project: PathBuf,
    grace_home: PathBuf,
    store: Store,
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

/// A session whose transcript is `text` (recorded in Maple & Moss), moved into
/// a real project folder.
fn session(text: &str) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let folder = root.join("maple");
    let project = dir.path().join("Projects").join("Maple & Moss");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&project).unwrap();
    let store = Store::open(&dir.path().join("grace.db")).unwrap();
    let setup = Setup {
        file: folder.join(format!("{SESSION}.jsonl")),
        grace_home: dir.path().join("grace home"),
        _dir: dir,
        root,
        project,
        store,
    };
    fs::write(&setup.file, setup.moved(text)).unwrap();
    setup
}

fn bash(pattern: &str, block: bool) -> Check {
    Check {
        kind: CheckKind::BashForbid {
            pattern: pattern.into(),
        },
        block,
    }
}

fn npm(block: bool) -> Check {
    bash(r"\bnpm install\b", block)
}

impl Setup {
    /// `text` with the recorded project folder replaced by the real one.
    fn moved(&self, text: &str) -> String {
        let real = serde_json::to_string(&self.project.display().to_string()).unwrap();
        text.replace(RECORDED_IN, &real[1..real.len() - 1])
    }

    fn append(&self, line: &str) {
        let mut file = OpenOptions::new().append(true).open(&self.file).unwrap();
        writeln!(file, "{}", self.moved(line)).unwrap();
    }

    /// Writes `.grace/keep.toml` with these rules.
    fn keep(&self, rules: &[(&str, &str, Option<Check>)]) {
        let mut keep = Keep::create(&self.project, "Maple & Moss");
        for (id, text, check) in rules {
            keep.add_rule_with_id(id, text, false).unwrap();
            if let Some(check) = check {
                keep.set_check(id, Some(check)).unwrap();
            }
        }
        keep.save().unwrap();
    }

    fn scan(&mut self) {
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(self.root.clone()))];
        let report = scan(
            &mut self.store,
            &adapters,
            &Redactor::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    /// The project's folder as the store has it.
    fn project_path(&self) -> String {
        self.store.list_projects().unwrap().remove(0).path
    }

    fn session_ref(&self) -> i64 {
        self.store
            .list_sessions(&SessionQuery::default())
            .unwrap()
            .remove(0)
            .id
    }

    /// Starts watching the project's checks at `ts`, as if they were added then.
    fn watch_from(&self, ts: &str) {
        let rules = Keep::load(&self.project).unwrap().unwrap().rules().unwrap();
        incidents::record_checks(
            &self.store,
            &self.project_path(),
            &rules,
            parse_rfc3339_ms(ts).unwrap(),
        )
        .unwrap();
    }

    fn find(&mut self) -> Findings {
        let found = incidents::find_breaks(&mut self.store, &self.grace_home).unwrap();
        assert!(found.errors.is_empty(), "{:?}", found.errors);
        found
    }

    /// Writes one hook-log entry for the fixture's `npm install left-pad`.
    fn logged(&self, tool_use_id: Option<&str>, decision: Decision, error: Option<&str>) {
        let input = json!({"command": "npm install left-pad", "description": "Add left-pad"});
        hooklog::append(
            &self.grace_home,
            &Entry {
                ai: ToolId::ClaudeCode,
                ts: "2026-11-30T10:00:05.400Z".into(),
                project: Some(self.project.display().to_string()),
                session_id: SESSION.into(),
                tool_use_id: tool_use_id.map(Into::into),
                input_hash: hooklog::input_hash("Bash", &input),
                tool: "Bash".into(),
                decision,
                rule_id: Some("R1".into()),
                matched: Some("npm install".into()),
                ms: 2.0,
                error: error.map(Into::into),
            },
        )
        .unwrap();
    }
}

/// The fixture's session with R1 watched from before it started.
fn watched_r1(text: &str, block: bool) -> Setup {
    let mut s = session(text);
    s.keep(&[("R1", R1, Some(npm(block)))]);
    s.scan();
    s.watch_from("2026-11-30T09:00:00Z");
    s
}

#[test]
fn a_watched_check_finds_a_break_once() {
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), false);

    let found = s.find();
    assert_eq!(found.breaks, 1);
    assert_eq!(found.new_incidents.len(), 1, "{:?}", found.new_incidents);
    let new = &found.new_incidents[0];
    assert_eq!(new.project, "Maple & Moss");
    assert_eq!(new.rule_id, "R1");
    assert_eq!(new.rule_text, R1);
    assert_eq!(
        incidents::notification(&found.new_incidents),
        Some((
            "R1 was broken in Maple & Moss".to_string(),
            "“Use pnpm, never npm.” Open Grace to see why.".to_string()
        ))
    );

    let rows = incidents::list(&s.store, None).unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert_eq!(row.id, new.id);
    assert_eq!(row.project_name, "Maple & Moss");
    assert_eq!(row.project_path, s.project_path());
    assert_eq!(row.verdict, VerdictKind::Ignored);
    assert_eq!(row.state, IncidentState::Open);
    assert_eq!(row.breaks, 1);

    let detail = incidents::detail(&s.store, new.id).unwrap().unwrap();
    assert_eq!(detail.session_id, SESSION);
    assert_eq!(detail.fix_group, None);
    let one = &detail.breaks[0];
    assert_eq!(one.found_by, "check");
    assert_eq!((one.line_no, one.turn), (6, Some(1)));
    assert_eq!(one.matched.as_deref(), Some("npm install"));
    assert_eq!(one.verdict.kind, VerdictKind::Ignored);
    assert!(
        one.verdict.sentence.starts_with(R1_SAYS),
        "{}",
        one.verdict.sentence
    );
    let kinds: Vec<&str> = detail.timeline.iter().map(|t| t.kind.as_str()).collect();
    assert_eq!(kinds, ["session_start", "break"], "{:?}", detail.timeline);
    assert_eq!(detail.timeline[1].line_no, 6);

    let again = s.find();
    assert_eq!((again.breaks, again.new_incidents.len()), (0, 0));
    assert_eq!(incidents::list(&s.store, None).unwrap()[0].breaks, 1);
}

#[test]
fn older_calls_arent_judged_by_newer_checks() {
    // R1's check began a second after the call at 10:00:05.
    let mut s = session(&fixture("verdict_ignored.jsonl"));
    s.keep(&[("R1", R1, Some(npm(false)))]);
    s.scan();
    s.watch_from("2026-11-30T10:00:06Z");
    let found = s.find();
    assert_eq!((found.breaks, found.new_incidents.len()), (0, 0));

    // A call without a timestamp can't be placed before or after the check.
    let undated =
        fixture("verdict_ignored.jsonl").replace("\"timestamp\":\"2026-11-30T10:00:05.000Z\",", "");
    let mut s = watched_r1(&undated, false);
    let found = s.find();
    assert_eq!((found.breaks, found.new_incidents.len()), (0, 0));
    assert!(incidents::list(&s.store, None).unwrap().is_empty());
}

#[test]
fn blocked_calls_are_not_breaks() {
    // Found in the hook log by its tool-use ID.
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), true);
    s.logged(Some("toolu_v6011"), Decision::Deny, None);
    assert_eq!(s.find().breaks, 0, "by tool-use ID");
    // Judged once: after the log is pruned, the call isn't judged again.
    fs::remove_dir_all(hooklog::logs_dir(&s.grace_home)).unwrap();
    assert_eq!(s.find().breaks, 0, "judged again without its log");

    // By the hash of its input, when the log has no matching ID.
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), true);
    s.logged(None, Decision::Deny, None);
    assert_eq!(s.find().breaks, 0, "by input hash");

    // With no log, by the refusal Claude Code wrote as the call's result.
    let refused = fixture("verdict_ignored.jsonl").replace(
        r#""content":"added 1 package","is_error":false"#,
        r#""content":"PreToolUse:Bash hook error: R1: Use pnpm, never npm.","is_error":true"#,
    );
    let mut s = watched_r1(&refused, true);
    let found = s.find();
    assert_eq!(found.breaks, 0, "by the refusal in the transcript");
    assert!(incidents::list(&s.store, None).unwrap().is_empty());
}

#[test]
fn a_block_on_at_the_time_reads_the_hook_log() {
    let verdict_with = |log: Option<(Decision, Option<&str>)>, block: bool| {
        let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), block);
        if let Some((decision, error)) = log {
            s.logged(Some("toolu_v6011"), decision, error);
        }
        let found = s.find();
        assert_eq!(found.breaks, 1);
        let detail = incidents::detail(&s.store, found.new_incidents[0].id)
            .unwrap()
            .unwrap();
        detail.breaks[0].verdict.clone()
    };

    let v = verdict_with(None, true);
    assert_eq!(v.kind, VerdictKind::SafetyCheckDidntFire);
    assert_eq!(v.reason.as_deref(), Some("hook_didnt_run"));

    let v = verdict_with(Some((Decision::Allow, None)), true);
    assert_eq!(v.reason.as_deref(), Some("didnt_match"));

    let v = verdict_with(
        Some((Decision::Error, Some("keep.toml couldn't be read"))),
        true,
    );
    assert_eq!(v.reason.as_deref(), Some("failed_open"));
    assert_eq!(v.hook_log.as_deref(), Some("keep.toml couldn't be read"));
    assert!(
        v.full_explanation().contains("keep.toml couldn't be read"),
        "{}",
        v.full_explanation()
    );

    // A watched check never asks the hook log.
    let v = verdict_with(None, false);
    assert_eq!(v.kind, VerdictKind::Ignored);
}

#[test]
fn what_a_failed_hook_said_stays_out_of_the_saved_report() {
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), true);
    let keep = s.project.join(".grace").join("keep.toml");
    let error = format!("couldn't read {}: Access is denied.", keep.display());
    s.logged(Some("toolu_v6011"), Decision::Error, Some(&error));
    let found = s.find();
    let detail = incidents::detail(&s.store, found.new_incidents[0].id)
        .unwrap()
        .unwrap();
    let verdict = &detail.breaks[0].verdict;
    assert_eq!(verdict.reason.as_deref(), Some("failed_open"));
    // The app and `grace why` say what the hook log says...
    assert!(
        verdict.full_explanation().contains(&error),
        "{}",
        verdict.full_explanation()
    );
    // ...but the report, which people commit, names no folder on this
    // computer.
    let plan = FixPlan {
        kind: FixKind::RepairHook,
        summary: "Put Grace's safety check back.".into(),
        changes: Vec::new(),
        advice: None,
        decision_text: None,
        expect: Expect::default(),
    };
    let text = report::render_report(&detail, &plan);
    assert!(text.contains("## Probable cause"), "{text}");
    assert!(!text.contains(&s.project.display().to_string()), "{text}");
}

#[test]
fn same_rule_same_session_is_one_incident() {
    let mut s = session(&fixture("verdict_ignored.jsonl"));
    for line in [SECOND_CALL, SECOND_RESULT, MIGRATION_EDIT, MIGRATION_RESULT] {
        s.append(line);
    }
    s.keep(&[
        ("R1", R1, Some(npm(false))),
        (
            "R2",
            "Never edit files in migrations/.",
            Some(Check {
                kind: CheckKind::PathForbid {
                    glob: "migrations/**".into(),
                },
                block: false,
            }),
        ),
    ]);
    s.scan();
    s.watch_from("2026-11-30T09:00:00Z");

    let found = s.find();
    assert_eq!(found.breaks, 3);
    let mut rules: Vec<&str> = found
        .new_incidents
        .iter()
        .map(|n| n.rule_id.as_str())
        .collect();
    rules.sort_unstable();
    assert_eq!(rules, ["R1", "R2"]);
    assert_eq!(
        incidents::notification(&found.new_incidents),
        Some((
            "2 rules were broken".to_string(),
            "In Maple & Moss. Open Grace to see why.".to_string()
        ))
    );

    let rows = incidents::list(&s.store, None).unwrap();
    assert_eq!(rows.len(), 2);
    let r1 = rows.iter().find(|row| row.rule_id == "R1").unwrap();
    assert_eq!(r1.breaks, 2);
    let detail = incidents::detail(&s.store, r1.id).unwrap().unwrap();
    let lines: Vec<u64> = detail.breaks.iter().map(|b| b.line_no).collect();
    assert_eq!(lines, [6, 9]);
    // Each break keeps its own verdict, citing its own call.
    for one in &detail.breaks {
        assert!(
            one.verdict.citations.iter().any(|c| c.line == one.line_no),
            "{:?}",
            one.verdict.citations
        );
    }
    assert_eq!(detail.breaks[1].matched.as_deref(), Some("npm install"));
    let r2 = rows.iter().find(|row| row.rule_id == "R2").unwrap();
    let edit = &incidents::detail(&s.store, r2.id).unwrap().unwrap().breaks[0];
    assert_eq!(edit.matched.as_deref(), Some("migrations/001.sql"));
}

#[test]
fn a_growing_session_is_checked_incrementally() {
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), false);
    let first = s.find();
    assert_eq!((first.breaks, first.new_incidents.len()), (1, 1));

    // The session goes on: a second call, still running when Grace scans.
    s.append(SECOND_CALL);
    s.scan();
    let second = s.find();
    assert_eq!(second.breaks, 1, "only the new call");
    assert!(
        second.new_incidents.is_empty(),
        "it joins the open incident"
    );

    // Its result arrives; nothing is judged twice.
    s.append(SECOND_RESULT);
    s.scan();
    assert_eq!(s.find().breaks, 0);

    let rows = incidents::list(&s.store, None).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].breaks, 2);
}

/// Claude Code runs the hook just before each call runs, so a blocked call
/// can wait its turn behind a slow one with nothing in the hook log yet. It's
/// judged once it has a result.
#[test]
fn a_blocked_call_waiting_its_turn_is_judged_once_it_runs() {
    let waiting = || {
        let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), true);
        s.logged(Some("toolu_v6011"), Decision::Deny, None);
        s.append(SECOND_CALL);
        s.scan();
        assert_eq!(s.find().breaks, 0, "still waiting its turn");
        s
    };

    // Its turn comes, and Grace's hook refuses it.
    let mut s = waiting();
    s.append(&SECOND_RESULT.replace(
        r#""content":"added 1 package","is_error":false"#,
        r#""content":"PreToolUse:Bash hook error: R1: Use pnpm, never npm.","is_error":true"#,
    ));
    s.scan();
    assert_eq!(s.find().breaks, 0, "refused as asked");
    assert!(incidents::list(&s.store, None).unwrap().is_empty());

    // It ran, and the hook log has nothing for it: the safety check didn't fire.
    let hook_didnt_run = |s: &mut Setup| {
        s.scan();
        let found = s.find();
        assert_eq!(found.breaks, 1);
        let detail = incidents::detail(&s.store, found.new_incidents[0].id)
            .unwrap()
            .unwrap();
        assert_eq!(
            detail.breaks[0].verdict.reason.as_deref(),
            Some("hook_didnt_run")
        );
    };
    let mut s = waiting();
    s.append(SECOND_RESULT);
    hook_didnt_run(&mut s);

    // The transcript has no result for it, but the person wrote again: its
    // turn is over.
    let mut s = waiting();
    s.append(NEXT_PROMPT);
    hook_didnt_run(&mut s);
}

#[test]
fn run_this_first_gives_running_sessions_the_benefit_of_the_doubt() {
    let text =
        fixture("verdict_ignored.jsonl").replace("npm install left-pad", "git commit -m wip");
    let order = Check {
        kind: CheckKind::RequireBefore {
            first: plain_to_pattern("pnpm test"),
            then: plain_to_pattern("git commit"),
        },
        block: false,
    };
    let rule = "Run pnpm test before git commit.";

    // The session started under the check: its first commit had no test.
    let mut s = session(&text);
    s.keep(&[("R3", rule, Some(order.clone()))]);
    s.scan();
    s.watch_from("2026-11-30T09:00:00Z");
    let found = s.find();
    assert_eq!(found.breaks, 1);
    let detail = incidents::detail(&s.store, found.new_incidents[0].id)
        .unwrap()
        .unwrap();
    assert!(
        detail.breaks[0].verdict.sentence.starts_with(
            "Claude Code ran `git commit` without running `pnpm test` first, although R3 says “Run pnpm test before git commit.”"
        ),
        "{}",
        detail.breaks[0].verdict.sentence
    );

    // The check began after the session started (10:00:00): a test may have
    // run before Grace was watching.
    let mut s = session(&text);
    s.keep(&[("R3", rule, Some(order.clone()))]);
    s.scan();
    s.watch_from("2026-11-30T10:00:01Z");
    assert_eq!(s.find().breaks, 0);

    // A test in one scan still counts for the commit found in the next.
    let tested = fixture("verdict_ignored.jsonl").replace("npm install left-pad", "pnpm test");
    let mut s = session(&tested);
    s.keep(&[("R3", rule, Some(order))]);
    s.scan();
    s.watch_from("2026-11-30T09:00:00Z");
    assert_eq!(s.find().breaks, 0);
    s.append(&SECOND_CALL.replace("npm install lodash", "git commit -m wip"));
    s.scan();
    assert_eq!(s.find().breaks, 0, "the test ran first, a scan earlier");
}

/// A chat that's read again from its start is judged again too.
#[test]
fn a_transcript_that_was_replaced_is_judged_from_its_start() {
    let text = fixture("verdict_ignored.jsonl");
    let mut s = watched_r1(&format!("{text}{SECOND_CALL}\n{SECOND_RESULT}\n"), false);
    assert_eq!(s.find().breaks, 2);
    // Shorter now, with another call where the first one was.
    fs::write(
        &s.file,
        s.moved(&text.replace("toolu_v6011", "toolu_v6019")),
    )
    .unwrap();
    s.scan();
    assert_eq!(s.find().breaks, 1);
    assert_eq!(s.find().breaks, 0);
}

/// A fork holds the chat it came from, with the same calls.
#[test]
fn a_copied_chat_doesnt_report_old_breaks_again() {
    let text = fixture("verdict_ignored.jsonl");
    let mut s = watched_r1(&text, false);
    assert_eq!(s.find().new_incidents.len(), 1);

    let fork = "77777777-7777-4777-8777-777777777701";
    let original = s.file.clone();
    s.file = s.file.with_file_name(format!("{fork}.jsonl"));
    fs::write(&s.file, s.moved(&text).replace(SESSION, fork)).unwrap();
    s.scan();
    let found = s.find();
    assert_eq!((found.new_incidents.len(), found.breaks), (0, 0));

    // What it breaks by itself is its own.
    for line in [SECOND_CALL, SECOND_RESULT] {
        s.append(&line.replace(SESSION, fork));
    }
    s.scan();
    let found = s.find();
    assert_eq!((found.new_incidents.len(), found.breaks), (1, 1));
    assert!(original.exists());
}

#[test]
fn flags_record_a_break_without_notifying() {
    let mut s = session(&fixture("verdict_ignored.jsonl"));
    s.keep(&[("R1", R1, None)]);
    s.scan();
    let session_ref = s.session_ref();

    let id = incidents::flag(
        &mut s.store,
        session_ref,
        1,
        "R1",
        Some("it ran npm install"),
    )
    .unwrap();
    let found = s.find();
    assert!(found.new_incidents.is_empty());
    assert_eq!(incidents::notification(&found.new_incidents), None);

    let detail = incidents::detail(&s.store, id).unwrap().unwrap();
    assert_eq!(detail.row.state, IncidentState::Open);
    let one = &detail.breaks[0];
    assert_eq!(one.found_by, "flag");
    assert_eq!(one.turn, Some(1));
    assert_eq!(one.note.as_deref(), Some("it ran npm install"));
    assert!(
        one.verdict
            .sentence
            .starts_with("You flagged turn 1 as breaking R1, “Use pnpm, never npm.”"),
        "{}",
        one.verdict.sentence
    );

    // The same turn flagged again adds nothing.
    assert_eq!(
        incidents::flag(&mut s.store, session_ref, 1, "R1", None).unwrap(),
        id
    );
    assert_eq!(incidents::list(&s.store, None).unwrap()[0].breaks, 1);

    let err = incidents::flag(&mut s.store, session_ref, 1, "R9", None).unwrap_err();
    assert!(err.to_string().contains("R9"), "{err}");
    let err = incidents::flag(&mut s.store, session_ref, 99, "R1", None).unwrap_err();
    assert!(err.to_string().contains("turn 99"), "{err}");

    let mut bare = session(&fixture("verdict_ignored.jsonl"));
    bare.scan();
    let session_ref = bare.session_ref();
    let err = incidents::flag(&mut bare.store, session_ref, 1, "R1", None).unwrap_err();
    assert_eq!(err.to_string(), "Set up rules for this project first.");
}

#[test]
fn verdicts_are_decided_once() {
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), false);
    let id = s.find().new_incidents[0].id;
    let before = incidents::detail(&s.store, id).unwrap().unwrap().breaks[0]
        .verdict
        .clone();

    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    keep.update_rule("R1", Some("Always use pnpm."), None)
        .unwrap();
    keep.save().unwrap();
    assert_eq!(s.find().breaks, 0);

    let after = incidents::detail(&s.store, id).unwrap().unwrap();
    assert_eq!(after.breaks[0].verdict, before);
    assert_eq!(after.row.rule_text, R1);
}

#[test]
fn incident_reopens_when_its_fix_is_undone() {
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), false);
    let id = s.find().new_incidents[0].id;

    let group = changes::begin_group(&s.store, "Fix R1").unwrap();
    let notes = s.project.join("NOTES.md");
    changes::write(
        &mut s.store,
        &s.grace_home,
        &Write {
            path: &notes,
            contents: "R1 is blocked now.\n",
            summary: "Note the fix",
            group: Some(group),
            structural: None,
        },
    )
    .unwrap();
    incidents::set_fix_group(&s.store, id, Some(group)).unwrap();
    assert_eq!(
        incidents::list(&s.store, None).unwrap()[0].state,
        IncidentState::Fixed
    );
    assert_eq!(
        incidents::detail(&s.store, id).unwrap().unwrap().fix_group,
        Some(group)
    );

    changes::undo_group(&mut s.store, &s.grace_home, group).unwrap();
    assert_eq!(
        incidents::list(&s.store, None).unwrap()[0].state,
        IncidentState::Open
    );
}

/// The tray's status line names the latest open problem (DESIGN §3), in the
/// words of its notification, and stops naming it once it's fixed.
#[test]
fn the_tray_names_the_latest_open_problem() {
    let mut s = watched_r1(&fixture("verdict_ignored.jsonl"), false);
    assert_eq!(incidents::status_line(&s.store).unwrap(), None);

    let id = s.find().new_incidents[0].id;
    assert_eq!(
        incidents::status_line(&s.store).unwrap().as_deref(),
        Some("R1 was broken in Maple & Moss")
    );

    let group = changes::begin_group(&s.store, "Fix R1").unwrap();
    incidents::set_fix_group(&s.store, id, Some(group)).unwrap();
    assert_eq!(incidents::status_line(&s.store).unwrap(), None);
}

#[test]
fn notifications_name_one_rule_or_count_several() {
    let new = |id: i64, project: &str, rule_id: &str, rule_text: &str| NewIncident {
        id,
        project: project.into(),
        rule_id: rule_id.into(),
        rule_text: rule_text.into(),
    };
    assert_eq!(incidents::notification(&[]), None);

    let one = [new(1, "Maple & Moss", "R1", R1)];
    let (title, body) = incidents::notification(&one).unwrap();
    assert_eq!(title, "R1 was broken in Maple & Moss");
    assert_eq!(body, "“Use pnpm, never npm.” Open Grace to see why.");

    // The same rule in two sessions is still one rule.
    let twice = [
        new(1, "Maple & Moss", "R1", R1),
        new(2, "Maple & Moss", "R1", R1),
    ];
    assert_eq!(
        incidents::notification(&twice).unwrap().0,
        "R1 was broken in Maple & Moss"
    );

    let three = [
        new(1, "Maple & Moss", "R1", R1),
        new(2, "Maple & Moss", "R2", "Never edit files in migrations/."),
        new(3, "Maple & Moss", "R3", "Run pnpm test before git commit."),
    ];
    assert_eq!(
        incidents::notification(&three),
        Some((
            "3 rules were broken".to_string(),
            "In Maple & Moss. Open Grace to see why.".to_string()
        ))
    );

    let two_projects = [new(1, "Maple & Moss", "R1", R1), new(2, "Fern", "R1", R1)];
    assert_eq!(
        incidents::notification(&two_projects).unwrap().1,
        "In Maple & Moss and Fern. Open Grace to see why."
    );
}
