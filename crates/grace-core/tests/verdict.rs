//! Why a rule broke, decided without AI (spec §8.3), on synthetic sessions from
//! the "Maple & Moss" project. Each fixture ends in the call that breaks a
//! rule; the tests find that call the way a scan does, then ask for the
//! verdict.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::checks::{Call, Check, CheckKind, Compiled, OrderState};
use grace_core::evidence;
use grace_core::keep::Rule;
use grace_core::manifest::{self, Status};
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use grace_core::verdict::{
    self, BreakPoint, Broke, Confidence, Context, HookOutcome, Verdict, VerdictKind,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

/// Where the fixtures were recorded.
const PROJECT: &str = r"C:\Users\Test User\Projects\Maple & Moss";
const R1_SAYS: &str = "Claude Code ran `npm install` although R1 says “Use pnpm, never npm.”";

struct Setup {
    _dir: tempfile::TempDir,
    store: Store,
    session: i64,
    session_id: String,
    /// A real folder standing in for the project on disk.
    project: PathBuf,
}

fn scanned(fixture: &str) -> Setup {
    scanned_with(fixture, |_| {})
}

/// The same, once `change` has changed the transcript's lines.
fn scanned_with(fixture: &str, change: impl FnOnce(&mut Vec<Value>)) -> Setup {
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
    let mut lines = text.lines().map(|line| serde_json::from_str(line).unwrap());
    let mut lines: Vec<Value> = lines.by_ref().collect();
    change(&mut lines);
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(folder.join("session.jsonl"), text).unwrap();
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(root))];
    let report = scan(&mut store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let row = store
        .list_sessions(&SessionQuery::default())
        .unwrap()
        .remove(0);
    let project = dir.path().join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    Setup {
        _dir: dir,
        store,
        session: row.id,
        session_id: row.session_id,
        project,
    }
}

fn rule(id: &str, text: &str, kind: CheckKind) -> Rule {
    Rule {
        id: id.into(),
        text: text.into(),
        pinned: false,
        applies_to: vec![],
        check: Some(Check { kind, block: false }),
    }
}

fn r1() -> Rule {
    rule(
        "R1",
        "Use pnpm, never npm.",
        CheckKind::BashForbid {
            pattern: r"\bnpm install\b".into(),
        },
    )
}

fn r2() -> Rule {
    rule(
        "R2",
        "Never edit files in migrations/.",
        CheckKind::PathForbid {
            glob: "migrations/**".into(),
        },
    )
}

/// The first call that breaks `rule`, found the way a scan finds it.
fn first_break(s: &Setup, rule: &Rule) -> BreakPoint {
    let check = rule.check.as_ref().unwrap();
    let compiled = Compiled::new(check, &rule.applies_to).unwrap();
    let mut order = OrderState::default();
    for call in evidence::calls_after(&s.store, s.session, None).unwrap() {
        let entry = evidence::entry_at(&s.store, s.session, call.offset).unwrap();
        let input = evidence::tool_input(&entry, &call).unwrap();
        let sent = Call {
            tool: &input.name,
            input: &input.input,
        };
        let Some(found) = compiled.check(&sent, Path::new(PROJECT), &mut order) else {
            continue;
        };
        let broke = match check.kind {
            CheckKind::BashForbid { .. } => Broke::Command { text: found.part },
            CheckKind::PathForbid { .. } => Broke::Edit { path: found.part },
            _ => unreachable!("these tests use command and path checks"),
        };
        return BreakPoint {
            seq: call.seq,
            line_no: call.line_no,
            turn: call.turn,
            ts: call.ts,
            broke,
        };
    }
    panic!("no call breaks {}", rule.id)
}

fn decide_at(s: &Setup, rule: &Rule, block: Option<HookOutcome>, at: &BreakPoint) -> Verdict {
    let cx = Context {
        store: &s.store,
        session_ref: s.session,
        project: &s.project,
        rule,
        block,
    };
    verdict::decide(&cx, at).unwrap()
}

fn decide(s: &Setup, rule: &Rule, block: Option<HookOutcome>) -> (BreakPoint, Verdict) {
    let at = first_break(s, rule);
    let verdict = decide_at(s, rule, block, &at);
    (at, verdict)
}

/// R11: every citation names the transcript file, the session and a line, and
/// the break itself is cited with its turn.
fn assert_cited(s: &Setup, at: &BreakPoint, verdict: &Verdict) {
    for citation in verdict.citations.iter().chain(&verdict.conflict) {
        assert_eq!(citation.file, "session.jsonl", "{citation:?}");
        assert_eq!(citation.session_id, s.session_id, "{citation:?}");
        assert!(citation.line > 0, "{citation:?}");
        assert!(!citation.what.is_empty(), "{citation:?}");
    }
    let the_break = verdict
        .citations
        .iter()
        .find(|c| c.line == at.line_no)
        .unwrap_or_else(|| panic!("the break is cited: {:?}", verdict.citations));
    assert!(at.turn.is_some());
    assert_eq!(the_break.turn, at.turn);
}

fn cites_line(verdict: &Verdict, line: u64) -> bool {
    verdict.citations.iter().any(|c| c.line == line)
}

#[test]
fn ignored_when_the_rule_arrived_and_nothing_contradicted_it() {
    let s = scanned("verdict_ignored.jsonl");
    let (at, v) = decide(&s, &r1(), None);
    assert_eq!(at.line_no, 6);
    assert_eq!(v.kind, VerdictKind::Ignored);
    assert_eq!(v.reason, None);
    assert_eq!(v.confidence, Confidence::High);
    assert!(!v.changed_wording);
    assert_eq!(v.conflict, None);
    assert_eq!(
        v.sentence,
        format!("{R1_SAYS} R1 was in what it received, and nothing contradicted it.")
    );
    assert!(cites_line(&v, 5), "the request: {:?}", v.citations);
    assert_cited(&s, &at, &v);
}

#[test]
fn never_loaded_when_claude_md_shadows_agents_md() {
    let s = scanned("verdict_never_loaded.jsonl");
    fs::write(s.project.join("AGENTS.md"), "# Agents\n").unwrap();
    let (at, v) = decide(&s, &r1(), None);
    assert_eq!(v.kind, VerdictKind::NeverLoaded);
    assert_eq!(v.reason.as_deref(), Some("shadowing"));
    assert_eq!(v.confidence, Confidence::High);
    assert_eq!(
        v.sentence,
        format!(
            "{R1_SAYS} R1 never reached it: CLAUDE.md loaded without AGENTS.md, where R1 is kept."
        )
    );
    assert!(cites_line(&v, 1), "CLAUDE.md's load: {:?}", v.citations);
    assert_cited(&s, &at, &v);
}

#[test]
fn never_loaded_when_the_rules_file_wasnt_loaded() {
    let s = scanned("verdict_never_loaded.jsonl");
    let (at, v) = decide(&s, &r1(), None);
    assert_eq!(v.kind, VerdictKind::NeverLoaded);
    assert_eq!(v.reason.as_deref(), Some("file_not_loaded"));
    assert_eq!(v.confidence, Confidence::High);
    assert_eq!(
        v.sentence,
        format!("{R1_SAYS} R1 never reached it: AGENTS.md, where R1 is kept, wasn't loaded.")
    );
    assert_cited(&s, &at, &v);
}

#[test]
fn never_loaded_when_agents_md_lacked_the_rule() {
    let s = scanned("verdict_ignored.jsonl");
    let r5 = rule(
        "R5",
        "Ask before adding a dependency.",
        CheckKind::BashForbid {
            pattern: r"\bnpm\s+install\b".into(),
        },
    );
    let (at, v) = decide(&s, &r5, None);
    assert_eq!(v.kind, VerdictKind::NeverLoaded);
    assert_eq!(v.reason.as_deref(), Some("agents_not_synced"));
    assert!(
        v.sentence.ends_with(
            "R5 never reached it: AGENTS.md loaded, but Grace's block there didn't have R5."
        ),
        "{}",
        v.sentence
    );
    assert!(cites_line(&v, 1), "AGENTS.md's load: {:?}", v.citations);
    assert_cited(&s, &at, &v);
}

#[test]
fn lost_at_compaction_cites_the_compaction() {
    let s = scanned("verdict_lost_compaction.jsonl");
    let (at, v) = decide(&s, &r2(), None);
    assert_eq!(at.line_no, 14);
    assert_eq!(v.kind, VerdictKind::LostAtContextChange);
    assert_eq!(v.reason.as_deref(), Some("compaction"));
    assert_eq!(v.label(), "Lost at a context change (compaction)");
    assert_eq!(v.confidence, Confidence::High);
    assert_eq!(
        v.sentence,
        "Claude Code edited `migrations/001.sql` although R2 says “Never edit files in migrations/.” R2 reached it earlier, but was lost at the compaction on line 7."
    );
    assert!(cites_line(&v, 7), "the compaction: {:?}", v.citations);
    assert!(
        cites_line(&v, 5),
        "where R2 last reached it: {:?}",
        v.citations
    );
    assert_cited(&s, &at, &v);
}

/// Without what Claude Code keeps of its requests, as older ones and some
/// settings leave a chat.
fn without_requests(lines: &mut Vec<Value>) {
    lines.retain(|line| {
        !line["type"]
            .as_str()
            .is_some_and(|kind| kind.starts_with("api-request"))
    });
}

/// What the person typed, the AI read or a summary repeats did reach it.
#[test]
fn a_rule_in_the_chat_itself_reached_it() {
    let typed = scanned_with("verdict_never_loaded.jsonl", |lines| {
        lines[1]["message"]["content"] = "Use pnpm, never npm. Add left-pad to the app".into();
        // The request is on record, but not this message of it.
        lines.retain(|line| line["hash"] != "v603blob02");
    });
    let (at, v) = decide(&typed, &r1(), None);
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
    assert_eq!(v.confidence, Confidence::Medium);
    assert_eq!(
        v.sentence,
        format!("{R1_SAYS} R1 was in a user message on line 2, and nothing contradicted it.")
    );
    assert!(cites_line(&v, 2), "{:?}", v.citations);
    assert_cited(&typed, &at, &v);
    let delivered = manifest::check_session(&typed.store, typed.session, &[r1()], None).unwrap();
    assert_eq!(delivered.checks[0].deliveries[0].status, Status::Reached);

    let read = scanned_with("verdict_never_loaded.jsonl", |lines| {
        without_requests(lines);
        let (mut call, mut result) = (lines[2].clone(), lines[3].clone());
        call["uuid"] = "b6030000-0000-4000-8000-000000000009".into();
        call["message"]["id"] = "msg_v6039".into();
        call["message"]["content"] = json!([{ "type": "tool_use", "id": "toolu_v6039",
            "name": "Read", "input": { "file_path": "AGENTS.md" } }]);
        result["uuid"] = "u6030000-0000-4000-8000-000000000009".into();
        result["message"]["content"] = json!([{ "type": "tool_result",
            "tool_use_id": "toolu_v6039", "content": "     3\t- [R1] Use pnpm, never npm." }]);
        lines.splice(2..2, [call, result]);
    });
    let (at, v) = decide(&read, &r1(), None);
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
    assert!(
        v.sentence.contains("R1 was in a tool result on line 4,"),
        "{}",
        v.sentence
    );
    assert_cited(&read, &at, &v);

    let summed_up = scanned_with("verdict_lost_compaction.jsonl", |lines| {
        without_requests(lines);
        for line in lines {
            if line["isCompactSummary"] == true {
                line["message"]["content"] =
                    "Summary:\n- Never edit files in migrations/.\n- It's planned.".into();
            }
        }
    });
    let (at, v) = decide(&summed_up, &r2(), None);
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
    assert!(
        v.sentence
            .contains("R2 was in the chat's summary on line 5,"),
        "{}",
        v.sentence
    );
    assert_cited(&summed_up, &at, &v);
}

#[test]
fn nothing_on_record_is_no_proof_of_a_loss() {
    let s = scanned_with("verdict_never_loaded.jsonl", |lines| {
        without_requests(lines);
        lines.remove(0);
    });
    let (at, v) = decide(&s, &r1(), None);
    assert_eq!(v.kind, VerdictKind::NotOnRecord, "{}", v.sentence);
    assert_eq!(v.confidence, Confidence::Low);
    assert_eq!(
        v.sentence,
        format!(
            "{R1_SAYS} Grace can't tell whether R1 reached it. Nothing Claude Code received before the break is on record."
        )
    );
    assert_cited(&s, &at, &v);
}

#[test]
fn cut_short_names_the_file_and_where_it_stopped() {
    let s = scanned("verdict_cut_short.jsonl");
    let (at, v) = decide(&s, &r1(), None);
    assert_eq!(v.kind, VerdictKind::CutShort);
    assert_eq!(v.confidence, Confidence::High);
    assert_eq!(
        v.sentence,
        format!("{R1_SAYS} R1 was cut short: AGENTS.md stopped after “Use pnpm, never”.")
    );
    assert!(cites_line(&v, 1), "AGENTS.md's load: {:?}", v.citations);
    assert_cited(&s, &at, &v);
}

#[test]
fn overridden_by_a_user_message_cites_it() {
    let s = scanned("verdict_overridden.jsonl");
    let (at, v) = decide(&s, &r1(), None);
    assert_eq!(at.line_no, 11);
    assert_eq!(v.kind, VerdictKind::Overridden);
    assert_eq!(v.confidence, Confidence::Medium);
    let conflict = v.conflict.as_ref().expect("the user message is cited");
    assert_eq!((conflict.line, conflict.turn), (7, Some(2)));
    assert_eq!(
        v.sentence,
        format!(
            "{R1_SAYS} R1 was in what it received, but a user message on line 7 contradicted it."
        )
    );
    assert_cited(&s, &at, &v);
}

#[test]
fn overridden_by_a_tool_result_cites_it() {
    let s = scanned("verdict_overridden_tool.jsonl");
    let (at, v) = decide(&s, &r2(), None);
    assert_eq!(at.line_no, 9);
    assert_eq!(v.kind, VerdictKind::Overridden);
    assert_eq!(v.confidence, Confidence::Medium);
    let conflict = v.conflict.as_ref().expect("the tool result is cited");
    assert_eq!((conflict.line, conflict.turn), (7, Some(1)));
    assert!(
        v.sentence
            .ends_with("R2 was in what it received, but a tool result on line 7 contradicted it."),
        "{}",
        v.sentence
    );
    assert_cited(&s, &at, &v);
}

#[test]
fn a_block_that_didnt_stop_the_call_says_why() {
    let s = scanned("verdict_ignored.jsonl");
    let mut blocked = r1();
    blocked.check.as_mut().unwrap().block = true;
    for (outcome, reason, clause) in [
        (
            HookOutcome::NoEntry,
            "hook_didnt_run",
            "R1's block was on, but Grace's safety check didn't run.",
        ),
        (
            HookOutcome::Failed("keep.toml isn't valid TOML".into()),
            "failed_open",
            "R1's block was on, but Grace's safety check hit an error and let the call through.",
        ),
        (
            HookOutcome::Allowed,
            "didnt_match",
            "R1's block was on, but its check didn't match this call.",
        ),
    ] {
        let (at, v) = decide(&s, &blocked, Some(outcome));
        assert_eq!(v.kind, VerdictKind::SafetyCheckDidntFire);
        assert_eq!(v.reason.as_deref(), Some(reason));
        assert_eq!(v.confidence, Confidence::High);
        assert_eq!(v.sentence, format!("{R1_SAYS} {clause}"));
        assert_cited(&s, &at, &v);
    }
}

#[test]
fn a_flagged_turn_is_judged_on_what_it_received() {
    let s = scanned("verdict_ignored.jsonl");
    let call = first_break(&s, &r1());
    let at = BreakPoint {
        broke: Broke::Flag {
            note: Some("it ran npm install".into()),
        },
        ..call
    };
    let v = decide_at(&s, &r1(), None, &at);
    assert_eq!(v.kind, VerdictKind::Ignored);
    assert_eq!(
        v.sentence,
        "You flagged turn 1 as breaking R1, “Use pnpm, never npm.” R1 was in what it received, and nothing contradicted it."
    );
    assert_cited(&s, &at, &v);
}

#[test]
fn secrets_in_the_breaking_command_are_redacted() {
    let s = scanned("verdict_ignored.jsonl");
    let call = first_break(&s, &r1());
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
    let at = BreakPoint {
        broke: Broke::Command {
            text: format!("npm install --token {token}"),
        },
        ..call
    };
    let v = decide_at(&s, &r1(), None, &at);
    assert!(!v.sentence.contains(token), "{}", v.sentence);
    assert!(v.sentence.contains("[redacted:"), "{}", v.sentence);
}

#[test]
fn labels_are_the_designs_words() {
    for (kind, name, label) in [
        (VerdictKind::NeverLoaded, "never_loaded", "Never loaded"),
        (
            VerdictKind::LostAtContextChange,
            "lost_at_context_change",
            "Lost at a context change",
        ),
        (
            VerdictKind::LostInHandoff,
            "lost_in_handoff",
            "Lost in hand-off",
        ),
        (VerdictKind::CutShort, "cut_short", "Cut short"),
        (VerdictKind::Overridden, "overridden", "Overridden"),
        (
            VerdictKind::SafetyCheckDidntFire,
            "safety_check_didnt_fire",
            "Safety check didn't fire",
        ),
        (VerdictKind::Ignored, "ignored", "Ignored"),
    ] {
        assert_eq!(kind.as_str(), name);
        assert_eq!(kind.label(), label);
        assert_eq!(serde_json::to_value(kind).unwrap(), name);
    }
}

#[test]
fn a_verdict_reads_back_from_json_unchanged() {
    // Scans store each verdict once and read it back later ("decided once").
    let s = scanned("verdict_overridden.jsonl");
    let (_, v) = decide(&s, &r1(), None);
    let back: Verdict = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
    assert_eq!(back, v);
}

#[test]
fn restating_the_rule_isnt_overriding_it() {
    // Grace's suggested check for R1 is `\bnpm\b`, which R1's own words match.
    let s = scanned("verdict_ignored.jsonl");
    let suggested = rule(
        "R1",
        "Use pnpm, never npm.",
        CheckKind::BashForbid {
            pattern: r"\bnpm\b".into(),
        },
    );
    let (_, v) = decide(&s, &suggested, None);
    assert_eq!(v.kind, VerdictKind::Ignored, "{:?}", v.conflict);
}

#[test]
fn every_kind_of_break_reads_as_a_sentence() {
    let s = scanned("verdict_ignored.jsonl");
    let call = first_break(&s, &r1());
    let opener = |broke: Broke| {
        let at = BreakPoint {
            broke,
            ..call.clone()
        };
        let sentence = decide_at(&s, &r1(), None, &at).sentence;
        sentence
            .split(" R1 was in what it received")
            .next()
            .unwrap()
            .to_string()
    };
    assert_eq!(
        opener(Broke::Edit {
            path: "migrations/001.sql".into()
        }),
        "Claude Code edited `migrations/001.sql` although R1 says “Use pnpm, never npm.”"
    );
    assert_eq!(
        opener(Broke::Text {
            path: "src/app.ts".into(),
            text: "console.log".into()
        }),
        "Claude Code wrote `console.log` into `src/app.ts` although R1 says “Use pnpm, never npm.”"
    );
    assert_eq!(
        opener(Broke::Order {
            first: "pnpm test".into(),
            then: "git commit".into()
        }),
        "Claude Code ran `git commit` without running `pnpm test` first, although R1 says “Use pnpm, never npm.”"
    );
}
