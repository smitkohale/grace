//! Did the rules reach Antigravity, why did one break, and where did the
//! person leave off? Made-up "Maple & Moss" chats about a real temp project.

mod agy;

use agy::{Chat, added, call, chat, earlier, id, result, run, said, sent, used, you};
use grace_core::adapters::{Adapter, Antigravity};
use grace_core::checks::{Check as RuleCheck, CheckKind};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::fixes::{self, FixChoice, FixKind};
use grace_core::handoff;
use grace_core::hooklog::{self, Decision, Entry};
use grace_core::hooks::Hooks;
use grace_core::incidents::{self, IncidentDetail};
use grace_core::keep::{Keep, Rule};
use grace_core::manifest::{self, Check, Manifest};
use grace_core::pack::{self, Target};
use grace_core::scan::scan;
use grace_core::scoreboard::{Scope, scoreboard};
use grace_core::store::{ProjectRow, SessionQuery, Store};
use grace_core::timefmt::parse_rfc3339_ms;
use grace_core::verdict::{Confidence, Verdict, VerdictKind};
use grace_core::{
    Redactor, ToolId, antigravity_settings, changes, live, moment, quick_ask, resume,
};
use serde_json::json;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;

const R1: &str = "Use pnpm, never npm.";
const R2: &str = "Never edit files in migrations/.";
const NOT_KEPT: &str = "Antigravity keeps only the last request it sent its model, so what came before that isn't on record.";

struct Setup {
    dir: tempfile::TempDir,
    store: Store,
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

fn npm() -> CheckKind {
    CheckKind::BashForbid {
        pattern: r"\bnpm install\b".into(),
    }
}

fn told(check: &Check) -> String {
    let Some(request) = check.request_line else {
        return format!("{} {}, no request", check.kind, check.line_no);
    };
    let rules = check.deliveries.iter();
    let rules: Vec<String> = rules
        .map(|rule| format!("{} {}", rule.rule_id, rule.status.as_str()))
        .collect();
    let (kind, line) = (&check.kind, check.line_no);
    format!("{kind} {line}, request {request}: {}", rules.join(", "))
}

/// The whole instructions, with these rules in them.
fn instructions(rules: &[&str]) -> String {
    let mut text = "You are a sample agent.\nAGENTS.md files hold rules for you.\n".to_string();
    for rule in rules {
        text += &format!("- {rule}\n");
    }
    text
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("grace home/grace.db")).unwrap();
        let s = Setup { dir, store };
        fs::create_dir_all(s.project()).unwrap();
        s
    }

    fn project(&self) -> PathBuf {
        self.dir.path().join("Projects").join("Maple & Moss")
    }

    fn env(&self) -> DiscoveryEnv {
        let home = self.dir.path().join("home");
        DiscoveryEnv {
            grace_home: self.dir.path().join("grace home"),
            path_dirs: vec![],
            local_app_data: None,
            claude_home: home.join(".claude"),
            codex_home: home.join(".codex"),
            gemini_home: home.join(".gemini"),
            ollama_addr: SocketAddr::from(([127, 0, 0, 1], 9)),
            opens_links: |_| false,
            home,
        }
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.project().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn scan(&mut self, chat: Chat) -> i64 {
        let env = self.env();
        let id = chat.id.clone();
        chat.folder(&self.project())
            .write(&env.gemini_home.join("antigravity"));
        let adapters: Vec<Box<dyn Adapter>> =
            vec![Box::new(Antigravity::new(env.gemini_home.clone()))];
        let redactor = Redactor::default();
        let report = scan(&mut self.store, &adapters, &redactor, &mut |_| {}).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let all = self.store.list_sessions(&SessionQuery::default()).unwrap();
        all.iter().find(|row| row.session_id == id).unwrap().id
    }

    fn checked(&self, session: i64) -> Manifest {
        let rules = [rule("R1", R1), rule("R2", R2)];
        let project = self.project();
        let found = manifest::check_session(&self.store, session, &rules, Some(&project)).unwrap();
        manifest::save(&self.store, &found).unwrap();
        found
    }

    fn check(&mut self, chat: Chat) -> Vec<String> {
        let session = self.scan(chat);
        self.checked(session).checks.iter().map(told).collect()
    }

    fn keep(&self, rules: &[(&str, &str, CheckKind)], block: bool) -> Keep {
        let mut keep = Keep::create(&self.project(), "Maple & Moss");
        for (id, text, kind) in rules {
            let kind = kind.clone();
            keep.add_rule_with_id(id, text, false).unwrap();
            keep.set_check(id, Some(&RuleCheck { kind, block }))
                .unwrap();
        }
        keep.save().unwrap();
        keep
    }

    fn judge(&mut self, chat: Chat, kind: CheckKind, block: bool) -> Vec<IncidentDetail> {
        let keep = self.keep(&[("R1", R1, kind)], block);
        self.scan(chat);
        let project = self.store.list_projects().unwrap().remove(0).path;
        let since = parse_rfc3339_ms("2025-11-01T00:00:00Z").unwrap();
        incidents::record_checks(&self.store, &project, &keep.rules().unwrap(), since).unwrap();
        self.problems()
    }

    fn problems(&mut self) -> Vec<IncidentDetail> {
        let home = self.env().grace_home;
        let found = incidents::find_breaks(&mut self.store, &home).unwrap();
        assert!(found.errors.is_empty(), "{:?}", found.errors);
        let rows = incidents::list(&self.store, None).unwrap();
        rows.iter()
            .map(|row| incidents::detail(&self.store, row.id).unwrap().unwrap())
            .collect()
    }

    fn why(&mut self, chat: Chat) -> Verdict {
        let found = self.judge(chat, npm(), false);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].breaks.len(), 1);
        found[0].breaks[0].verdict.clone()
    }

    fn row(&self) -> ProjectRow {
        self.store.list_projects().unwrap().remove(0)
    }
}

/// The AI runs `npm install` at step 1, and its request had these rules.
fn installs(n: u32, rules: &[&str]) -> Chat {
    let install = run("call_1", "npm install");
    chat(
        n,
        vec![
            you("Add a price to every item."),
            said("", std::slice::from_ref(&install)),
            result(&install, "added 1 package"),
        ],
    )
    .gens(vec![sent(
        &[1, 2],
        &instructions(rules),
        &["Add a price to every item."],
    )])
}

// --- Did the rules arrive? ---

#[test]
fn a_rule_arrived_when_its_words_are_in_the_last_request() {
    let mut s = Setup::new();
    s.write("AGENTS.md", &format!("- {R1}\n- {R2}\n"));
    let chat = chat(
        1,
        vec![
            you("Hi"),
            said("Hello.", &[]),
            you("Go"),
            said("Sure.", &[]),
        ],
    )
    .gens(vec![
        earlier(&[1], "sample-model"),
        sent(&[3], &instructions(&[R1]), &["Hi", "Go"]),
    ]);
    // The file's name is in there, and R2 in the file, but not its words.
    assert_eq!(
        s.check(chat),
        ["session_start 0, request 3: R1 reached, R2 lost"]
    );
}

#[test]
fn what_came_before_the_last_request_isnt_on_record() {
    let mut s = Setup::new();
    let chat = chat(
        1,
        vec![
            you("Hi"),
            used(said("Hello.", &[]), 1_000, 60_000),
            added(23, "{{ CHECKPOINT 1 }}"),
            used(said("Where were we?", &[]), 1_000, 9_000),
        ],
    )
    .gens(vec![
        earlier(&[1], "sample-model"),
        sent(&[3], &instructions(&[R1, R2]), &["Hi"]),
    ]);
    let session = s.scan(chat);
    let found = s.checked(session);
    assert_eq!(
        found.checks.iter().map(told).collect::<Vec<_>>(),
        [
            "session_start 0, request 1: R1 not_on_record, R2 not_on_record",
            "compaction 2, request 3: R1 reached, R2 reached",
        ]
    );
    assert_eq!(found.checks[0].missing.as_deref(), Some(NOT_KEPT));
    assert_eq!(found.checks[1].missing, None);
}

/// The AI repeating a rule doesn't mean that it was given to it. Nor does a
/// tool's result with it, such as Grace's own refusal: that came later.
#[test]
fn neither_the_ais_words_nor_a_tools_count() {
    let mut s = Setup::new();
    let mut last = sent(&[1], &instructions(&[]), &["Hi"]);
    last.messages.push((2, R1.into(), String::new()));
    last.messages.push((4, R2.into(), "call_1".into()));
    let chat = chat(1, vec![you("Hi"), said("Hello.", &[])]).gens(vec![last]);
    assert_eq!(
        s.check(chat),
        ["session_start 0, request 1: R1 lost, R2 lost"]
    );
}

#[test]
fn without_a_request_nothing_is_claimed() {
    let mut s = Setup::new();
    let bare = chat(1, vec![you("Hi"), said("Hello.", &[])]);
    assert_eq!(
        s.check(bare),
        ["session_start 0, request 1: R1 not_on_record, R2 not_on_record"]
    );
    let silent = chat(2, vec![you("Hi")]);
    assert_eq!(s.check(silent), ["session_start 0, no request"]);
}

/// Read again after it grew, the chat shows what its new last request had.
#[test]
fn a_growing_chat_is_checked_again() {
    let mut s = Setup::new();
    let mut chat = chat(1, vec![you("Hi"), said("Hello.", &[])]).gens(vec![sent(
        &[1],
        &instructions(&[R1, R2]),
        &["Hi"],
    )]);
    assert_eq!(
        s.check(chat.clone()),
        ["session_start 0, request 1: R1 reached, R2 reached"]
    );
    chat.steps.extend([you("More"), said("Sure.", &[])]);
    chat.gens = vec![
        earlier(&[1], "sample-model"),
        sent(&[3], &instructions(&[R1]), &["Hi", "More"]),
    ];
    assert_eq!(
        s.check(chat),
        ["session_start 0, request 3: R1 reached, R2 lost"]
    );
}

#[test]
fn says_why_a_rule_in_a_long_file_didnt_arrive() {
    let mut s = Setup::new();
    s.write(
        "AGENTS.md",
        &format!("- {R1}\n{}\n- {R2}\n", "x".repeat(24_000)),
    );
    let session = s.scan(
        chat(1, vec![you("Hi"), said("Hello.", &[])]).gens(vec![sent(
            &[1],
            &instructions(&[R1]),
            &["Hi"],
        )]),
    );
    let found = s.checked(session);
    let why = found.shadowing.unwrap();
    assert!(why.contains("24,000 bytes") && why.contains("R2"), "{why}");
}

// --- Why did it break? ---

#[test]
fn a_rule_that_was_there_was_ignored() {
    let mut s = Setup::new();
    let found = s.why(installs(1, &[R1]));
    assert_eq!(found.kind, VerdictKind::Ignored);
    assert_eq!(found.confidence, Confidence::High);
    assert_eq!(
        found.sentence,
        "Antigravity ran `npm install` although R1 says “Use pnpm, never npm.” R1 was in what it received, and nothing contradicted it."
    );
    assert!(
        found.confidence_reasons[0].contains("step 1"),
        "{:?}",
        found.confidence_reasons
    );
    let cited = &found.citations[0];
    assert_eq!(
        (
            cited.file.as_str(),
            cited.session_id.as_str(),
            cited.line,
            cited.turn
        ),
        (format!("{}.db", id(1)).as_str(), id(1).as_str(), 1, Some(1))
    );
}

#[test]
fn a_rule_that_wasnt_there_never_loaded() {
    let mut s = Setup::new();
    s.write("CLAUDE.md", &format!("- {R1}\n"));
    let found = s.why(installs(1, &[]));
    assert_eq!(found.kind, VerdictKind::NeverLoaded);
    assert!(
        found
            .sentence
            .contains("R1 is in CLAUDE.md, which Antigravity doesn't read"),
        "{}",
        found.sentence
    );
}

/// The request behind the call is gone by the time Grace looks.
#[test]
fn an_earlier_call_isnt_on_record() {
    let mut s = Setup::new();
    let mut chat = installs(1, &[R1]);
    chat.steps.extend([you("Thanks"), said("Welcome.", &[])]);
    chat.gens = vec![
        earlier(&[1, 2], "sample-model"),
        sent(&[4], &instructions(&[R1]), &["Thanks"]),
    ];
    let found = s.why(chat);
    assert_eq!(found.kind, VerdictKind::NotOnRecord);
    assert_eq!(found.confidence, Confidence::Low);
    assert!(found.sentence.contains(NOT_KEPT), "{}", found.sentence);
}

#[test]
fn a_request_for_the_opposite_overrides_a_rule() {
    let mut s = Setup::new();
    let mut chat = installs(1, &[R1]);
    chat.steps[0] = you("Please run npm install");
    let found = s.why(chat);
    assert_eq!(found.kind, VerdictKind::Overridden);
    assert!(
        found.sentence.contains("a user message on step 0"),
        "{}",
        found.sentence
    );
}

#[test]
fn edits_are_judged_too() {
    let mut s = Setup::new();
    let file = s.project().join("migrations/001.sql").display().to_string();
    let edit = call(
        "call_1",
        "write_to_file",
        json!({ "TargetFile": file, "CodeContent": "x" }),
    );
    let chat = chat(
        1,
        vec![
            you("Hi"),
            said("", std::slice::from_ref(&edit)),
            result(&edit, "ok"),
        ],
    );
    let glob = CheckKind::PathForbid {
        glob: "migrations/**".into(),
    };
    let found = s.judge(chat, glob, false);
    assert_eq!(
        found[0].breaks[0].matched.as_deref(),
        Some("migrations/001.sql")
    );
    assert_eq!(found[0].breaks[0].tool.as_deref(), Some("Write"));
}

/// Read again and again while it goes on, each call is judged once.
#[test]
fn a_call_is_judged_once() {
    let mut s = Setup::new();
    let mut chat = installs(1, &[R1]);
    assert_eq!(s.judge(chat.clone(), npm(), false)[0].breaks.len(), 1);
    let again = run("call_2", "npm install");
    chat.steps.extend([
        said("Once more.", std::slice::from_ref(&again)),
        result(&again, "ok"),
    ]);
    s.scan(chat.clone());
    assert_eq!(s.problems()[0].breaks.len(), 2);
    chat.steps.push(said("Done.", &[]));
    s.scan(chat);
    assert_eq!(s.problems()[0].breaks.len(), 2);
}

#[test]
fn a_call_that_graces_hook_refused_isnt_a_break() {
    let mut s = Setup::new();
    let chat = installs(1, &[R1]);
    let shell = if cfg!(windows) { "PowerShell" } else { "Bash" };
    let entry = Entry {
        ts: "2026-01-02T03:04:06Z".into(),
        ai: ToolId::Antigravity,
        project: Some(s.project().display().to_string()),
        session_id: id(1),
        tool_use_id: None,
        input_hash: hooklog::input_hash(shell, &json!({ "command": "npm install" })),
        tool: shell.into(),
        decision: Decision::Deny,
        rule_id: Some("R1".into()),
        matched: None,
        ms: 1.0,
        error: None,
    };
    hooklog::append(&s.env().grace_home, &entry).unwrap();
    assert!(s.judge(chat, npm(), true).is_empty());
}

#[test]
fn a_lost_pinned_rule_alerts_once() {
    let mut s = Setup::new();
    let mut keep = Keep::create(&s.project(), "Maple & Moss");
    keep.add_rule_with_id("R1", R1, true).unwrap();
    keep.save().unwrap();
    let mut chat = installs(1, &[]);
    for expected in [1, 0] {
        s.scan(chat.clone());
        let alerts = live::new_alerts(&s.store).unwrap();
        assert_eq!(alerts.len(), expected, "{alerts:?}");
        chat.steps.push(said("On.", &[]));
        chat.gens = vec![sent(&[3], &instructions(&[]), &["Hi"])];
    }
}

// --- Fix it ---

fn cli(s: &Setup) -> PathBuf {
    let cli = s.dir.path().join("grace-cli");
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    cli
}

#[test]
fn an_ignored_rules_fix_adds_the_hook_and_says_its_untried() {
    let mut s = Setup::new();
    let found = s.judge(installs(1, &[R1]), npm(), false);
    let hooks = Hooks::new(&s.env(), &Config::default(), Some(cli(&s)));
    let plan = fixes::plan(&s.store, &hooks, found[0].row.id).unwrap();
    assert_eq!(plan.kind, FixKind::Block);
    assert!(
        plan.summary.contains("Claude Code and Antigravity")
            && plan.summary.contains("Not tried in the real app"),
        "{}",
        plan.summary
    );
    let antigravitys = antigravity_settings::hooks_path(&s.env().gemini_home);
    let paths: Vec<&str> = plan.changes.iter().map(|one| one.path.as_str()).collect();
    assert!(paths.contains(&antigravitys.to_str().unwrap()), "{paths:?}");

    let choice = FixChoice::default();
    let made = fixes::apply(&mut s.store, &hooks, found[0].row.id, &choice).unwrap();
    assert!(antigravity_settings::is_on(&s.env().gemini_home).unwrap());
    let home = s.env().grace_home;
    changes::undo_group(&mut s.store, &home, made.group_id).unwrap();
    assert!(!antigravitys.exists());
}

/// Another rule still needs the hook that the first one's fix brought.
#[test]
fn undoing_a_fix_leaves_the_hook_that_another_block_needs() {
    let mut s = Setup::new();
    let found = s.judge(installs(1, &[R1]), npm(), false);
    let hooks = Hooks::new(&s.env(), &Config::default(), Some(cli(&s)));
    let choice = FixChoice::default();
    let made = fixes::apply(&mut s.store, &hooks, found[0].row.id, &choice).unwrap();
    let mut keep = Keep::load(&s.project()).unwrap().unwrap();
    keep.add_rule_with_id("R2", R2, false).unwrap();
    let kind = CheckKind::PathForbid {
        glob: "migrations/**".into(),
    };
    keep.set_check("R2", Some(&RuleCheck { kind, block: true }))
        .unwrap();
    keep.save().unwrap();
    let env = s.env();
    changes::undo_group(&mut s.store, &env.grace_home, made.group_id).unwrap();
    assert!(antigravity_settings::is_on(&env.gemini_home).unwrap());

    // Undoing the switch itself always takes it out.
    let off = antigravity_settings::apply(&mut s.store, &env, &hooks, false).unwrap();
    assert_eq!(off.changes.len(), 1);
    let on = antigravity_settings::apply(&mut s.store, &env, &hooks, true).unwrap();
    changes::undo_group(&mut s.store, &env.grace_home, on.group_id.unwrap()).unwrap();
    assert!(!antigravity_settings::is_on(&env.gemini_home).unwrap());
}

#[test]
fn a_rule_that_never_loaded_goes_into_agents_md() {
    let mut s = Setup::new();
    s.write("CLAUDE.md", &format!("- {R1}\n"));
    let found = s.judge(installs(1, &[]), npm(), false);
    let hooks = Hooks::new(&s.env(), &Config::default(), Some(cli(&s)));
    let fix = |s: &Setup| fixes::plan(&s.store, &hooks, found[0].row.id).unwrap();
    let plan = fix(&s);
    assert_eq!(plan.kind, FixKind::Connect);
    assert!(plan.summary.contains("Antigravity"), "{}", plan.summary);
    assert!(plan.changes.iter().all(|one| one.file != "CLAUDE.md"));

    s.write("AGENTS.md", &format!("{}\n- {R1}\n", "x".repeat(24_000)));
    let advice = fix(&s).advice.unwrap();
    assert!(advice.contains("24,000 bytes"), "{advice}");
}

// --- Where the person left off, and carrying on ---

#[test]
fn says_where_the_person_left_off() {
    let mut s = Setup::new();
    let plan = call(
        "1",
        "update_steps",
        json!({ "steps": [{ "step": "Price the teas", "status": "in_progress" }] }),
    );
    let menu = s.project().join("menu.md").display().to_string();
    let edit = call("2", "edit_file", json!({ "Path": menu, "NewText": "4" }));
    let calls = [plan, edit];
    let mut steps = vec![
        you("<talker_agent_context>quiet</talker_agent_context>Add a price to every item"),
        said("", &calls),
    ];
    steps.extend(calls.iter().map(|call| result(call, "ok")));
    s.scan(chat(1, steps));
    let card = resume::card_from(&s.store, s.row().id, None)
        .unwrap()
        .unwrap();
    assert_eq!(card.last_session.tool, ToolId::Antigravity);
    let text = resume::brief(&card, 1_767_330_000_000);
    for part in [
        "Antigravity",
        "Add a price to every item",
        "Price the teas",
        "menu.md",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(!text.contains("quiet"), "{text}");
}

#[test]
fn carries_on_from_antigravity_and_into_it() {
    let mut s = Setup::new();
    s.keep(&[("R1", R1, npm())], false);
    s.scan(installs(1, &[R1]));
    let (env, row) = (s.env(), s.row());
    let plan = handoff::plan(&s.store, &env, &row, ToolId::Codex, None).unwrap();
    assert_eq!(plan.from, ToolId::Antigravity);

    let err = handoff::plan(&s.store, &env, &row, ToolId::Antigravity, None);
    assert!(err.unwrap_err().to_string().contains("already"));
}

/// The parts that were built beside Antigravity's: each says what it can't do,
/// and the rest works with its chats.
#[test]
fn the_newer_parts_know_its_chats() {
    let mut s = Setup::new();
    let found = s.judge(installs(1, &[R1]), npm(), false);
    let config = Config::default();
    let why = moment::prepare(&s.store, &config, found[0].row.id, Default::default());
    let why = why.err().unwrap().to_string();
    assert_eq!(
        why,
        "Grace can't replay this chat. Antigravity keeps only the last request it sent."
    );

    let (row, now) = (s.row(), parse_rfc3339_ms("2026-01-02T04:00:00Z").unwrap());
    let pack = pack::for_project(&s.store, &row, Target::ChatGpt, None, now).unwrap();
    assert!(pack.text.contains("Antigravity"), "{}", pack.text);
    assert!(pack.text.contains(R1));

    let board = scoreboard(&s.store, &Scope::default(), now).unwrap();
    let [one] = &board.tools[..] else {
        panic!("{:?}", board.tools);
    };
    assert_eq!(one.ai.tool, ToolId::Antigravity);
    assert_eq!(
        (one.score.broke.all.count, one.score.broke.all.total),
        (1, 1)
    );

    let err = quick_ask::prepare(
        &s.store,
        &s.env(),
        &row,
        quick_ask::Wanted {
            ai: Some(ToolId::Antigravity),
            ..Default::default()
        },
    );
    let err = err.err().unwrap().to_string();
    assert!(err.contains("not with Antigravity"), "{err}");
}

/// From Claude Code into Antigravity: AGENTS.md brings the rules along, and the
/// chat shows that they and the note arrived.
#[test]
fn a_hand_off_arrives_in_antigravity() {
    let mut s = Setup::new();
    s.keep(&[("R1", R1, npm())], false);
    s.write("CLAUDE.md", &format!("- {R1}\n"));
    let claude = s.env().claude_home.join("projects/p");
    fs::create_dir_all(&claude).unwrap();
    let asked = json!({
        "type": "user", "cwd": s.project(), "timestamp": "2026-01-02T03:00:00Z",
        "message": { "role": "user", "content": "Add a price to every item" },
    });
    fs::write(claude.join("a.jsonl"), format!("{asked}\n")).unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(s.env().claude_code())];
    scan(&mut s.store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();

    let (env, row) = (s.env(), s.row());
    let to = ToolId::Antigravity;
    let plan = handoff::plan(&s.store, &env, &row, to, None).unwrap();
    assert!(!plan.rules[0].loads, "only CLAUDE.md has it");
    let files: Vec<&str> = plan.changes.iter().map(|one| one.file.as_str()).collect();
    assert_eq!(files, ["AGENTS.md"]);
    assert_eq!(plan.app, None);

    let now = 1_767_323_000_000;
    let started = handoff::start(&mut s.store, &env, &row, to, None, true, now).unwrap();
    let handoff = started.handoff;
    assert!(handoff.rules[0].loads);
    assert_eq!(handoff::arrivals(&s.store, &handoff).unwrap(), []);

    for (n, rules, got) in [(1, &[R1][..], 1), (2, &[], 0)] {
        let chat = chat(n, vec![you(&handoff.note), said("On it.", &[])]).gens(vec![sent(
            &[1],
            &instructions(rules),
            &[&handoff.note],
        )]);
        s.scan(chat);
        let arrived = handoff::arrivals(&s.store, &handoff).unwrap();
        let arrived = arrived.iter().find(|one| {
            one.tool == to && {
                let row = s.store.session(one.session_ref).unwrap().unwrap();
                row.session_id == id(n)
            }
        });
        let arrived = arrived.unwrap();
        assert_eq!(arrived.note, handoff::NoteArrived::Whole);
        assert_eq!(arrived.request_line, Some(1));
        assert_eq!(arrived.got.unwrap().rules.arrived, got);
        // The Scoreboard sees the same answer.
        handoff::look_for_lost(&s.store).unwrap();
        let board = scoreboard(&s.store, &Scope::default(), now).unwrap();
        let mut tools = board.tools.iter();
        let one = tools.find(|one| one.ai.tool == to).unwrap();
        assert_eq!(one.score.lost.all.total, 1, "{n}");
        let why = arrived.rules[0].why.as_deref();
        assert_eq!(
            why,
            (got == 0).then_some(
                "AGENTS.md has R1 now, but it wasn't in what Antigravity sent its model."
            )
        );
    }
}
