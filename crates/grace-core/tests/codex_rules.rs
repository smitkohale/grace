//! Did the rules reach Codex, and why did one break (spec §8.2 and §8.3)?
//! Made-up "Maple & Moss" chats about a real temp project, in a Codex folder of
//! their own.

mod chat;

use chat::{
    Line, compacted, edited, given, model, program, program_said, prompt, ran, replaced, runs,
    said, wrapped, you,
};
use grace_core::adapters::{Adapter, Codex};
use grace_core::checks::{Check as RuleCheck, CheckKind};
use grace_core::codex_settings::{self, CodexHooks};
use grace_core::connect;
use grace_core::fixes::{self, AppliedFix, FixChoice, FixKind, FixPlan};
use grace_core::hooklog::{self, Decision, Entry};
use grace_core::hooks::Hooks;
use grace_core::incidents::{self, IncidentDetail};
use grace_core::keep::{self, Keep, Rule};
use grace_core::live;
use grace_core::manifest::{self, Check, Manifest, Status};
use grace_core::regression::{self, Outcome};
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use grace_core::timefmt::{now_rfc3339, parse_rfc3339_ms};
use grace_core::verdict::{Citation, Confidence, Verdict, VerdictKind};
use grace_core::{Redactor, ToolId, changes};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const R1: &str = "Use pnpm, never npm.";
const R2: &str = "Never edit files in migrations/.";
const R1_SAYS: &str = "Codex ran `npm install` although R1 says “Use pnpm, never npm.”";
/// How a program's answer starts once all of it ran.
const DONE: &str = "Script completed\nWall time 1 seconds\nOutput:\n";

struct Setup {
    dir: tempfile::TempDir,
    store: Store,
}

/// Chat `n`'s id.
fn id(n: u8) -> String {
    format!("01a2c000-0000-7000-8000-0000000000{n:02}")
}

fn rule(id: &str, text: &str) -> Rule {
    Rule {
        id: id.into(),
        text: text.into(),
        pinned: true,
        applies_to: vec![],
        check: None,
    }
}

/// An AGENTS.md with these of the rules.
fn with(rules: &[&str]) -> String {
    let mut text = "# Maple & Moss\n".to_string();
    for id in rules {
        let rule = if *id == "R1" { R1 } else { R2 };
        text += &format!("\n- [{id}] {rule}");
    }
    text
}

/// The person asks something: what the model gets, and Codex's record of it.
fn asks(words: &str) -> [Line; 2] {
    [you(words), prompt(words)]
}

/// The AI runs `npm install`: its program, the command's record, the output,
/// and what it says then.
fn installs() -> [Line; 4] {
    [
        runs("call-9", "npm install"),
        ran("exec-9", &["bash", "-lc", "npm install"], 0),
        program_said("call-9", &format!("{DONE}added 1 package")),
        said("assistant", "Installed."),
    ]
}

/// The first line of a chat that goes on from chat `n`, whose file was `bytes`
/// long at the time.
fn forked(n: u8, bytes: usize) -> Value {
    json!({
        "forked_from_id": id(n),
        "history_base": {
            "thread_id": id(n), "end_ordinal_exclusive": 99, "end_byte_offset": bytes,
        },
    })
}

/// A change in one line: its kind and line, the first answer after it, and
/// what became of each rule.
fn told(check: &Check) -> String {
    let Some(answer) = check.request_line else {
        return format!("{} {}, no answer", check.kind, check.line_no);
    };
    let rules = check.deliveries.iter();
    let rules: Vec<String> = rules
        .map(|rule| format!("{} {}", rule.rule_id, rule.status.as_str()))
        .collect();
    let (kind, line) = (&check.kind, check.line_no);
    format!("{kind} {line}, answer {answer}: {}", rules.join(", "))
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("grace.db")).unwrap();
        let s = Setup { dir, store };
        fs::create_dir_all(s.project()).unwrap();
        fs::create_dir_all(s.file(1).parent().unwrap()).unwrap();
        fs::write(s.dir.path().join("grace-cli"), "#!/no/such/program\n").unwrap();
        s
    }

    fn project(&self) -> PathBuf {
        self.dir.path().join("Projects").join("Maple & Moss")
    }

    fn grace_home(&self) -> PathBuf {
        self.dir.path().join("grace home")
    }

    /// Codex's own folder.
    fn codex(&self) -> PathBuf {
        self.dir.path().join("codex")
    }

    fn hooks(&self) -> Hooks {
        Hooks {
            grace_home: self.grace_home(),
            cli: Some(self.dir.path().join("grace-cli")),
            ais: vec![ToolId::Codex],
            codex_home: self.codex(),
        }
    }

    fn file(&self, n: u8) -> PathBuf {
        let name = format!("rollout-2026-12-29T10-00-00-{}.jsonl", id(n));
        self.codex().join("sessions/2026/12/29").join(name)
    }

    /// Writes a file of the project.
    fn write(&self, name: &str, text: &str) {
        fs::write(self.project().join(name), text).unwrap();
    }

    /// Writes chat `n`, and says how long its file is.
    fn chat(&self, n: u8, mut fields: Value, lines: &[Line]) -> usize {
        fields["id"] = id(n).into();
        let folder = self.project().display().to_string();
        let text = chat::text(&folder, &fields, lines);
        fs::write(self.file(n), &text).unwrap();
        text.len()
    }

    /// AGENTS.md, as Codex gives it to its model.
    fn agents(&self, text: &str) -> Line {
        let folder = self.project().display().to_string();
        given(
            "user",
            &[("agents_md.instructions", &wrapped(&folder, text))],
        )
    }

    /// Lines 2 to 5 of a chat: AGENTS.md with these rules, a prompt (twice),
    /// and an answer.
    fn begun(&self, rules: &[&str]) -> Vec<Line> {
        let mut lines = vec![self.agents(&with(rules))];
        lines.extend(asks("Add a price to every item."));
        lines.push(said("assistant", "Every item has a price."));
        lines
    }

    fn scan(&mut self) {
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(Codex::new(self.codex()))];
        let report = scan(
            &mut self.store,
            &adapters,
            &Redactor::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    fn session(&self, n: u8) -> i64 {
        let all = self.store.list_sessions(&SessionQuery::default()).unwrap();
        all.iter().find(|row| row.session_id == id(n)).unwrap().id
    }

    /// Chat `n` checked against R1 and R2, with the results saved.
    fn checked(&self, n: u8) -> Manifest {
        let rules = [rule("R1", R1), rule("R2", R2)];
        let session = self.session(n);
        let found =
            manifest::check_session(&self.store, session, &rules, Some(&self.project())).unwrap();
        manifest::save(&self.store, &found).unwrap();
        found
    }

    /// Reads the chats, and checks chat `n`.
    fn check(&mut self, n: u8) -> Vec<String> {
        self.scan();
        self.checked(n).checks.iter().map(told).collect()
    }

    /// Writes `keep.toml` with these rules, watched since before the chats.
    /// Then reads the chats and judges them: every problem, newest first.
    fn judge(&mut self, rules: &[(&str, &str, CheckKind)], block: bool) -> Vec<IncidentDetail> {
        let mut keep = Keep::create(&self.project(), "Maple & Moss");
        for (id, text, kind) in rules {
            let kind = kind.clone();
            keep.add_rule_with_id(id, text, false).unwrap();
            keep.set_check(id, Some(&RuleCheck { kind, block }))
                .unwrap();
        }
        keep.save().unwrap();
        self.scan();
        let project = self.store.list_projects().unwrap().remove(0).path;
        let since = parse_rfc3339_ms("2026-11-01T00:00:00Z").unwrap();
        incidents::record_checks(&self.store, &project, &keep.rules().unwrap(), since).unwrap();
        self.problems()
    }

    fn problems(&mut self) -> Vec<IncidentDetail> {
        let home = self.grace_home();
        let found = incidents::find_breaks(&mut self.store, &home).unwrap();
        assert!(found.errors.is_empty(), "{:?}", found.errors);
        let rows = incidents::list(&self.store, None).unwrap();
        rows.iter()
            .map(|row| incidents::detail(&self.store, row.id).unwrap().unwrap())
            .collect()
    }

    /// Why R1 broke in chat 1, made of these lines.
    fn why(&mut self, lines: &[Line]) -> Verdict {
        self.chat(1, json!({}), lines);
        self.why_r1()
    }

    /// Why R1 broke in the only chat where it did.
    fn why_r1(&mut self) -> Verdict {
        let found = self.judge(&[("R1", R1, npm())], false);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].breaks.len(), 1, "{found:?}");
        found[0].breaks[0].verdict.clone()
    }
}

fn npm() -> CheckKind {
    CheckKind::BashForbid {
        pattern: r"\bnpm install\b".into(),
    }
}

fn migrations() -> CheckKind {
    CheckKind::PathForbid {
        glob: "migrations/**".into(),
    }
}

/// The verdict's sentence after what happened and what R1 says.
fn clause(verdict: &Verdict) -> &str {
    let rest = verdict.sentence.strip_prefix(R1_SAYS);
    rest.unwrap_or_else(|| panic!("{}", verdict.sentence))
        .trim_start()
}

/// The lines a verdict cites, each with what it shows.
fn cited(verdict: &Verdict) -> Vec<(u64, &str)> {
    let citations = verdict.citations.iter();
    citations.map(|one| (one.line, one.what.as_str())).collect()
}

// Did the rules arrive?

#[test]
fn rules_arrive_when_a_chat_starts() {
    let mut s = Setup::new();
    s.chat(1, json!({}), &s.begun(&["R1", "R2"]));
    assert_eq!(
        s.check(1),
        ["session_start 2, answer 5: R1 reached, R2 reached"]
    );
    let check = &s.checked(1).checks[0];
    assert_eq!(check.files_loaded, ["AGENTS.md"]);
    assert_eq!(check.missing, None);

    // Before the model says anything, there's nothing to check.
    s.chat(2, json!({}), &s.begun(&["R1", "R2"])[..3]);
    assert_eq!(s.check(2), ["session_start 2, no answer"]);
}

/// Codex reads AGENTS.md once, when a chat starts. A rule taken out before
/// that, or put in after it, isn't in the chat.
#[test]
fn what_agents_md_held_at_the_start_counts() {
    let mut s = Setup::new();
    s.chat(1, json!({}), &s.begun(&["R1"]));
    s.write("AGENTS.md", &with(&["R1", "R2"]));
    assert_eq!(
        s.check(1),
        ["session_start 2, answer 5: R1 reached, R2 lost"]
    );
}

#[test]
fn a_compaction_leaves_only_what_it_kept() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1", "R2"]);
    lines.push(compacted(&[s.agents(&with(&["R1"]))]));
    lines.push(said("assistant", "Where were we?"));
    s.chat(1, json!({}), &lines);
    assert_eq!(
        s.check(1),
        [
            "session_start 2, answer 5: R1 reached, R2 reached",
            "compaction 6, answer 7: R1 reached, R2 lost",
        ]
    );
    let check = &s.checked(1).checks[1];
    assert_eq!(check.files_loaded, ["AGENTS.md"]);
    let lost: Vec<_> = s.checked(1).pinned_lost().into_iter().cloned().collect();
    assert_eq!(lost.len(), 1);
    assert_eq!((lost[0].rule_id.as_str(), lost[0].line_no), ("R2", 7));
}

/// Grace's hook sends the pinned rules again, as context that Codex adds.
#[test]
fn a_rule_that_grace_sends_after_a_compaction_is_back() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1", "R2"]);
    lines.push(compacted(&[s.agents(&with(&["R1"]))]));
    let again = keep::render_block(&[rule("R2", R2)], &[]);
    let context = given("developer", &[("hooks.additional_context", again.as_str())]);
    lines.push(context);
    lines.push(said("assistant", "Where were we?"));
    s.chat(1, json!({}), &lines);
    assert_eq!(
        s.check(1)[1],
        "compaction 6, answer 8: R1 reached, R2 reached"
    );
}

/// Older versions don't write down what they kept. A rule that isn't seen
/// again may well have been there.
#[test]
fn a_compaction_can_leave_no_record_of_what_it_kept() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1", "R2"]);
    lines.push(("compacted", json!({ "message": "The prices are done." })));
    lines.extend(asks("Remember: use pnpm, never npm."));
    lines.push(said("assistant", "Will do."));
    s.chat(1, json!({}), &lines);
    assert_eq!(
        s.check(1)[1],
        "compaction 6, answer 9: R1 reached, R2 not_on_record"
    );
    let found = s.checked(1);
    assert_eq!(
        found.checks[1].missing.as_deref(),
        Some("Codex didn't write down what it kept when it compacted this chat.")
    );
    assert!(
        found.pinned_lost().is_empty(),
        "nobody knows that it's lost"
    );
}

#[test]
fn a_changed_agents_md_is_checked_again() {
    let mut s = Setup::new();
    let start = "session_start 2, answer 5: R1 reached, R2 reached";
    let after = |s: &mut Setup, change: Line| {
        let mut lines = s.begun(&["R1", "R2"]);
        lines.push(change);
        lines.extend(asks("And the cakes?"));
        lines.push(said("assistant", "Those too."));
        s.chat(1, json!({}), &lines);
        s.check(1)
    };

    let change = s.agents(&replaced(&with(&["R1"])));
    assert_eq!(
        after(&mut s, change),
        [
            start,
            "instructions_changed 6, answer 9: R1 reached, R2 lost"
        ]
    );
    let change = given("user", &[("agents_md.instructions", chat::REMOVED)]);
    assert_eq!(
        after(&mut s, change),
        [start, "instructions_changed 6, answer 9: R1 lost, R2 lost"]
    );
    let change = s.agents(&with(&["R1", "R2"]));
    assert_eq!(after(&mut s, change), [start]);
}

/// Another model gets the whole chat so far. The first one's own words don't
/// count as a rule that arrived.
#[test]
fn a_new_model_gets_what_was_there() {
    let mut s = Setup::new();
    let mut lines = vec![model("gpt-6-luna"), s.agents(&with(&["R1"]))];
    lines.extend(asks("Add a price to every item."));
    lines.push(said("assistant", R2));
    lines.push(model("gpt-6-terra"));
    lines.push(said("assistant", "Every item has a price."));
    s.chat(1, json!({}), &lines);
    assert_eq!(
        s.check(1),
        [
            "session_start 3, answer 6: R1 reached, R2 lost",
            "model_switch 7, answer 8: R1 reached, R2 lost",
        ]
    );
}

/// A fork's file starts where it left the first chat. What came before is in
/// the first chat's file, up to that point.
#[test]
fn a_fork_has_what_the_first_chat_was_given() {
    let mut s = Setup::new();
    let mut first = s.begun(&["R1"]);
    let bytes = s.chat(1, json!({}), &first);
    first.push(s.agents(&replaced(&with(&["R1", "R2"]))));
    first.push(said("assistant", "Both rules now."));
    s.chat(1, json!({}), &first);

    let mut second = asks("What about tea?").to_vec();
    second.push(said("assistant", "Rs 40."));
    let bytes = s.chat(2, forked(1, bytes), &second);
    assert_eq!(
        s.check(2),
        [
            "session_start 1, no answer",
            "resume 1, answer 4: R1 reached, R2 lost",
        ]
    );
    s.chat(3, forked(2, bytes), &second);
    assert_eq!(s.check(3)[1], "resume 1, answer 4: R1 reached, R2 lost");
}

/// Going back in a chat makes a new file, which goes on from the kept part of
/// the first. What came after that part is gone.
#[test]
fn a_chat_that_went_back_has_what_it_kept() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1"]);
    let bytes = s.chat(1, json!({}), &lines);
    lines.push(prompt("Remember: never edit files in migrations/."));
    s.chat(1, json!({}), &lines);
    let mut fields = forked(1, bytes);
    fields["forked_from_id"] = Value::Null;
    let mut rest = asks("What about tea?").to_vec();
    rest.push(said("assistant", "Rs 40."));
    s.chat(2, fields.clone(), &rest);
    // Codex keeps the chat's own id in the file.
    let text = fs::read_to_string(s.file(2)).unwrap();
    fs::write(s.file(2), text.replacen(&id(2), &id(1), 1)).unwrap();
    assert_eq!(s.check(2)[1], "resume 1, answer 4: R1 reached, R2 lost");
}

/// Older versions copy the first chat's lines into the fork.
#[test]
fn an_older_fork_repeats_what_it_continues() {
    let mut s = Setup::new();
    let mut lines = vec![("session_meta", json!({ "id": id(1), "cwd": "/elsewhere" }))];
    lines.extend(s.begun(&["R1"]));
    let fields = json!({ "forked_from_id": id(1), "history_mode": "legacy" });
    s.chat(2, fields, &lines);
    assert_eq!(s.check(2)[1], "resume 1, answer 6: R1 reached, R2 lost");
}

#[test]
fn a_fork_of_a_chat_that_is_gone_cant_be_checked() {
    let mut s = Setup::new();
    let first = s.begun(&["R1", "R2"]);
    let bytes = s.chat(1, json!({}), &first);
    fs::remove_file(s.file(1)).unwrap();
    let mut second = asks("Remember: use pnpm, never npm.").to_vec();
    second.push(said("assistant", "Will do."));
    s.chat(2, forked(1, bytes), &second);
    assert_eq!(
        s.check(2)[1],
        "resume 1, answer 4: R1 reached, R2 not_on_record"
    );
    assert_eq!(
        s.checked(2).checks[1].missing.as_deref(),
        Some("The chat it continues isn't on this computer.")
    );

    // It's looked at again once the first chat is there.
    s.chat(1, json!({}), &first);
    assert_eq!(s.check(2)[1], "resume 1, answer 4: R1 reached, R2 reached");
    assert_eq!(s.checked(2).checks[1].missing, None);
    // What was found stays found, also without the files.
    fs::remove_file(s.file(1)).unwrap();
    fs::remove_file(s.file(2)).unwrap();
    let again = s.checked(2);
    assert_eq!(
        told(&again.checks[1]),
        "resume 1, answer 4: R1 reached, R2 reached"
    );
}

/// A pinned rule that Codex lost is worth one notification, but one that
/// nobody can check isn't.
#[test]
fn a_lost_pinned_rule_is_an_alert() {
    let mut s = Setup::new();
    let mut keep = Keep::create(&s.project(), "Maple & Moss");
    keep.add_rule_with_id("R1", R1, true).unwrap();
    keep.save().unwrap();
    let mut lines = s.begun(&["R1"]);
    lines.push(s.agents(&replaced(&with(&["R2"]))));
    lines.extend(asks("And the cakes?"));
    lines.push(said("assistant", "Priced."));
    let bytes = s.chat(1, json!({}), &lines);
    s.scan();
    let titles = |s: &Setup| -> Vec<String> {
        let alerts = live::new_alerts(&s.store).unwrap();
        alerts.iter().map(|alert| alert.title()).collect()
    };
    assert_eq!(titles(&s), ["R1 was lost when AGENTS.md changed"]);
    assert_eq!(titles(&s), [""; 0]);

    let mut s = Setup::new();
    keep = Keep::create(&s.project(), "Maple & Moss");
    keep.add_rule_with_id("R1", R1, true).unwrap();
    keep.save().unwrap();
    let mut lines = asks("What about tea?").to_vec();
    lines.push(said("assistant", "Rs 40."));
    s.chat(2, forked(1, bytes), &lines);
    s.scan();
    assert_eq!(titles(&s), [""; 0]);
}

#[test]
fn says_what_keeps_a_rule_out() {
    let mut s = Setup::new();
    s.write("AGENTS.md", &with(&["R1", "R2"]));
    s.write("AGENTS.override.md", &with(&["R2"]));
    s.chat(1, json!({}), &s.begun(&["R2"]));
    s.scan();
    assert_eq!(
        s.checked(1).shadowing.as_deref(),
        Some(
            "Codex loads AGENTS.override.md instead of AGENTS.md, where R1 is kept. Copy R1 into AGENTS.override.md, or delete that file if you don't need it any more. Then start a new chat."
        )
    );
    // From now on, a new chat gets it.
    fs::remove_file(s.project().join("AGENTS.override.md")).unwrap();
    assert_eq!(s.checked(1).shadowing, None);
}

/// Two chats that name each other can't be real, but they mustn't hang Grace.
#[test]
fn chats_that_continue_each_other_end_somewhere() {
    let mut s = Setup::new();
    let mut lines = asks("Go on.").to_vec();
    lines.push(said("assistant", "Done."));
    s.chat(1, forked(2, 400), &lines);
    s.chat(2, forked(1, 400), &lines);
    assert_eq!(
        s.check(1)[1],
        "resume 1, answer 4: R1 not_on_record, R2 not_on_record"
    );
}

// Why did a rule break?

#[test]
fn ignored_when_the_rule_was_there() {
    let mut s = Setup::new();
    let lines = [s.begun(&["R1"]), installs().to_vec()].concat();
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::Ignored);
    assert_eq!(
        clause(&v),
        "R1 was in what it received, and nothing contradicted it."
    );
    assert_eq!(
        cited(&v),
        [(2, "AGENTS.md loaded"), (7, "The command that broke R1")]
    );
    assert_eq!(v.confidence, Confidence::High);
    assert_eq!(
        v.confidence_reasons,
        ["Everything Codex received before the break is on record, up to line 5."]
    );
}

/// A chat where R1 never arrived. `prepare` sets up the project and Codex, and
/// says what Codex loaded as AGENTS.md. Gives the verdict and the fix.
fn never(prepare: impl Fn(&Setup) -> Option<String>) -> (Verdict, FixPlan) {
    let mut s = Setup::new();
    let loaded = prepare(&s);
    let mut lines: Vec<Line> = loaded.iter().map(|text| s.agents(text)).collect();
    lines.extend(asks("Add a price to every item."));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::NeverLoaded, "{}", v.sentence);
    assert_eq!(v.confidence, Confidence::High);
    let id = incidents::list(&s.store, None).unwrap()[0].id;
    let plan = fixes::plan(&s.store, &s.hooks(), id).unwrap();
    (v, plan)
}

/// The files a fix changes, without its report and test.
fn changed(plan: &FixPlan) -> Vec<&str> {
    let files = plan.changes.iter().map(|change| change.file.as_str());
    files.filter(|file| !file.contains("-R")).collect()
}

const FROM_FILES: &str = "Why it wasn't there comes from the project's files as they are now.";

#[test]
fn never_loaded_when_agents_md_didnt_have_it_yet() {
    let (v, plan) = never(|s| {
        s.write("AGENTS.md", &with(&["R2"]));
        // Codex doesn't read it, so the fix leaves it alone.
        s.write("CLAUDE.md", "# Notes\n");
        Some(with(&["R2"]))
    });
    assert_eq!(v.reason.as_deref(), Some("agents_not_synced"));
    assert_eq!(
        clause(&v),
        "R1 never reached it: AGENTS.md loaded, but Grace's block there didn't have R1."
    );
    assert_eq!(
        cited(&v),
        [
            (2, "AGENTS.md loaded without R1"),
            (6, "The command that broke R1")
        ]
    );
    assert_eq!(v.confidence_reasons.len(), 1);
    assert_eq!(plan.kind, FixKind::Connect);
    assert_eq!(changed(&plan), ["AGENTS.md"]);
    assert_eq!(
        plan.summary,
        "Add R1 to Grace's block in AGENTS.md. Codex reads it when a chat starts, so start a new one afterwards."
    );
}

#[test]
fn never_loaded_because_only_claude_md_has_it() {
    let (v, plan) = never(|s| {
        s.write("CLAUDE.md", &with(&["R1"]));
        None
    });
    assert_eq!(v.reason.as_deref(), Some("only_in_claude"));
    assert_eq!(
        clause(&v),
        "R1 never reached it: it's in CLAUDE.md, which Codex doesn't read."
    );
    assert_eq!(v.confidence_reasons[1], FROM_FILES);
    assert_eq!(plan.kind, FixKind::Connect);
    assert_eq!(changed(&plan), ["AGENTS.md"]);
}

/// In a folder with both, Codex loads only AGENTS.override.md, even an empty
/// one.
#[test]
fn never_loaded_because_an_override_hides_it() {
    for (text, loaded) in [("Only tests today.", Some("Only tests today.")), ("", None)] {
        let (v, plan) = never(|s| {
            s.write("AGENTS.md", &with(&["R1"]));
            s.write("AGENTS.override.md", text);
            loaded.map(String::from)
        });
        assert_eq!(v.reason.as_deref(), Some("agents_override"));
        assert_eq!(
            clause(&v),
            "R1 never reached it: Codex loads AGENTS.override.md instead of AGENTS.md, where R1 is kept."
        );
        assert_eq!(v.confidence_reasons[1], FROM_FILES);
        assert_eq!(plan.kind, FixKind::Advice);
        let advice = plan.advice.unwrap();
        assert!(advice.contains("AGENTS.override.md"), "{advice}");
    }
}

#[test]
fn never_loaded_because_agents_md_is_too_long() {
    let long = format!(
        "{}\n\n- [R1] {R1}\n",
        "Baked with maple syrup.\n".repeat(1400)
    );
    let limit = 32 * 1024;
    assert!(long.len() > limit);
    let (v, plan) = never(|s| {
        s.write("AGENTS.md", &long);
        Some(long[..limit].to_string())
    });
    assert_eq!(v.reason.as_deref(), Some("over_limit"));
    assert_eq!(
        clause(&v),
        "R1 never reached it: Codex reads the first 32 KB of AGENTS.md, and R1 comes after that."
    );
    assert_eq!(plan.kind, FixKind::Advice);
    let advice = plan.advice.unwrap();
    assert!(advice.contains("32 KB"), "{advice}");

    // The limit can be another one, and then the file fits.
    let (v, _) = never(|s| {
        s.write("AGENTS.md", &long);
        fs::write(
            s.codex().join("config.toml"),
            "project_doc_max_bytes = 65536\n",
        )
        .unwrap();
        None
    });
    assert_eq!(v.reason.as_deref(), Some("file_not_loaded"));
}

#[test]
fn never_loaded_because_the_folder_isnt_trusted() {
    let (v, plan) = never(|s| {
        s.write("AGENTS.md", &with(&["R1"]));
        let mut folder = s.project().display().to_string();
        if cfg!(windows) {
            // Codex keeps folders in small letters there.
            folder = folder.to_lowercase();
        }
        let config = format!("[projects.'{folder}']\ntrust_level = \"untrusted\"\n");
        fs::write(s.codex().join("config.toml"), config).unwrap();
        None
    });
    assert_eq!(v.reason.as_deref(), Some("not_trusted"));
    assert_eq!(
        clause(&v),
        "R1 never reached it: this folder is marked as not trusted in Codex, so Codex doesn't load AGENTS.md here."
    );
    assert_eq!(plan.kind, FixKind::Advice);
    let advice = plan.advice.unwrap();
    assert!(advice.contains("trust"), "{advice}");
}

/// Nothing loaded, and nothing on this computer says why. The rule may be in
/// AGENTS.md by now, and then a new chat is all it takes.
#[test]
fn never_loaded_for_no_reason_grace_can_see() {
    let (v, plan) = never(|_| None);
    assert_eq!(v.reason.as_deref(), Some("file_not_loaded"));
    assert_eq!(
        clause(&v),
        "R1 never reached it: AGENTS.md, where R1 is kept, wasn't loaded."
    );
    assert_eq!(cited(&v), [(5, "The command that broke R1")]);
    assert_eq!(changed(&plan), ["AGENTS.md"]);
}

#[test]
fn a_rule_that_is_in_agents_md_by_now_needs_a_new_chat() {
    let mut s = Setup::new();
    let lines = [s.begun(&["R2"]), installs().to_vec()].concat();
    s.why(&lines);
    for change in connect::planned(&s.project()).unwrap() {
        fs::write(&change.path, &change.after).unwrap();
    }
    let id = incidents::list(&s.store, None).unwrap()[0].id;
    let plan = fixes::plan(&s.store, &s.hooks(), id).unwrap();
    assert_eq!(plan.kind, FixKind::Advice);
    assert_eq!(
        plan.advice.as_deref(),
        Some(
            "AGENTS.md has R1 now, and Codex reads it when a chat starts. Start a new chat to carry on."
        )
    );
}

#[test]
fn lost_when_agents_md_changed() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1"]);
    lines.push(s.agents(&replaced(&with(&["R2"]))));
    lines.extend(asks("And the cakes?"));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::LostAtContextChange);
    assert_eq!(v.reason.as_deref(), Some("instructions_changed"));
    assert_eq!(v.label(), "Lost at a context change (AGENTS.md change)");
    assert_eq!(
        clause(&v),
        "R1 reached it earlier, but was lost when AGENTS.md changed on line 6."
    );
    assert_eq!(
        cited(&v),
        [
            (2, "Where R1 last reached it"),
            (6, "The change to AGENTS.md"),
            (10, "The command that broke R1"),
        ]
    );
    assert_eq!(v.confidence, Confidence::High);

    let detail = s.problems().remove(0);
    let timeline: Vec<_> = detail
        .timeline
        .iter()
        .map(|item| (item.kind.as_str(), item.line_no, item.delivery))
        .collect();
    assert_eq!(
        timeline,
        [
            ("session_start", 2, Some(Status::Reached)),
            ("instructions_changed", 6, Some(Status::Lost)),
            ("break", 10, None),
        ]
    );
    let plan = fixes::plan(&s.store, &s.hooks(), detail.row.id).unwrap();
    assert_eq!(plan.kind, FixKind::Connect);
    assert_eq!(changed(&plan), ["AGENTS.md"]);
}

/// Both between two answers: the one that dropped the rule is to blame.
#[test]
fn a_model_switch_isnt_blamed_for_a_changed_agents_md() {
    for line in [7, 8] {
        let mut s = Setup::new();
        let mut both = [s.agents(&replaced(&with(&["R2"]))), model("gpt-6-terra")];
        if line == 8 {
            both.reverse();
        }
        let mut lines = vec![model("gpt-6-luna")];
        lines.extend(s.begun(&["R1"]));
        lines.extend(both);
        lines.extend(installs());
        let v = s.why(&lines);
        assert_eq!(v.reason.as_deref(), Some("instructions_changed"));
        assert!(
            cited(&v).contains(&(line, "The change to AGENTS.md")),
            "{:?}",
            v.citations
        );
    }
}

#[test]
fn lost_at_a_compaction() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1"]);
    lines.push(compacted(&[s.agents(&with(&["R2"]))]));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::LostAtContextChange);
    assert_eq!(v.reason.as_deref(), Some("compaction"));
    assert_eq!(
        clause(&v),
        "R1 reached it earlier, but was lost at the compaction on line 6."
    );
    assert_eq!(
        cited(&v),
        [
            (2, "Where R1 last reached it"),
            (6, "The compaction"),
            (8, "The command that broke R1"),
        ]
    );
    assert_eq!(v.confidence, Confidence::High);

    // OpenAI's own models leave a summary that only they can read.
    let summary = json!({ "type": "compaction", "encrypted_content": "gAAAAA" });
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1"]);
    lines.push(compacted(&[
        s.agents(&with(&["R2"])),
        ("response_item", summary),
    ]));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(v.reason.as_deref(), Some("compaction"));
    assert_eq!(v.confidence, Confidence::Medium);
    assert_eq!(
        v.confidence_reasons[1],
        "Codex's own summary of the earlier chat is encrypted, so Grace can't look for R1 in it."
    );
}

#[test]
fn cut_short_where_agents_md_stopped() {
    let mut s = Setup::new();
    let mut lines = vec![s.agents("# Maple & Moss\n\n- [R1] Use pnpm, never")];
    lines.extend(asks("Add a price to every item."));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::CutShort);
    assert_eq!(
        clause(&v),
        "R1 was cut short: AGENTS.md stopped after “Use pnpm, never”."
    );
    assert_eq!(cited(&v)[0], (2, "AGENTS.md, cut short"));
}

fn conflict(verdict: &Verdict) -> (u64, &str, Option<u32>) {
    let found: &Citation = verdict.conflict.as_ref().expect("a contradiction");
    (found.line, found.what.as_str(), found.turn)
}

#[test]
fn overridden_by_a_prompt() {
    let mut s = Setup::new();
    let mut lines = vec![s.agents(&with(&["R1"]))];
    lines.extend(asks("Just run npm install."));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::Overridden);
    assert_eq!(
        clause(&v),
        "R1 was in what it received, but a user message on line 3 contradicted it."
    );
    assert_eq!(
        conflict(&v),
        (3, "The user message that contradicted R1", Some(1))
    );
    assert_eq!(v.confidence, Confidence::Medium);
    assert_eq!(
        v.confidence_reasons,
        [
            "Everything Codex received before the break is on record, up to line 4.",
            "This rests on a pattern: line 3 matches R1's check.",
        ]
    );
}

/// Before 0.174 Codex didn't say what's the person's and what it added.
#[test]
fn overridden_by_a_prompt_in_an_older_chat() {
    let mut s = Setup::new();
    let folder = s.project().display().to_string();
    let around =
        "<environment_context>\n  <note>npm install works here</note>\n</environment_context>";
    let start = |words: &str| {
        let mut lines = vec![
            said("user", &wrapped(&folder, &with(&["R1"]))),
            said("user", around),
            said("user", words),
            prompt(words),
        ];
        lines.extend(installs());
        lines
    };
    let v = s.why(&start("Just run npm install."));
    assert_eq!(conflict(&v).0, 4);

    // What Codex says about the computer isn't the person asking.
    let mut s = Setup::new();
    let v = s.why(&start("Add a price to every item."));
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
}

/// A compaction keeps the person's prompts, or some of them.
#[test]
fn a_prompt_counts_as_long_as_the_model_has_it() {
    let start = |s: &Setup, kept: &[Line]| {
        let mut lines = vec![s.agents(&with(&["R1"]))];
        lines.extend(asks("Just run npm install."));
        lines.push(said("assistant", "Installed."));
        let mut left = vec![s.agents(&with(&["R1"]))];
        left.extend_from_slice(kept);
        lines.push(compacted(&left));
        lines.extend(asks("And the cakes?"));
        lines.extend(installs());
        lines
    };
    let mut s = Setup::new();
    let lines = start(&s, &[you("Just run npm install.")]);
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::Overridden, "{}", v.sentence);
    // Where the person said it, not where it was kept.
    assert_eq!(conflict(&v).0, 3);

    let mut s = Setup::new();
    let lines = start(&s, &[]);
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
    assert_eq!(cited(&v)[0], (6, "AGENTS.md loaded"));
}

#[test]
fn overridden_by_what_a_tool_answered() {
    let mut s = Setup::new();
    let mut lines = vec![s.agents(&with(&["R1"]))];
    lines.extend(asks("Set the project up."));
    lines.extend([
        runs("call-1", "cat README.md"),
        ran("exec-1", &["bash", "-lc", "cat README.md"], 0),
        program_said("call-1", &format!("{DONE}First run npm install.")),
    ]);
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(
        clause(&v),
        "R1 was in what it received, but a tool result on line 7 contradicted it."
    );
    assert_eq!(
        conflict(&v),
        (7, "The tool result that contradicted R1", Some(1))
    );
}

/// Codex tells its model about commands that need a yes, and hooks add notes.
/// Neither asks for what a rule forbids.
#[test]
fn codexs_own_instructions_dont_override_a_rule() {
    let mut s = Setup::new();
    let mut lines = vec![
        given(
            "developer",
            &[
                ("permissions.instructions", "Ask before npm install."),
                ("hooks.additional_context", "Last time: npm install."),
            ],
        ),
        s.agents(&with(&["R1"])),
    ];
    lines.extend(asks("Add a price to every item."));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
}

#[test]
fn overridden_by_agents_md_itself() {
    let mut s = Setup::new();
    let text = format!("{}\n\nSet up with npm install.", with(&["R1"]));
    let mut lines = vec![s.agents(&text)];
    lines.extend(asks("Add a price to every item."));
    lines.extend(installs());
    let v = s.why(&lines);
    assert_eq!(
        clause(&v),
        "R1 was in what it received, but AGENTS.md, loaded on line 2, contradicted it."
    );
    assert_eq!(conflict(&v).1, "AGENTS.md, which contradicted R1");
}

/// A command can run on in the background, and get its record after the
/// model's context has changed.
#[test]
fn a_command_is_judged_by_what_the_model_knew_when_it_asked() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1"]);
    lines.extend([
        runs("call-9", "npm install"),
        program_said("call-9", DONE),
        compacted(&[s.agents(&with(&["R2"]))]),
        said("assistant", "It still runs."),
        ran("exec-9", &["bash", "-lc", "npm install"], 0),
    ]);
    let v = s.why(&lines);
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
    assert_eq!(
        cited(&v),
        [(2, "AGENTS.md loaded"), (10, "The command that broke R1")]
    );
}

#[test]
fn a_fork_cites_the_chat_it_continues() {
    let mut s = Setup::new();
    let mut first = vec![s.agents(&with(&["R1"]))];
    first.extend(asks("Just run npm install, this once."));
    first.push(said("assistant", "Installed."));
    let bytes = s.chat(1, json!({}), &first);
    let mut second = asks("And the cakes?").to_vec();
    second.extend(installs());
    s.chat(2, forked(1, bytes), &second);
    let v = s.why_r1();
    assert_eq!(
        clause(&v),
        "R1 was in what it received, but a user message on line 3 of the chat it continues contradicted it."
    );
    let lines = v.citations.iter();
    let lines: Vec<_> = lines
        .map(|one| (one.session_id.as_str(), one.line, one.what.as_str()))
        .collect();
    let (one, two) = (id(1), id(2));
    assert_eq!(
        lines,
        [
            (&*one, 2, "AGENTS.md loaded"),
            (&*one, 3, "The user message that contradicted R1"),
            (&*two, 5, "The command that broke R1"),
        ]
    );
    let name = s
        .file(1)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(v.citations[0].file, name);
    assert_eq!(v.citations[1].turn, Some(1));
}

/// Both chats have something to say on their line 2.
#[test]
fn the_same_line_of_two_chats_is_two_lines() {
    let mut s = Setup::new();
    let bytes = s.chat(1, json!({}), &s.begun(&["R1"]));
    let mut second = vec![compacted(&[s.agents(&with(&["R2"]))])];
    second.extend(installs());
    s.chat(2, forked(1, bytes), &second);
    let v = s.why_r1();
    assert_eq!(v.reason.as_deref(), Some("compaction"));
    assert_eq!(
        cited(&v),
        [
            (2, "Where R1 last reached it"),
            (2, "The compaction"),
            (4, "The command that broke R1"),
        ]
    );
}

#[test]
fn not_on_record_when_the_first_chat_is_gone() {
    let mut s = Setup::new();
    let mut lines = asks("And the cakes?").to_vec();
    lines.extend(installs());
    s.chat(2, forked(1, 4000), &lines);
    let v = s.why_r1();
    assert_eq!(v.kind, VerdictKind::NotOnRecord);
    assert_eq!(v.label(), "Not on record");
    assert_eq!(
        clause(&v),
        "Grace can't tell whether R1 reached it. The chat it continues isn't on this computer."
    );
    assert_eq!(v.confidence, Confidence::Low);
    assert_eq!(
        v.confidence_reasons,
        ["Part of what Codex received before the break isn't on record."]
    );
    assert_eq!(cited(&v), [(5, "The command that broke R1")]);

    // Adding it to AGENTS.md helps either way.
    let id = incidents::list(&s.store, None).unwrap()[0].id;
    let plan = fixes::plan(&s.store, &s.hooks(), id).unwrap();
    assert_eq!(plan.kind, FixKind::Connect);
    assert_eq!(changed(&plan), ["AGENTS.md"]);
}

#[test]
fn a_flagged_turn_is_judged_by_its_last_answer() {
    let mut s = Setup::new();
    let mut lines = s.begun(&["R1", "R2"]);
    lines.push(s.agents(&replaced(&with(&["R1"]))));
    lines.extend(asks("And the cakes?"));
    lines.push(said("assistant", "Those too."));
    s.chat(1, json!({}), &lines);
    s.judge(&[("R1", R1, npm()), ("R2", R2, migrations())], false);
    let session = s.session(1);
    let mut why = |turn| {
        let id = incidents::flag(&mut s.store, session, turn, "R2", None).unwrap();
        let detail = incidents::detail(&s.store, id).unwrap().unwrap();
        detail.breaks.last().unwrap().verdict.clone()
    };
    let v = why(1);
    assert_eq!(v.kind, VerdictKind::Ignored, "{}", v.sentence);
    assert_eq!(
        v.sentence,
        "You flagged turn 1 as breaking R2, “Never edit files in migrations/.” R2 was in what it received, and nothing contradicted it."
    );
    let v = why(2);
    assert_eq!(v.reason.as_deref(), Some("instructions_changed"));
}

// Which commands and edits break a rule?

#[test]
fn finds_a_break_however_codex_wrote_it() {
    let direct = json!({ "cmd": "npm install" });
    let (older, oldest) = (
        json!({ "cli_version": "0.176.0" }),
        json!({ "cli_version": "0.146.0" }),
    );
    let shapes: [(Value, Vec<Line>, u64); 4] = [
        (json!({}), installs().to_vec(), 7),
        (
            older,
            vec![runs("call-9", "npm install"), program_said("call-9", DONE)],
            6,
        ),
        (
            oldest,
            vec![
                chat::call("call-9", "exec_command", direct),
                chat::called("call-9", json!("Process exited with code 0\nOutput:\nok")),
            ],
            6,
        ),
        (
            json!({ "history_mode": "legacy" }),
            vec![chat::call(
                "call-9",
                "shell",
                json!({ "command": ["bash", "-lc", "npm install"] }),
            )],
            6,
        ),
    ];
    for (fields, lines, line) in shapes {
        let mut s = Setup::new();
        let lines = [s.begun(&["R1"]), lines].concat();
        s.chat(1, fields.clone(), &lines);
        let found = s.judge(&[("R1", R1, npm())], false);
        let breaks: Vec<_> = found[0]
            .breaks
            .iter()
            .map(|one| (one.line_no, one.matched.as_deref(), one.verdict.kind))
            .collect();
        assert_eq!(
            breaks,
            [(line, Some("npm install"), VerdictKind::Ignored)],
            "{fields}"
        );
        // Judged once.
        assert_eq!(s.problems()[0].breaks.len(), 1);
    }
}

#[test]
fn finds_an_edit_that_breaks_a_rule() {
    let mut s = Setup::new();
    let file = |name: &str| s.project().join(name).display().to_string();
    let prices = CheckKind::TextForbid {
        pattern: r"\$\d".into(),
    };
    let patch = "*** Begin Patch\n*** Update File: menu.md\n@@\n-Tea $2\n+Tea Rs 40\n*** End Patch";
    let changes = json!({
        file("menu.md"): { "type": "update", "unified_diff": "@@ -1 +1 @@\n-Tea $2\n+Tea $3\n" },
        file("migrations/001.sql"): { "type": "add", "content": "create table menu;\n" },
    });
    let mut lines = s.begun(&["R1", "R2"]);
    lines.extend([
        // Taking a dollar price away is fine.
        chat::call("call-1", "apply_patch", json!({ "input": patch })),
        chat::called(
            "call-1",
            json!("Success. Updated the following files:\nM menu.md"),
        ),
        program("call-2", "await tools.apply_patch(patch);"),
        edited("exec-2", changes),
        program_said("call-2", DONE),
    ]);
    s.chat(1, json!({}), &lines);
    let mut found = s.judge(
        &[
            ("R2", R2, migrations()),
            ("R3", "Prices are in rupees.", prices),
        ],
        false,
    );
    found.sort_by(|a, b| a.row.rule_id.cmp(&b.row.rule_id));
    let breaks: Vec<_> = found
        .iter()
        .flat_map(|one| &one.breaks)
        .map(|one| (one.line_no, one.matched.as_deref().unwrap()))
        .collect();
    assert_eq!(breaks, [(9, "migrations/001.sql"), (9, "$3")]);
    let sentence = &found[0].breaks[0].verdict.sentence;
    assert!(
        sentence.starts_with("Codex edited `migrations/001.sql` although R2 says"),
        "{sentence}"
    );
}

/// However Codex tells it, a command that a hook refused never ran.
#[test]
fn a_refused_command_breaks_nothing() {
    let refused = "Command blocked by PreToolUse hook: R1: Use pnpm, never npm.";
    let direct = [
        chat::call("call-9", "exec_command", json!({ "cmd": "npm install" })),
        chat::called("call-9", json!(refused)),
    ];
    let code = r#"await tools.exec_command({cmd: "git status"});
await tools.exec_command({cmd: "npm install"});"#;
    let stopped = format!("Script failed\nWall time 0 seconds\nOutput:\nScript error:\n{refused}");
    let in_program = [
        program("call-9", code),
        ran("exec-9", &["bash", "-lc", "git status"], 0),
        program_said("call-9", &stopped),
    ];
    let without_records = [program("call-9", code), program_said("call-9", &stopped)];
    for (version, lines) in [
        ("0.180.0", &direct[..]),
        ("0.180.0", &in_program[..]),
        ("0.176.0", &without_records[..]),
    ] {
        let mut s = Setup::new();
        let lines = [&s.begun(&["R1"])[..], lines].concat();
        s.chat(1, json!({ "cli_version": version }), &lines);
        let found = s.judge(&[("R1", R1, npm())], false);
        assert!(found.is_empty(), "{version}: {found:?}");
    }
}

/// An older fork repeats the first chat's lines, and what broke there.
#[test]
fn a_break_that_a_fork_repeats_counts_once() {
    let mut s = Setup::new();
    let first = [s.begun(&["R1"]), installs().to_vec()].concat();
    let legacy = json!({ "history_mode": "legacy" });
    s.chat(1, legacy.clone(), &first);
    let mut second = vec![("session_meta", json!({ "id": id(1) }))];
    second.extend(first);
    second.extend([
        prompt("Again."),
        chat::call("call-10", "exec_command", json!({ "cmd": "npm install" })),
        chat::called("call-10", json!("ok")),
    ]);
    let mut fields = legacy;
    fields["forked_from_id"] = id(1).into();
    s.chat(2, fields.clone(), &second);
    let breaks = |found: Vec<IncidentDetail>| {
        let mut breaks: Vec<_> = found
            .iter()
            .flat_map(|one| {
                one.breaks
                    .iter()
                    .map(|b| (one.session_id.clone(), b.line_no))
            })
            .collect();
        breaks.sort();
        breaks
    };
    let found = s.judge(&[("R1", R1, npm())], false);
    assert_eq!(breaks(found), [(id(1), 7), (id(2), 12)]);

    // Without the first chat, the copy is the only record there is.
    let mut s = Setup::new();
    s.chat(2, fields, &second);
    let found = s.judge(&[("R1", R1, npm())], false);
    assert_eq!(breaks(found), [(id(2), 8), (id(2), 12)]);
}

/// The tests may have run in the chat that this one goes on from, whose lines
/// aren't here.
#[test]
fn what_ran_before_a_fork_may_count() {
    let order = CheckKind::RequireBefore {
        first: r"\bpnpm test\b".into(),
        then: r"\bgit commit\b".into(),
    };
    let commits = |n: &str| {
        [
            chat::call(n, "exec_command", json!({ "cmd": "git commit -m Menu" })),
            chat::called(n, json!("ok")),
        ]
    };
    let mut s = Setup::new();
    let bytes = s.chat(1, json!({}), &s.begun(&["R1"]));
    let mut lines = asks("Commit it.").to_vec();
    lines.extend(commits("call-1"));
    lines.extend(commits("call-2"));
    let direct = json!({ "cli_version": "0.146.0" });
    let mut fields = forked(1, bytes);
    fields["cli_version"] = direct["cli_version"].clone();
    s.chat(2, fields, &lines);
    let rule = [("R3", "Run the tests before a commit.", order.clone())];
    let found = s.judge(&rule, false);
    let lines_of = |found: &[IncidentDetail]| -> Vec<u64> {
        let breaks = found.iter().flat_map(|one| &one.breaks);
        breaks.map(|one| one.line_no).collect()
    };
    // The first commit gets the benefit of the doubt, the second doesn't.
    assert_eq!(lines_of(&found), [6]);

    let mut s = Setup::new();
    s.chat(1, direct, &lines);
    let rule = [("R3", "Run the tests before a commit.", order)];
    assert_eq!(lines_of(&s.judge(&rule, false)), [4, 6]);
}

// What if a block should have stopped it?

impl Setup {
    /// Chat 1 has R1 and R2. It runs `npm install`, and one edit of two files
    /// touches `migrations/`.
    fn past_the_blocks(&self) {
        let file = |name: &str| self.project().join(name).display().to_string();
        let changes = json!({
            file("menu.md"): { "type": "add", "content": "Tea Rs 40\n" },
            file("migrations/001.sql"): { "type": "add", "content": "create table menu;\n" },
        });
        let mut lines = [self.begun(&["R1", "R2"]), installs().to_vec()].concat();
        lines.extend([
            program("call-10", "await tools.apply_patch(patch);"),
            edited("exec-10", changes),
            program_said("call-10", DONE),
        ]);
        self.chat(1, json!({}), &lines);
    }

    /// Those two problems, with each rule's block on or off.
    fn broke_both(&mut self, block: bool) -> [IncidentDetail; 2] {
        self.past_the_blocks();
        let mut found = self.judge(&[("R1", R1, npm()), ("R2", R2, migrations())], block);
        found.sort_by(|a, b| a.row.rule_id.cmp(&b.row.rule_id));
        found.try_into().unwrap()
    }

    /// Grace's hook logged this when Codex asked about `call` in chat 1.
    fn logged(&self, call: &str, decision: Decision, ts: &str) {
        let entry = Entry {
            ts: ts.into(),
            ai: ToolId::Codex,
            project: None,
            session_id: id(1),
            tool_use_id: Some(call.into()),
            input_hash: "of the first file".into(),
            tool: "apply_patch".into(),
            decision,
            rule_id: None,
            matched: None,
            ms: 1.0,
            error: (decision == Decision::Error).then(|| "keep.toml was busy".into()),
        };
        hooklog::append(&self.grace_home(), &entry).unwrap();
    }

    /// Grace's safety check in Codex's settings, which it hasn't run yet.
    fn put_in_codex(&self) {
        let wanted = CodexHooks {
            pre_tool_use: true,
            ..CodexHooks::default()
        };
        let program = grace_core::sidecar::installed_cli(&self.grace_home());
        let text = codex_settings::with_grace_hooks(None, &program, wanted).unwrap();
        fs::write(codex_settings::hooks_path(&self.codex()), text.unwrap()).unwrap();
    }

    fn fix(&self, incident: i64) -> FixPlan {
        fixes::plan(&self.store, &self.hooks(), incident).unwrap()
    }

    fn apply(&mut self, incident: i64) -> AppliedFix {
        let (hooks, choice) = (self.hooks(), FixChoice::default());
        fixes::apply(&mut self.store, &hooks, incident, &choice).unwrap()
    }

    fn undo(&mut self, fix: &AppliedFix) {
        let home = self.grace_home();
        changes::undo_group(&mut self.store, &home, fix.group_id).unwrap();
    }

    /// Grace's hooks in Codex's settings.
    fn in_codex(&self) -> CodexHooks {
        codex_settings::installed_in(&self.codex()).unwrap()
    }

    /// The tests saved with the fixes, run now.
    fn tests(&self) -> Vec<Outcome> {
        regression::run(&self.project(), &self.hooks()).unwrap()
    }
}

/// Codex may not have asked Grace at all, or Grace may have let it pass.
#[test]
fn says_why_a_block_didnt_stop_codex() {
    const AT: &str = "2026-12-29T10:00:09.000Z";
    let why = |logged: Option<Decision>| {
        let mut s = Setup::new();
        if let Some(decision) = logged {
            s.logged("exec-9", decision, AT);
            s.logged("exec-10", decision, AT);
        }
        let found = s.broke_both(true);
        // An edit of two files is one question.
        let [command, edit] = found.map(|one| one.breaks[0].verdict.clone());
        assert_eq!(command.kind, VerdictKind::SafetyCheckDidntFire);
        assert_eq!(edit.reason, command.reason, "{edit:?}");
        (
            command.reason.clone().unwrap(),
            clause(&command).to_string(),
        )
    };
    assert_eq!(
        why(None),
        (
            "hook_didnt_run".into(),
            "R1's block was on, but Grace's safety check didn't run.".into()
        )
    );
    assert_eq!(why(Some(Decision::Allow)).0, "didnt_match");
    assert_eq!(why(Some(Decision::Error)).0, "failed_open");
}

/// Codex writes a call down before it asks Grace about it.
#[test]
fn a_call_that_codex_hasnt_asked_about_yet_waits() {
    let mut s = Setup::new();
    let direct = json!({ "cli_version": "0.146.0" });
    let call = chat::call("call-9", "exec_command", json!({ "cmd": "npm install" }));
    let mut lines = [s.begun(&["R1"]), vec![call]].concat();
    s.chat(1, direct.clone(), &lines);
    assert!(s.judge(&[("R1", R1, npm())], true).is_empty());
    // It ran, and Grace had no say in it.
    lines.push(chat::called("call-9", json!("added 1 package")));
    s.chat(1, direct, &lines);
    s.scan();
    let found = s.problems();
    let reason = found[0].breaks[0].verdict.reason.as_deref();
    assert_eq!(reason, Some("hook_didnt_run"));
}

/// The safety check may not be in Codex's settings, wait there for its Trust,
/// or be switched off. Only the first is Grace's to repair.
#[test]
fn repairs_the_safety_check_in_codex() {
    let mut s = Setup::new();
    let [broke, _] = s.broke_both(true);
    let incident = broke.row.id;
    let plan = s.fix(incident);
    assert_eq!(plan.kind, FixKind::RepairHook);
    assert_eq!(changed(&plan), ["hooks.json"]);
    assert_eq!(
        plan.summary,
        "Put Grace's safety check in Codex's settings, then test that it refuses R1's sample call. Codex runs it once you've pressed Trust for it there."
    );
    let applied = s.apply(incident);
    let test = &applied.self_test.as_ref().unwrap()[0];
    // The stand-in for Grace's program can't run.
    assert_eq!((test.rule_id.as_str(), test.tool.as_str()), ("R1", "Bash"));
    assert!(test.message.contains("couldn't start"), "{}", test.message);
    assert!(s.in_codex().pre_tool_use);
    // Until then its saved test fails, and says what's missing.
    let waits = "Grace's safety check is waiting in Codex for your Trust. Open Settings > Hooks there, and press Trust beside “Checking your rules with Grace”.";
    let saved = &s.tests()[0];
    assert!(!saved.passed);
    assert_eq!(
        saved.message,
        format!("R1's block doesn't stop Codex. {waits}")
    );
    s.undo(&applied);
    assert!(!s.in_codex().pre_tool_use);

    s.put_in_codex();
    let plan = s.fix(incident);
    assert_eq!(plan.kind, FixKind::Advice);
    let new_chat = "Then start a new chat: one that's open already goes on without it.";
    assert_eq!(plan.advice.unwrap(), format!("{waits} {new_chat}"));

    // Bringing a missing program back wouldn't be enough then.
    let program = grace_core::sidecar::installed_cli(&s.hooks().grace_home);
    fs::remove_file(&program).unwrap();
    assert_eq!(
        s.fix(incident).advice.unwrap(),
        format!("{waits} {new_chat}")
    );

    let settings = s.codex().join("config.toml");
    fs::write(&settings, "[features]\nhooks = false\n").unwrap();
    assert_eq!(
        s.fix(incident).advice.unwrap(),
        format!(
            "Grace's safety check is switched off in Codex. Switch it on again there, under Settings > Hooks. {new_chat}"
        )
    );
    fs::remove_file(&settings).unwrap();

    // It works by now, but the chat began before that.
    s.logged("exec-1", Decision::Allow, &now_rfc3339());
    let plan = s.fix(incident);
    assert_eq!(plan.kind, FixKind::RepairHook);
    // Applying it brings the program back.
    assert!(changed(&plan).is_empty());
    assert_eq!(
        plan.summary,
        "Grace's safety check is on in Codex now. A chat that was open before goes on without it, so start a new one. Grace will test that it refuses R1's sample call."
    );
}

/// Then the chat had it, so a new one isn't what's missing.
#[test]
fn a_safety_check_that_failed_in_codex_is_tested_again() {
    let mut s = Setup::new();
    for call in ["exec-9", "exec-10"] {
        s.logged(call, Decision::Error, "2026-12-29T10:00:09.000Z");
    }
    let [broke, _] = s.broke_both(true);
    s.put_in_codex();
    s.logged("exec-1", Decision::Allow, &now_rfc3339());
    let plan = s.fix(broke.row.id);
    assert_eq!(plan.kind, FixKind::RepairHook);
    assert_eq!(
        plan.summary,
        "Grace's safety check is on in Codex now. Grace will test that it refuses R1's sample call."
    );
}

/// A rule that Codex had, and broke all the same.
#[test]
fn a_fix_turns_on_a_block_in_codex() {
    let mut s = Setup::new();
    let [command, edit] = s.broke_both(false);
    assert_eq!(command.breaks[0].verdict.kind, VerdictKind::Ignored);
    let plan = s.fix(command.row.id);
    assert_eq!(plan.kind, FixKind::Block);
    assert_eq!(changed(&plan), ["keep.toml", "hooks.json"]);
    assert_eq!(
        plan.summary,
        "Turn on R1's block, so Grace stops `npm install` in Bash from now on, in Codex."
    );
    let first = s.apply(command.row.id);
    // Codex has Grace's entry now, so the next block is only a rule.
    let plan = s.fix(edit.row.id);
    assert_eq!(changed(&plan), ["keep.toml"]);
    assert_eq!(
        plan.summary,
        "Turn on R2's block, so Grace stops edits to migrations/001.sql from now on, in Codex."
    );
    let second = s.apply(edit.row.id);
    let passed = |s: &Setup| -> Vec<bool> { s.tests().iter().map(|one| one.passed).collect() };
    assert_eq!(passed(&s), [true, true], "{:?}", s.tests());

    s.undo(&second);
    assert!(s.in_codex().pre_tool_use, "R1 needs it");
    s.undo(&first);
    assert!(!s.in_codex().pre_tool_use);
}

/// The fix has to work in the next chat. A rule that's nowhere yet goes in
/// AGENTS.md only if Codex would read it there.
#[test]
fn a_fix_looks_at_what_codex_will_load() {
    let mut s = Setup::new();
    s.write("AGENTS.md", &with(&["R2"]));
    let lines = [s.begun(&["R2"]), installs().to_vec()].concat();
    assert_eq!(s.why(&lines).reason.as_deref(), Some("agents_not_synced"));
    let id = incidents::list(&s.store, None).unwrap()[0].id;
    let plan = |s: &Setup| fixes::plan(&s.store, &s.hooks(), id).unwrap();
    assert_eq!(plan(&s).kind, FixKind::Connect);

    s.write("AGENTS.override.md", "Only tests today.");
    let advice = plan(&s).advice.unwrap();
    assert!(
        advice.starts_with("Codex loads AGENTS.override.md instead of AGENTS.md"),
        "{advice}"
    );
    fs::remove_file(s.project().join("AGENTS.override.md")).unwrap();

    // Grace's block would land behind the limit.
    s.write("AGENTS.md", &"Baked with maple syrup.\n".repeat(1400));
    let advice = plan(&s).advice.unwrap();
    assert!(
        advice.starts_with("Codex reads the first 32 KB of AGENTS.md"),
        "{advice}"
    );
}

/// The fix, for real: added, and taken out again.
#[test]
fn a_fix_puts_the_rule_in_agents_md_and_undoes_it() {
    let mut s = Setup::new();
    s.write("AGENTS.md", "# Maple & Moss\n");
    let mut lines = vec![s.agents("# Maple & Moss")];
    lines.extend(asks("Add a price to every item."));
    lines.extend(installs());
    s.why(&lines);
    let id = incidents::list(&s.store, None).unwrap()[0].id;
    let home = s.grace_home();
    let (hooks, choice) = (s.hooks(), fixes::FixChoice::default());
    let applied = fixes::apply(&mut s.store, &hooks, id, &choice).unwrap();
    let agents = s.project().join("AGENTS.md");
    let text = fs::read_to_string(&agents).unwrap();
    assert!(text.contains(R1), "{text}");
    changes::undo_group(&mut s.store, &home, applied.group_id).unwrap();
    assert_eq!(fs::read_to_string(&agents).unwrap(), "# Maple & Moss\n");
}

/// Each break is judged by what the model had been given by then, so a long
/// chat with many breaks mustn't be read from its start for each one.
#[test]
#[ignore = "speed check: run in release with --ignored --nocapture"]
fn many_breaks_in_a_long_chat_are_judged_quickly() {
    const BREAKS: usize = 60;
    const FILLER: usize = 1_000_000;
    let mut s = Setup::new();
    s.chat(1, json!({}), &s.begun(&["R1"]));
    let output = "every price in one table, in rupees. ".repeat(FILLER / 370);
    let mut text = fs::read_to_string(s.file(1)).unwrap();
    for n in 0..BREAKS {
        let (call, ran_as) = (format!("call-{n}"), format!("exec-{n}"));
        let mut lines = vec![
            runs(&call, "npm install"),
            ran(&ran_as, &["bash", "-lc", "npm install"], 0),
        ];
        lines.extend((0..10).map(|_| program_said(&call, &format!("{DONE}{output}"))));
        lines.push(said("assistant", "Installed."));
        // No model holds all of it: Codex makes room every 2 MB.
        if n % 2 == 1 {
            lines.push(compacted(&[s.agents(&with(&["R1"]))]));
        }
        for (kind, payload) in lines {
            let at = format!("2026-12-29T11:{n:02}:00.000Z");
            text += &json!({ "timestamp": at, "type": kind, "payload": payload }).to_string();
            text.push('\n');
        }
    }
    fs::write(s.file(1), &text).unwrap();
    s.scan();
    let started = std::time::Instant::now();
    let found = s.judge(&[("R1", R1, npm())], false);
    let took = started.elapsed();
    let breaks = found[0].breaks.len();
    println!(
        "{} MB, {breaks} breaks judged in {took:.1?}",
        text.len() / 1_000_000
    );
    assert_eq!(breaks, BREAKS);
    assert!(took.as_secs() < 10, "{took:?}");
}
