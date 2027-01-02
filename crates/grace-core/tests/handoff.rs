//! Carrying on in another AI (spec §8.5): the note, what arrives with it, and
//! a rule that gets lost on the way. Made-up "Maple & Moss" sessions in Claude
//! Code and Codex, in folders of their own. Nothing here opens an app.

mod chat;
mod claude;
mod common;

use chat::{Line, compacted, edited, given, prompt, ran, replaced, runs, said, wrapped, you};
use claude::Session;
use common::{Fixture, NOW, SECRET, Spec, ms};
use grace_core::checks::{Check, CheckKind};
use grace_core::discover::DiscoveryEnv;
use grace_core::fixes::{self, FixKind};
use grace_core::handoff::{
    self, Arrival, Carried, Count, Got, Handoff, NoteArrived, Plan, Started,
};
use grace_core::hooks::Hooks;
use grace_core::incidents::{self, IncidentDetail};
use grace_core::keep::Keep;
use grace_core::manifest::{self, Status};
use grace_core::open_in::App;
use grace_core::overview::{self, Happened};
use grace_core::resume::{
    self, BRIEF_TOKENS, Cite, LostRule, NeedsALook, Uncommitted, UncommittedFile, estimate_tokens,
};
use grace_core::scan::{adapters_for, scan};
use grace_core::store::{ProjectRow, Store};
use grace_core::timefmt::parse_rfc3339_ms;
use grace_core::verdict::{Verdict, VerdictKind};
use grace_core::{Redactor, TaskStatus, ToolId, changes, config::Config, connect, live, tasks};
use serde_json::json;
use std::fs;
use std::path::PathBuf;

const R1: &str = "Use pnpm, never npm.";
const R2: &str = "Never edit files in migrations/.";
const D1: &str = "Prices are in rupees, written as “Rs 120”.";
const ASKED: &str = "Add a price to every item";
/// When the person carries on in Codex: after the Claude Code sessions at nine,
/// before the Codex chats at ten.
const CONTINUED: &str = "2026-12-29T09:30:00Z";
/// When they carry on in Claude Code, where the next sessions start at eleven.
const CONTINUED_BACK: &str = "2026-12-29T10:30:00Z";

#[test]
fn the_note_asks_the_next_ai_to_carry_on() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[("Start", 2), ("Add a price to every item", 30)],
            tasks: &[
                ("Price the cakes", TaskStatus::Pending, 40),
                ("Price the teas", TaskStatus::InProgress, 40),
            ],
            edits: &[("menu.md", 50)],
            ..Spec::default()
        },
    );
    tasks::add(&f.store, &maple.display().to_string(), "Call the printer").unwrap();
    let mut card = f.card("Maple & Moss");
    let file = UncommittedFile {
        path: "menu.md".into(),
        change: resume::FileChange::Modified,
    };
    resume::with_uncommitted(&mut card, Some(Uncommitted { files: vec![file] }));
    assert_eq!(
        resume::handoff_note(&card, ms(NOW), "7K2F"),
        "Please carry on with my work in Maple & Moss, from where I left off. Grace wrote this note on 2026-12-17 12:00 UTC.\n\
         Last session: Claude Code, 2026-12-17 08:49 to 10:09 UTC (1 h 20 min), 2 turns.\n\
         Last asked: “Add a price to every item”\n\
         In progress: “Price the teas”. To do: “Price the cakes”.\n\
         My own to-dos: “Call the printer”.\n\
         Files changed: menu.md.\n\
         Uncommitted: 1 file.\n\
         Next step: carry on with “Price the teas”.\n\
         Grace hand-off 7K2F"
    );
}

/// The person decides about a broken rule and what to commit, not the AI.
#[test]
fn the_notes_next_step_is_one_for_an_ai() {
    let next = |tasks: &[(&str, TaskStatus, u64)], prompts: &[(&str, u64)]| {
        let mut f = Fixture::new();
        let maple = f.project("Maple & Moss");
        f.session(
            &maple,
            Spec {
                id: "m1",
                started: "2026-12-17T08:49:00.000Z",
                ended: "2026-12-17T10:09:00.000Z",
                prompts,
                tasks,
                ..Spec::default()
            },
        );
        let mut card = f.card("Maple & Moss");
        let file = UncommittedFile {
            path: "menu.md".into(),
            change: resume::FileChange::Modified,
        };
        resume::with_uncommitted(&mut card, Some(Uncommitted { files: vec![file] }));
        let note = resume::handoff_note(&card, ms(NOW), "7K2F");
        let line = note.lines().find(|line| line.starts_with("Next step: "));
        line.unwrap_or_else(|| panic!("{note}")).to_string()
    };
    let asked = &[("Add a price to every item", 2)][..];
    assert_eq!(
        next(&[("Price the cakes", TaskStatus::Pending, 9)], asked),
        "Next step: “Price the cakes”."
    );
    assert_eq!(
        next(&[], asked),
        "Next step: carry on with what I last asked."
    );
    assert_eq!(
        next(&[], &[]),
        "Next step: look at the project, then ask me what to do."
    );
}

#[test]
fn a_long_note_is_cut_to_fit_and_keeps_its_mark() {
    let mut f = Fixture::new();
    let maple = f.project(&"お茶とケーキの店".repeat(6));
    let words = "秋のメニューの値段を全部もう一度見直して、".repeat(8);
    let tasks: Vec<(&str, TaskStatus, u64)> = (0..12)
        .map(|n| (words.as_str(), TaskStatus::Pending, n))
        .collect();
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[(words.as_str(), 2)],
            tasks: &tasks,
            ..Spec::default()
        },
    );
    let card = f.home().cards.remove(0);
    let note = resume::handoff_note(&card, ms(NOW), "7K2F");
    assert!(estimate_tokens(&note) <= BRIEF_TOKENS, "{note}");
    assert!(note.ends_with("\nGrace hand-off 7K2F"), "{note}");
    assert!(note.contains("Last asked: “秋の"), "{note}");
}

#[test]
fn the_note_never_carries_a_secret() {
    let mut f = Fixture::new();
    let maple = f.project("Maple & Moss");
    let prompt = format!("Use {SECRET} for the menu");
    f.session(
        &maple,
        Spec {
            id: "m1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[(&prompt, 2)],
            tasks: &[(&prompt, TaskStatus::InProgress, 3)],
            ..Spec::default()
        },
    );
    let note = resume::handoff_note(&f.card("Maple & Moss"), ms(NOW), "7K2F");
    assert!(!note.contains("sk-ant-api03"), "{note}");
    assert!(note.contains("[redacted:api-key]"), "{note}");
}

fn npm() -> CheckKind {
    let pattern = r"\bnpm install\b".into();
    CheckKind::BashForbid { pattern }
}

/// The project "Maple & Moss" with two rules and a decision, and a folder for
/// each tool.
struct Setup {
    dir: tempfile::TempDir,
    store: Store,
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("grace.db")).unwrap();
        let s = Setup { dir, store };
        fs::create_dir_all(s.folder()).unwrap();
        let mut keep = Keep::create(&s.folder(), "Maple & Moss");
        keep.add_decision(D1, "2026-12-28").unwrap();
        keep.save().unwrap();
        s.add_rule("R1", R1, npm());
        let glob = "migrations/**".into();
        s.add_rule("R2", R2, CheckKind::PathForbid { glob });
        s
    }

    fn add_rule(&self, id: &str, text: &str, kind: CheckKind) {
        let mut keep = Keep::load(&self.folder()).unwrap().unwrap();
        keep.add_rule_with_id(id, text, false).unwrap();
        let check = Check { kind, block: false };
        keep.set_check(id, Some(&check)).unwrap();
        keep.save().unwrap();
    }

    fn at(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn folder(&self) -> PathBuf {
        self.at("Projects").join("Maple & Moss")
    }

    fn database(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.at("grace.db")).unwrap()
    }

    fn env(&self) -> DiscoveryEnv {
        DiscoveryEnv {
            grace_home: self.at("grace"),
            claude_home: self.at("claude"),
            path_dirs: vec![],
            local_app_data: None,
            codex_home: self.at("codex"),
            gemini_home: self.at("gemini"),
            ollama_addr: ([127, 0, 0, 1], 9).into(),
            opens_links: |_| false,
            home: self.at("home"),
        }
    }

    /// Writes a file of the project.
    fn write(&self, name: &str, text: &str) {
        fs::write(self.folder().join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.folder().join(name)).ok()
    }

    /// Puts the rules and the decision where each tool loads them.
    fn connect(&self) {
        for change in connect::planned(&self.folder()).unwrap() {
            fs::write(change.path, change.after).unwrap();
        }
    }

    /// A new Claude Code session in the project, from this hour on.
    fn session(&self, n: u8, hour: u8) -> Session {
        let folder = self.folder().display().to_string();
        Session::new(&folder, &session_id(n), &format!("2026-12-29T{hour:02}:00"))
    }

    fn save_session(&self, n: u8, session: &Session) {
        let folder = self.at("claude/projects/maple");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join(format!("{}.jsonl", session_id(n))),
            session.text(),
        )
        .unwrap();
    }

    /// Codex chat `n` in this folder, at ten o'clock.
    fn save_chat_in(&self, folder: &str, n: u8, lines: &[Line]) {
        let sessions = self.at("codex/sessions/2026/12/29");
        fs::create_dir_all(&sessions).unwrap();
        let id = chat_id(n);
        let name = format!("rollout-2026-12-29T10-00-00-{id}.jsonl");
        let text = chat::text(folder, &json!({ "id": id }), lines);
        fs::write(sessions.join(name), text).unwrap();
    }

    fn save_chat(&self, n: u8, lines: &[Line]) {
        self.save_chat_in(&self.folder().display().to_string(), n, lines);
    }

    /// AGENTS.md as Codex gives it to its model, if there is one.
    fn agents(&self) -> Vec<Line> {
        let folder = self.folder().display().to_string();
        let rules = self.read("AGENTS.md").map(|text| wrapped(&folder, &text));
        let rules = rules.iter();
        rules
            .map(|text| given("user", &[("agents_md.instructions", text)]))
            .collect()
    }

    fn scan(&mut self) {
        let mut config = Config::default();
        let on = grace_core::config::ToolConfig { enabled: true };
        config.tools.insert("codex".into(), on);
        let adapters = adapters_for(&config, &self.env());
        let redactor = Redactor::default();
        let report = scan(&mut self.store, &adapters, &redactor, &mut |_| {}).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    /// Reads the sessions, and gives the project.
    fn project(&mut self) -> ProjectRow {
        self.scan();
        let folder = self.folder().display().to_string();
        let mut projects = self.store.list_projects().unwrap().into_iter();
        projects.find(|project| project.path == folder).unwrap()
    }

    fn plan(&mut self, to: ToolId) -> Plan {
        let project = self.project();
        handoff::plan(&self.store, &self.env(), &project, to, None).unwrap()
    }

    /// Why there's nothing to carry on with.
    fn refused(&mut self, to: ToolId, from: Option<ToolId>) -> String {
        let project = self.project();
        let plan = handoff::plan(&self.store, &self.env(), &project, to, from);
        plan.unwrap_err().to_string()
    }

    fn start(&mut self, to: ToolId, add_rules: bool) -> Started {
        self.start_from(to, None, add_rules)
    }

    fn start_from(&mut self, to: ToolId, from: Option<ToolId>, add_rules: bool) -> Started {
        let (env, project) = (self.env(), self.project());
        let now = match to {
            ToolId::Codex => CONTINUED,
            _ => CONTINUED_BACK,
        };
        let now = parse_rfc3339_ms(now).unwrap();
        handoff::start(&mut self.store, &env, &project, to, from, add_rules, now).unwrap()
    }

    /// Work in Claude Code, handed over to Codex.
    fn handed_over(&mut self, add_rules: bool) -> Handoff {
        self.save_session(1, &self.session(1, 9).you(ASKED));
        self.start(ToolId::Codex, add_rules).handoff
    }

    /// A Codex chat that starts with this message: AGENTS.md, the message
    /// (twice), and an answer. Those are lines 2 to 5.
    fn answered(&self, message: &str) -> Vec<Line> {
        let mut lines = self.agents();
        lines.extend(asks(message));
        lines.push(said("assistant", "On it."));
        lines
    }

    fn arrivals(&mut self, handoff: &Handoff) -> Vec<Arrival> {
        self.scan();
        handoff::arrivals(&self.store, handoff).unwrap()
    }

    /// What arrived in the only chat with the note.
    fn arrival(&mut self, handoff: &Handoff) -> String {
        let found = self.arrivals(handoff);
        assert_eq!(found.len(), 1, "{found:?}");
        told(&found[0])
    }

    /// Why each rule and decision that isn't there didn't arrive, in the only
    /// chat with the note.
    fn reasons(&mut self, handoff: &Handoff) -> Vec<String> {
        let found = self.arrivals(handoff);
        assert_eq!(found.len(), 1, "{found:?}");
        let all = found[0].rules.iter().chain(&found[0].decisions);
        all.filter_map(|one| Some(format!("{}: {}", one.carried.id, one.why.as_ref()?)))
            .collect()
    }

    /// What Home says needs a look on the day that starts then, after the scan
    /// that `grace serve` does.
    fn needs_a_look(&mut self, today: &str) -> Vec<NeedsALook> {
        self.scan();
        manifest::check_latest(&self.store).unwrap();
        handoff::look_for_lost(&self.store).unwrap();
        let today = parse_rfc3339_ms(today).unwrap();
        let home = resume::home(&self.store, today + 12 * 60 * 60 * 1000, today);
        home.unwrap().needs_a_look
    }

    /// The project's timeline at noon, newest first, without its decision.
    fn timeline(&mut self) -> Vec<Happened> {
        let id = self.project().id;
        let noon = parse_rfc3339_ms("2026-12-29T12:00:00Z").unwrap();
        let overview = overview::overview(&self.store, id, noon).unwrap();
        let items = overview.unwrap().items.into_iter().map(|item| item.what);
        items
            .filter(|item| !matches!(item, Happened::Decision { .. }))
            .collect()
    }

    fn pin(&self, id: &str) {
        let mut keep = Keep::load(&self.folder()).unwrap().unwrap();
        keep.update_rule(id, None, Some(true)).unwrap();
        keep.save().unwrap();
    }

    /// The same with both rules and the decision in AGENTS.md, which each AI
    /// loads.
    fn all_handed_over(&mut self) -> Handoff {
        self.connect();
        let handoff = self.handed_over(true);
        assert_eq!(carried(&handoff), [vec!["R1", "R2", "D1"], vec![]]);
        handoff
    }

    /// Reads the sessions, and gives each new notification: its two lines.
    fn told(&mut self) -> Vec<[String; 2]> {
        self.scan();
        let alerts = live::new_alerts(&self.store).unwrap();
        for one in alerts.iter().filter(|one| one.kind == "handoff") {
            assert!(one.page.starts_with("/handoffs/"), "{one:?}");
        }
        alerts.iter().map(|one| [one.title(), one.body()]).collect()
    }

    /// Chat 1 in Codex: what its model has of AGENTS.md, the note, and then it
    /// breaks R1.
    fn broken_in_codex(&self, handoff: &Handoff) {
        let mut lines = self.answered(&handoff.note);
        lines.extend(installs());
        self.save_chat(1, &lines);
    }

    /// Reads the sessions and looks for broken rules, as if every rule had been
    /// watched all along. Gives each problem, newest first.
    fn problems(&mut self) -> Vec<IncidentDetail> {
        self.scan();
        self.judged()
    }

    /// The same, with what the last scan read.
    fn judged(&mut self) -> Vec<IncidentDetail> {
        let (folder, home) = (self.folder(), self.at("grace"));
        let rules = Keep::load(&folder).unwrap().unwrap().rules().unwrap();
        let since = parse_rfc3339_ms("2026-11-01T00:00:00Z").unwrap();
        let project = folder.display().to_string();
        incidents::record_checks(&self.store, &project, &rules, since).unwrap();
        let found = incidents::find_breaks(&mut self.store, &home).unwrap();
        assert!(found.errors.is_empty(), "{:?}", found.errors);
        let rows = incidents::list(&self.store, None).unwrap();
        rows.iter()
            .map(|row| incidents::detail(&self.store, row.id).unwrap().unwrap())
            .collect()
    }

    /// Why this rule broke in the session with this id.
    fn why(&mut self, session: &str, rule: &str) -> Verdict {
        let problems = self.problems();
        let is_it = |one: &&IncidentDetail| one.session_id == session && one.row.rule_id == rule;
        let problem = problems.iter().find(is_it);
        let problem = problem.unwrap_or_else(|| panic!("{rule} didn't break: {problems:?}"));
        problem.breaks[0].verdict.clone()
    }

    /// The files that Fix it changes for the newest problem, without its report
    /// and test. It's applied, looked at, and undone.
    fn fixed(&mut self, look: impl FnOnce(&Setup)) -> Vec<String> {
        let id = incidents::list(&self.store, None).unwrap()[0].id;
        let home = self.at("grace");
        let hooks = Hooks::new(&self.env(), &Config::default(), None);
        let plan = fixes::plan(&self.store, &hooks, id).unwrap();
        assert_eq!(plan.kind, FixKind::Connect, "{plan:?}");
        let files: Vec<String> = plan.changes.iter().map(|one| one.file.clone()).collect();
        let before: Vec<_> = files.iter().map(|file| self.read(file)).collect();
        let choice = fixes::FixChoice::default();
        let applied = fixes::apply(&mut self.store, &hooks, id, &choice).unwrap();
        look(self);
        changes::undo_group(&mut self.store, &home, applied.group_id).unwrap();
        let after: Vec<_> = files.iter().map(|file| self.read(file)).collect();
        assert_eq!(after, before);
        files
            .into_iter()
            .filter(|file| !file.contains("-R1."))
            .collect()
    }

    fn undo(&mut self, started: &Started) {
        let (home, group) = (self.at("grace"), started.made.group_id.unwrap());
        changes::undo_group(&mut self.store, &home, group).unwrap();
    }
}

fn session_id(n: u8) -> String {
    format!("55555555-5555-4555-8555-0000000000{n:02}")
}

fn chat_id(n: u8) -> String {
    format!("01a2c000-0000-7000-8000-0000000000{n:02}")
}

/// Codex runs `npm install`: its program, the command's record, and what it
/// says then.
fn installs() -> [Line; 3] {
    [
        runs("call-9", "npm install"),
        ran("exec-9", &["bash", "-lc", "npm install"], 0),
        said("assistant", "Installed."),
    ]
}

/// What a verdict rests on: each line's session, number and words.
fn cited(verdict: &Verdict) -> Vec<(&str, u64, &str)> {
    let citations = verdict.citations.iter();
    citations
        .map(|one| (one.session_id.as_str(), one.line, one.what.as_str()))
        .collect()
}

/// The ones that the next AI loads by itself, and those that it doesn't.
fn split<'a>(rules: &'a [Carried], decisions: &'a [Carried]) -> [Vec<&'a str>; 2] {
    let all = || rules.iter().chain(decisions);
    [true, false].map(|loads| {
        let these = all().filter(|one| one.loads == loads);
        these.map(|one| one.id.as_str()).collect()
    })
}

fn planned(plan: &Plan) -> [Vec<&str>; 2] {
    split(&plan.rules, &plan.decisions)
}

fn carried(handoff: &Handoff) -> [Vec<&str>; 2] {
    split(&handoff.rules, &handoff.decisions)
}

/// An arrival in one line: the tool, the note's line and how much of it there
/// was, and what became of the rules and decisions.
fn told(arrival: &Arrival) -> String {
    let all = arrival.rules.iter().chain(&arrival.decisions);
    let all = all.map(|one| {
        let status = one.status.map_or("not known yet", Status::as_str);
        format!("{} {status}", one.carried.id)
    });
    format!(
        "{} {}, {:?} note: {}",
        arrival.tool.as_str(),
        arrival.line_no,
        arrival.note,
        all.collect::<Vec<_>>().join(", ")
    )
}

/// The files that Continue would change.
fn files(plan: &Plan) -> Vec<&str> {
    let changes = plan.changes.iter();
    changes.map(|change| change.file.as_str()).collect()
}

/// What the person asks Codex: as its model gets it, and Codex's own record.
fn asks(words: &str) -> [Line; 2] {
    [you(words), prompt(words)]
}

// Continue: what it would take, and what it writes.

#[test]
fn rules_in_agents_md_need_nothing_to_come_along() {
    let mut s = Setup::new();
    s.connect();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    let plan = s.plan(ToolId::Codex);
    assert_eq!((plan.from, plan.to), (ToolId::ClaudeCode, ToolId::Codex));
    assert_eq!(planned(&plan), [vec!["R1", "R2", "D1"], vec![]]);
    assert!(plan.changes.is_empty(), "{:?}", plan.changes);
    assert_eq!(plan.advice, None);
    assert_eq!(plan.app, None, "nothing here opens Codex");
}

/// Codex doesn't read CLAUDE.md, so rules that are only there would be left
/// behind.
#[test]
fn rules_codex_would_not_load_are_added_first() {
    let mut s = Setup::new();
    let claude = format!("- {R1}\n- {R2}\n- {D1}\n");
    s.write("CLAUDE.md", &claude);
    s.save_session(1, &s.session(1, 9).you(ASKED));
    let plan = s.plan(ToolId::Codex);
    assert_eq!(planned(&plan), [vec![], vec!["R1", "R2", "D1"]]);
    assert_eq!(files(&plan), ["AGENTS.md"], "CLAUDE.md is no use to Codex");
    assert!(!plan.changes[0].optional);
    assert_eq!(s.read("AGENTS.md"), None, "a plan writes nothing");

    let started = s.start(ToolId::Codex, true);
    assert_eq!(carried(&started.handoff), [vec!["R1", "R2", "D1"], vec![]]);
    assert!(s.read("AGENTS.md").unwrap().contains(R1));
    assert_eq!(s.read("CLAUDE.md").unwrap(), claude);
    assert!(s.plan(ToolId::Codex).changes.is_empty());
    s.undo(&started);
    assert_eq!(s.read("AGENTS.md"), None);

    // The person can go on without them, and Grace remembers that.
    let started = s.start(ToolId::Codex, false);
    assert_eq!(carried(&started.handoff), [vec![], vec!["R1", "R2", "D1"]]);
    assert_eq!(started.made.group_id, None);
    assert_eq!(s.read("AGENTS.md"), None);
}

#[test]
fn claude_code_needs_the_line_in_the_claude_folder_too() {
    let mut s = Setup::new();
    s.connect();
    fs::create_dir_all(s.folder().join(".claude")).unwrap();
    s.write(".claude/CLAUDE.md", "# Maple & Moss\n");
    s.save_chat(1, &asks(ASKED));
    let plan = s.plan(ToolId::ClaudeCode);
    assert_eq!(planned(&plan), [vec![], vec!["R1", "R2", "D1"]]);
    assert_eq!(files(&plan), [".claude/CLAUDE.md"]);
    let started = s.start(ToolId::ClaudeCode, true);
    assert_eq!(carried(&started.handoff), [vec!["R1", "R2", "D1"], vec![]]);
}

/// Claude Code skips AGENTS.md when there's a CLAUDE.md that doesn't name it.
#[test]
fn claude_code_needs_the_line_in_claude_md() {
    let mut s = Setup::new();
    s.connect();
    s.write("CLAUDE.md", "# Maple & Moss\n");
    s.save_chat(1, &asks(ASKED));
    let plan = s.plan(ToolId::ClaudeCode);
    assert_eq!((plan.from, plan.to), (ToolId::Codex, ToolId::ClaudeCode));
    assert_eq!(planned(&plan), [vec![], vec!["R1", "R2", "D1"]]);
    assert_eq!(files(&plan), ["CLAUDE.md"]);
    let started = s.start(ToolId::ClaudeCode, true);
    assert_eq!(carried(&started.handoff), [vec!["R1", "R2", "D1"], vec![]]);
    assert_eq!(
        s.read("CLAUDE.md").unwrap(),
        "# Maple & Moss\n\n@AGENTS.md\n"
    );

    // Its own words count too.
    s.write("CLAUDE.md", &format!("- {R1}\n"));
    assert_eq!(
        planned(&s.plan(ToolId::ClaudeCode)),
        [vec!["R1"], vec!["R2", "D1"]]
    );
}

/// Then a change to AGENTS.md wouldn't bring them along, so Grace offers none
/// and says what does.
#[test]
fn says_what_else_keeps_the_rules_out() {
    let mut s = Setup::new();
    s.write(
        "AGENTS.override.md",
        &format!("Only tests today.\n- {R2}\n"),
    );
    s.save_session(1, &s.session(1, 9).you(ASKED));
    let plan = s.plan(ToolId::Codex);
    assert_eq!(planned(&plan), [vec!["R2"], vec!["R1", "D1"]]);
    assert!(plan.changes.is_empty(), "{:?}", plan.changes);
    assert_eq!(
        plan.advice.as_deref(),
        Some(
            "Codex loads AGENTS.override.md instead of AGENTS.md, where R1 is kept. Copy R1 into AGENTS.override.md, or delete that file if you don't need it any more. The same goes for D1."
        )
    );
    // Whatever the person answers, nothing changes.
    let started = s.start(ToolId::Codex, true);
    assert_eq!(started.made.group_id, None);
    assert_eq!(carried(&started.handoff), [vec!["R2"], vec!["R1", "D1"]]);
}

#[test]
fn a_project_without_rules_still_has_a_note_to_carry() {
    let mut s = Setup::new();
    fs::remove_file(Keep::path_for(&s.folder())).unwrap();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    let plan = s.plan(ToolId::Codex);
    assert_eq!(planned(&plan), [Vec::<&str>::new(), vec![]]);
    let started = s.start(ToolId::Codex, true);
    assert!(started.handoff.note.contains(ASKED));
    assert_eq!(s.read("AGENTS.md"), None);
}

#[test]
fn a_hand_off_is_remembered_by_its_mark() {
    let mut s = Setup::new();
    s.connect();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    let handoff = s.start(ToolId::Codex, true).handoff;
    assert!(
        handoff.note.starts_with(
            "Please carry on with my work in Maple & Moss, from where I left off. Grace wrote this note on 2026-12-29 09:30 UTC.\n\
             Last session: Claude Code, 2026-12-29 09:00 to 09:00 UTC (under a minute), 1 turn.\n\
             Last asked: “Add a price to every item”\n"
        ),
        "{}",
        handoff.note
    );
    let end = format!("\nGrace hand-off {}", handoff.mark);
    assert!(handoff.note.ends_with(&end), "{}", handoff.note);
    assert_eq!(handoff.project_path, s.folder().display().to_string());
    assert_eq!(handoff.from_tool, ToolId::ClaudeCode);
    assert_eq!(handoff.from_session_id, session_id(1));
    assert_eq!(handoff.to_tool, ToolId::Codex);
    assert_eq!(handoff.created_at, "2026-12-29T09:30:00.000Z");
    let rules: Vec<_> = handoff.rules.iter().map(|rule| &rule.text).collect();
    assert_eq!(rules, [R1, R2]);
    assert_eq!(handoff.decisions[0].text, D1);

    assert_eq!(
        handoff::get(&s.store, &handoff.mark).unwrap().as_ref(),
        Some(&handoff)
    );
    let another = s.start(ToolId::Codex, true).handoff;
    assert_ne!(another.mark, handoff.mark);
    // None has a zero or an O.
    assert_eq!(handoff::get(&s.store, "0O0O").unwrap(), None);
}

/// Each mark is used once, down to the last one there is.
#[test]
fn a_mark_is_never_used_again() {
    let mut s = Setup::new();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    s.scan();
    let (digits, letters) = ("23456789", "ABCDEFGHJKMNPQRSTUVWXYZ");
    let mut marks = Vec::new();
    for a in digits.chars() {
        for b in letters.chars() {
            for c in digits.chars() {
                marks.extend(letters.chars().map(|d| format!("{a}{b}{c}{d}")));
            }
        }
    }
    marks.retain(|mark| mark != "7K2F");
    let db = s.database();
    db.execute_batch("BEGIN").unwrap();
    for mark in &marks {
        db.execute(
            "INSERT INTO handoffs VALUES (?1, 'x', 'codex', 'x', 'codex', 'x', 'x', '[]', '[]', NULL, NULL, '[]', NULL)",
            [mark],
        )
        .unwrap();
    }
    db.execute_batch("COMMIT").unwrap();
    let handoff = s.start(ToolId::Codex, false).handoff;
    assert_eq!(handoff.mark, "7K2F");
    assert!(handoff.note.ends_with("\nGrace hand-off 7K2F"));
}

#[test]
fn says_when_there_is_nothing_to_carry_on() {
    let mut s = Setup::new();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    assert_eq!(
        s.refused(ToolId::ClaudeCode, None),
        "You left off in Claude Code already. Open your last session there to carry on."
    );
    assert_eq!(
        s.refused(ToolId::ClaudeCode, Some(ToolId::Codex)),
        "There's no Codex session in Maple & Moss yet, so there's nothing to carry on from."
    );
    assert_eq!(
        s.refused(ToolId::Ollama, None),
        "Grace can't carry on in Ollama yet, only in Claude Code, Codex or Antigravity."
    );
    // The folder was moved or deleted since.
    let folder = s.folder().display().to_string();
    fs::remove_dir_all(&folder).unwrap();
    assert_eq!(
        s.refused(ToolId::Codex, None),
        format!(
            "Maple & Moss's folder isn't at {folder} any more, so there's nowhere to carry on."
        )
    );
}

/// The person can also go on from an earlier session, in the other tool.
#[test]
fn carries_on_from_the_tool_the_person_names() {
    let mut s = Setup::new();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    s.save_chat(1, &asks("What about the teas?"));
    assert_eq!(s.plan(ToolId::ClaudeCode).from, ToolId::Codex);
    let from = Some(ToolId::ClaudeCode);
    let handoff = s.start_from(ToolId::Codex, from, false).handoff;
    assert_eq!(handoff.from_tool, ToolId::ClaudeCode);
    let note = &handoff.note;
    assert!(note.contains("\nLast session: Claude Code, "), "{note}");
    assert!(
        note.contains("\nLast asked: “Add a price to every item”\n"),
        "{note}"
    );
}

#[test]
fn a_note_from_codex_says_what_was_asked_there() {
    let mut s = Setup::new();
    let mut lines = asks("What about the teas?").to_vec();
    lines.push(said("assistant", "Rs 40 each."));
    s.save_chat(1, &lines);
    let note = s.start(ToolId::ClaudeCode, false).handoff.note;
    assert!(note.contains("\nLast session: Codex, "), "{note}");
    assert!(
        note.contains("\nLast asked: “What about the teas?”\n"),
        "{note}"
    );
}

#[test]
fn opens_the_app_with_the_note_when_there_is_one() {
    let mut s = Setup::new();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    let handoff = s.start(ToolId::Codex, false).handoff;
    let mut env = s.env();
    assert_eq!(handoff::opening(&env, &handoff), None);
    env.opens_links = |scheme| scheme == "codex";
    let opening = handoff::opening(&env, &handoff).unwrap();
    assert_eq!((opening.app, opening.filled), (App::Codex, true));
    let project = s.project();
    let plan = handoff::plan(&s.store, &env, &project, ToolId::Codex, None).unwrap();
    assert_eq!(plan.app, Some(App::Codex));
}

// What arrived in the next chat.

#[test]
fn everything_arrives_in_codex() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    let lines = s.answered(&handoff.note);
    // Before the first answer, nobody knows about the rules.
    s.save_chat(1, &lines[..3]);
    assert_eq!(
        s.arrival(&handoff),
        "codex 4, Whole note: R1 not known yet, R2 not known yet, D1 not known yet"
    );
    s.save_chat(1, &lines);
    assert_eq!(
        s.arrival(&handoff),
        "codex 4, Whole note: R1 reached, R2 reached, D1 reached"
    );
    let arrival = s.arrivals(&handoff).remove(0);
    assert_eq!(arrival.elsewhere, None);
    let session = s.store.session(arrival.session_ref).unwrap().unwrap();
    assert_eq!(session.session_id, chat_id(1));
}

/// What was in the files when the chat started counts, not when the person
/// pressed Continue.
#[test]
fn agents_md_can_change_before_codex_starts() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    s.write("AGENTS.md", &format!("- {R2}\n"));
    s.save_chat(1, &s.answered(&handoff.note));
    assert_eq!(
        s.arrival(&handoff),
        "codex 4, Whole note: R1 lost, R2 reached, D1 lost"
    );

    let mut s = Setup::new();
    let handoff = s.handed_over(false);
    assert_eq!(carried(&handoff), [vec![], vec!["R1", "R2", "D1"]]);
    s.connect();
    s.save_chat(1, &s.answered(&handoff.note));
    assert_eq!(
        s.arrival(&handoff),
        "codex 4, Whole note: R1 reached, R2 reached, D1 reached"
    );
}

#[test]
fn says_what_is_left_of_a_note_that_was_changed() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    let mut arrived = |message: &str| {
        s.save_chat(1, &s.answered(message));
        let mut found = s.arrivals(&handoff);
        assert_eq!(found.len(), 1, "{message}");
        found.remove(0).note
    };
    let note = handoff.note.as_str();
    let added = format!("Start with the cakes.\n\n{note}");
    assert_eq!(arrived(&added), NoteArrived::Whole);
    let edited = note.replace("Add a price to every item", "Add the price to all items");
    assert_eq!(arrived(&edited), NoteArrived::Edited);
    let (_, end) = note.split_once("Last asked").unwrap();
    assert_eq!(arrived(end), NoteArrived::Part);
}

#[test]
fn a_note_can_stay_unsent_or_go_out_twice() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    s.save_chat(1, &s.answered(ASKED));
    assert_eq!(s.arrivals(&handoff), []);
    // Without its mark, nobody can tell that it's the note.
    let (unmarked, _) = handoff.note.rsplit_once('\n').unwrap();
    s.save_chat(1, &s.answered(unmarked));
    assert_eq!(s.arrivals(&handoff), []);

    let mut lines = s.answered(&handoff.note);
    s.save_chat(1, &lines);
    s.save_chat(2, &lines);
    let found = s.arrivals(&handoff);
    let sessions: Vec<String> = found
        .iter()
        .map(|arrival| s.store.session(arrival.session_ref).unwrap().unwrap())
        .map(|session| session.session_id)
        .collect();
    assert_eq!(sessions, [chat_id(1), chat_id(2)]);

    // Twice in one chat: what counts is the first time.
    lines.extend(asks(&handoff.note));
    fs::remove_dir_all(s.at("codex")).unwrap();
    s.save_chat(3, &lines);
    assert_eq!(
        s.arrival(&handoff),
        "codex 4, Whole note: R1 reached, R2 reached, D1 reached"
    );
}

/// VS Code can have another folder open. The rules aren't there.
#[test]
fn says_when_the_chat_is_in_another_folder() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    let other = s.at("Projects/Fern").display().to_string();
    let mut lines = asks(&handoff.note).to_vec();
    lines.push(said("assistant", "Which menu?"));
    s.save_chat_in(&other, 1, &lines);
    assert_eq!(
        s.arrival(&handoff),
        "codex 3, Whole note: R1 lost, R2 lost, D1 lost"
    );
    assert_eq!(s.arrivals(&handoff)[0].elsewhere, Some(other));
}

/// Claude Code loads the files before or after it writes down the prompt, and
/// the first request to the model comes after both.
#[test]
fn everything_arrives_in_claude_code() {
    let mut s = Setup::new();
    s.connect();
    s.save_chat(1, &s.answered(ASKED));
    let handoff = s.start(ToolId::ClaudeCode, true).handoff;
    let note = handoff.note.as_str();
    let rules = s.read("AGENTS.md").unwrap();
    let agents: &[(&str, &str)] = &[("AGENTS.md", &rules)];

    let first = s.session(1, 11).loads(agents).you(note);
    s.save_session(1, &first);
    assert_eq!(
        s.arrival(&handoff),
        "claude_code 2, Whole note: R1 not known yet, R2 not known yet, D1 not known yet"
    );
    s.save_session(1, &first.sends(&[note]).says("On it."));
    let arrived =
        |line| format!("claude_code {line}, Whole note: R1 reached, R2 reached, D1 reached");
    assert_eq!(s.arrival(&handoff), arrived(2));

    let after = s.session(1, 11).you(note).loads(agents);
    s.save_session(1, &after.sends(&[note]).says("On it."));
    assert_eq!(s.arrival(&handoff), arrived(1));
}

/// A note adds to what the AI has, and takes nothing away: rules from the
/// start of the session are still there.
#[test]
fn a_note_can_come_later_in_a_session() {
    let mut s = Setup::new();
    s.connect();
    s.save_chat(1, &s.answered(ASKED));
    let handoff = s.start(ToolId::ClaudeCode, true).handoff;
    let note = handoff.note.as_str();
    let rules = s.read("AGENTS.md").unwrap();
    let session = s.session(1, 11).loads(&[("AGENTS.md", &rules)]);
    let session = session.you("Hello").sends(&["Hello"]).says("Hi!");
    let session = session.you(note).sends(&["Hello", note]).says("On it.");
    s.save_session(1, &session);
    assert_eq!(
        s.arrival(&handoff),
        "claude_code 6, Whole note: R1 reached, R2 reached, D1 reached"
    );
    let rules = Keep::load(&s.folder()).unwrap().unwrap().rules().unwrap();
    let session_ref = s.arrivals(&handoff)[0].session_ref;
    let found = manifest::check_session(&s.store, session_ref, &rules, None).unwrap();
    let changes: Vec<_> = found
        .checks
        .iter()
        .map(|check| check.kind.as_str())
        .collect();
    assert_eq!(changes, ["session_start", "handoff"]);
    assert_eq!(found.checks[1].files_loaded, ["AGENTS.md"]);
    let reached = |check: &manifest::Check| {
        check
            .deliveries
            .iter()
            .all(|rule| rule.status == Status::Reached)
    };
    assert!(found.checks.iter().all(reached), "{found:?}");
}

/// Older versions of Codex don't write down what they keep when they make
/// room, so a rule that isn't there may have been.
#[test]
fn counts_what_nobody_can_check_apart() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    let mut lines = s.answered("Which menu is this?");
    lines.push((
        "compacted",
        json!({ "message": "They asked about a menu." }),
    ));
    lines.extend(asks(&handoff.note));
    s.save_chat(1, &lines);
    assert_eq!(s.arrivals(&handoff)[0].got, None, "it hasn't answered yet");
    lines.push(said("assistant", "On it."));
    s.save_chat(1, &lines);
    assert_eq!(
        s.arrival(&handoff),
        "codex 8, Whole note: R1 not_on_record, R2 not_on_record, D1 not_on_record"
    );
    let count = |of| Count {
        arrived: 0,
        unsure: of,
        of,
    };
    let got = Got {
        rules: count(2),
        decisions: count(1),
    };
    assert_eq!(s.arrivals(&handoff)[0].got, Some(got));
}

/// The person decides where to paste it.
#[test]
fn a_note_can_go_to_another_tool_than_planned() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    let note = handoff.note.as_str();
    let rules = s.read("AGENTS.md").unwrap();
    let session = s.session(2, 11).you(note).loads(&[("AGENTS.md", &rules)]);
    s.save_session(2, &session.sends(&[note]).says("On it."));
    assert_eq!(
        s.arrival(&handoff),
        "claude_code 1, Whole note: R1 reached, R2 reached, D1 reached"
    );
}

/// There and back again: each note says what the person asked, and none
/// repeats the one before.
#[test]
fn hands_the_work_back_and_forth() {
    let mut s = Setup::new();
    let first = s.handed_over(true);
    s.save_chat(1, &s.answered(&first.note));
    let second = s.start(ToolId::ClaudeCode, true).handoff;
    assert_eq!(second.from_session_id, chat_id(1));
    let asked = "\nLast asked: “Add a price to every item”\n";
    assert!(second.note.contains(asked), "{}", second.note);
    assert!(!second.note.contains(&first.mark), "{}", second.note);
    assert_eq!(second.note.matches("Please carry on").count(), 1);

    let message = format!("Start with the cakes.\n\n{}", second.note);
    let session = s.session(2, 11).you(&message);
    s.save_session(2, &session.sends(&[&message]).says("On it."));
    let third = s.start(ToolId::Codex, true).handoff;
    assert_eq!(third.from_session_id, session_id(2));
    let asked = "\nLast asked: “Start with the cakes.”\n";
    assert!(third.note.contains(asked), "{}", third.note);
    assert!(!third.note.contains(&second.mark), "{}", third.note);
    // Each knows its own chat.
    let sessions = |s: &mut Setup, handoff: &Handoff| -> Vec<String> {
        let found = s.arrivals(handoff);
        let ids = found.iter().map(|arrival| {
            let session = s.store.session(arrival.session_ref).unwrap();
            session.unwrap().session_id
        });
        ids.collect()
    };
    assert_eq!(sessions(&mut s, &first), [chat_id(1)]);
    assert_eq!(sessions(&mut s, &second), [session_id(2)]);
    assert!(sessions(&mut s, &third).is_empty());
}

// Why a rule isn't there.

#[test]
fn says_why_codex_did_not_get_a_rule() {
    let mut s = Setup::new();
    s.write("CLAUDE.md", &format!("- {R1}\n"));
    s.write("AGENTS.md", &format!("- {R2}\n"));
    let handoff = s.handed_over(false);
    let lines = s.answered(&handoff.note);
    // Before the first answer, nobody knows that they aren't there.
    s.save_chat(1, &lines[..3]);
    assert!(s.reasons(&handoff).is_empty());
    s.save_chat(1, &lines);
    assert_eq!(
        s.reasons(&handoff),
        [
            "R1: It's in CLAUDE.md, which Codex doesn't read.",
            "D1: AGENTS.md loaded, but Grace's block there didn't have D1.",
        ]
    );

    // It loaded nothing at all.
    let mut s = Setup::new();
    let handoff = s.handed_over(false);
    s.save_chat(1, &s.answered(&handoff.note));
    let reasons = s.reasons(&handoff);
    assert_eq!(
        reasons[0],
        "R1: AGENTS.md, where R1 is kept, wasn't loaded."
    );
    assert_eq!(reasons.len(), 3, "{reasons:?}");
}

/// The folder explains it for all of them.
#[test]
fn a_chat_in_another_folder_needs_no_other_reason() {
    let mut s = Setup::new();
    let handoff = s.handed_over(true);
    let mut lines = asks(&handoff.note).to_vec();
    lines.push(said("assistant", "Which menu?"));
    let other = s.at("Projects/Fern").display().to_string();
    s.save_chat_in(&other, 1, &lines);
    assert!(s.reasons(&handoff).is_empty());
    assert_eq!(s.arrivals(&handoff)[0].elsewhere, Some(other));
}

#[test]
fn says_why_claude_code_did_not_get_a_rule() {
    let mut s = Setup::new();
    s.connect();
    s.save_chat(1, &s.answered(ASKED));
    let notes = "# Notes\n";
    s.write("CLAUDE.md", notes);
    let handoff = s.start(ToolId::ClaudeCode, false).handoff;
    let note = handoff.note.as_str();
    let mut reason = |files: &[(&str, &str)]| {
        let mut session = s.session(1, 11);
        if !files.is_empty() {
            session = session.loads(files);
        }
        let session = session.you(note).sends(&[note]).says("On it.");
        s.save_session(1, &session);
        s.reasons(&handoff).remove(0)
    };
    assert_eq!(
        reason(&[("CLAUDE.md", notes)]),
        "R1: CLAUDE.md loaded without AGENTS.md, where R1 is kept."
    );
    assert_eq!(
        reason(&[("AGENTS.md", &format!("- {R2}\n"))]),
        "R1: AGENTS.md loaded, but Grace's block there didn't have R1."
    );
    assert_eq!(
        reason(&[]),
        "R1: AGENTS.md, where R1 is kept, wasn't loaded."
    );
}

// Lost in hand-off: the first AI had the rule, and the next one never got it.

/// A session of Claude Code's that works with this CLAUDE.md: what it loads,
/// the prompt, the request, and an answer. The request is line 4.
fn worked(s: &Setup, claude: &str) -> Session {
    let session = s.session(1, 9).loads(&[("CLAUDE.md", claude)]).you(ASKED);
    session.sends(&[ASKED]).says("Every item has a price.")
}

#[test]
fn a_rule_that_only_claude_md_has_is_lost_on_the_way_to_codex() {
    let mut s = Setup::new();
    let claude = format!("# Maple & Moss\n\n- {R1}\n");
    s.write("CLAUDE.md", &claude);
    s.save_session(1, &worked(&s, &claude));
    let handoff = s.start(ToolId::Codex, false).handoff;
    s.broken_in_codex(&handoff);
    let v = s.why(&chat_id(1), "R1");
    assert_eq!(v.kind, VerdictKind::LostInHandoff);
    assert_eq!(v.reason.as_deref(), Some("only_in_claude"));
    assert_eq!(v.label(), "Lost in hand-off");
    assert_eq!(
        v.sentence,
        "Codex ran `npm install` although R1 says “Use pnpm, never npm.” R1 reached Claude Code, but was lost in the hand-off: it's in CLAUDE.md, which Codex doesn't read."
    );
    assert_eq!(
        cited(&v),
        [
            (
                session_id(1).as_str(),
                4,
                "Where R1 last reached Claude Code"
            ),
            (chat_id(1).as_str(), 3, "The hand-off"),
            (chat_id(1).as_str(), 6, "The command that broke R1"),
        ]
    );
    let files: Vec<&str> = v.citations.iter().map(|one| one.file.as_str()).collect();
    assert_eq!(files[0], format!("{}.jsonl", session_id(1)));
    assert!(files[1].starts_with("rollout-"), "{files:?}");

    // Fix it puts the rule where Codex reads it, and leaves CLAUDE.md alone.
    let changed = s.fixed(|s| {
        assert!(s.read("AGENTS.md").unwrap().contains(R1));
        s.save_chat(
            2,
            &[s.answered(&handoff.note), installs().to_vec()].concat(),
        );
    });
    assert_eq!(changed, ["AGENTS.md"]);
    // The next chat had the rule, so it wasn't lost any more.
    assert_eq!(s.why(&chat_id(2), "R1").kind, VerdictKind::Ignored);
}

#[test]
fn a_rule_can_get_lost_on_the_way_to_claude_code() {
    let mut s = Setup::new();
    s.connect();
    s.save_chat(1, &s.answered(ASKED));
    // Claude Code loads this file, and then not AGENTS.md.
    let notes = "# Notes\n";
    s.write("CLAUDE.md", notes);
    let note = s.start(ToolId::ClaudeCode, false).handoff.note;
    let session = s.session(1, 11).loads(&[("CLAUDE.md", notes)]).you(&note);
    s.save_session(1, &session.sends(&[&note]).runs("npm install"));
    let v = s.why(&session_id(1), "R1");
    assert_eq!(v.kind, VerdictKind::LostInHandoff);
    assert_eq!(v.reason.as_deref(), Some("shadowing"));
    assert_eq!(
        v.sentence,
        "Claude Code ran `npm install` although R1 says “Use pnpm, never npm.” R1 reached Codex, but was lost in the hand-off: CLAUDE.md loaded without AGENTS.md, where R1 is kept."
    );
    assert_eq!(
        cited(&v),
        [
            (chat_id(1).as_str(), 2, "Where R1 last reached Codex"),
            (
                session_id(1).as_str(),
                1,
                "CLAUDE.md loaded without AGENTS.md"
            ),
            (session_id(1).as_str(), 2, "The hand-off"),
            (
                session_id(1).as_str(),
                4,
                "What Claude Code sent the model before it"
            ),
            (session_id(1).as_str(), 5, "The command that broke R1"),
        ]
    );
    let changed = s.fixed(|s| {
        let claude = s.read("CLAUDE.md").unwrap();
        assert!(claude.contains("@AGENTS.md"), "{claude}");
    });
    assert_eq!(changed, ["CLAUDE.md"]);
}

/// The plan's own case: all was well when the person pressed Continue, and then
/// AGENTS.md changed before Codex started.
#[test]
fn a_rule_can_leave_agents_md_before_codex_starts() {
    let mut s = Setup::new();
    s.connect();
    let rules = s.read("AGENTS.md").unwrap();
    let session = s.session(1, 9).loads(&[("AGENTS.md", &rules)]).you(ASKED);
    s.save_session(1, &session.sends(&[ASKED]).says("Every item has a price."));
    let handoff = s.start(ToolId::Codex, true).handoff;
    assert_eq!(carried(&handoff), [vec!["R1", "R2", "D1"], vec![]]);
    s.write("AGENTS.md", &format!("- {R2}\n"));
    s.broken_in_codex(&handoff);
    let v = s.why(&chat_id(1), "R1");
    assert_eq!(v.kind, VerdictKind::LostInHandoff);
    assert_eq!(v.reason.as_deref(), Some("agents_not_synced"));
    assert!(
        v.sentence.ends_with(
            " R1 reached Claude Code, but was lost in the hand-off: AGENTS.md loaded, but Grace's block there didn't have R1."
        ),
        "{}",
        v.sentence
    );
    assert_eq!(
        cited(&v)[..3],
        [
            (
                session_id(1).as_str(),
                4,
                "Where R1 last reached Claude Code"
            ),
            (chat_id(1).as_str(), 2, "AGENTS.md loaded without R1"),
            (chat_id(1).as_str(), 4, "The hand-off"),
        ]
    );
}

/// The hand-off isn't to blame for a rule that the first AI didn't have at the
/// time, or when nobody knows.
#[test]
fn a_hand_off_only_loses_what_the_first_ai_had() {
    let claude = format!("- {R1}\n");
    let why = |session: &dyn Fn(&Setup) -> Session, after: &dyn Fn(&mut Setup)| {
        let mut s = Setup::new();
        s.write("CLAUDE.md", &claude);
        s.save_session(1, &session(&s));
        let handoff = s.start(ToolId::Codex, false).handoff;
        s.broken_in_codex(&handoff);
        after(&mut s);
        let v = s.why(&chat_id(1), "R1");
        (v.kind, v.sentence.split_once(".” ").unwrap().1.to_string())
    };
    let nothing: &dyn Fn(&mut Setup) = &|_| {};
    let had_it: &dyn Fn(&Setup) -> Session = &|s| worked(s, &claude);
    assert_eq!(why(had_it, nothing).0, VerdictKind::LostInHandoff);

    let never = (
        VerdictKind::NeverLoaded,
        "R1 never reached it: it's in CLAUDE.md, which Codex doesn't read.".to_string(),
    );
    // It never had the rule.
    assert_eq!(why(&|s| worked(s, "# Notes\n"), nothing), never);
    // It had lost it by then.
    let compacted = |s: &Setup| {
        let session = worked(s, &claude).compacts().you("And the cakes?");
        session.sends(&["And the cakes?"]).says("Those too.")
    };
    assert_eq!(why(&compacted, nothing), never);
    // It got it only after the person had moved on.
    let later = |s: &mut Setup| {
        let session = worked(s, "# Notes\n").later("2026-12-29T09:45");
        let session = session.loads(&[("CLAUDE.md", &claude)]).you("Go on");
        s.save_session(1, &session.sends(&[ASKED, "Go on"]).says("Sure."));
    };
    assert_eq!(why(&|s| worked(s, "# Notes\n"), &later), never);
    // Grace didn't write the note on this computer.
    let elsewhere = |s: &mut Setup| {
        s.database().execute("DELETE FROM handoffs", []).unwrap();
    };
    assert_eq!(why(had_it, &elsewhere), never);
    // The first session is gone.
    let gone = |s: &mut Setup| {
        fs::remove_dir_all(s.at("claude/projects/maple")).unwrap();
    };
    assert_eq!(why(had_it, &gone), never);
}

/// Codex's break still counts, whatever became of the session before it.
#[test]
fn a_first_session_that_cant_be_read_hides_nothing() {
    let mut s = Setup::new();
    let claude = format!("- {R1}\n");
    s.write("CLAUDE.md", &claude);
    s.save_session(1, &worked(&s, &claude));
    let handoff = s.start(ToolId::Codex, false).handoff;
    s.broken_in_codex(&handoff);
    s.scan();
    let first = format!("claude/projects/maple/{}.jsonl", session_id(1));
    fs::write(s.at(&first), "{").unwrap();
    let problems = s.judged();
    let verdict = &problems[0].breaks[0].verdict;
    assert_eq!(verdict.kind, VerdictKind::NeverLoaded, "{verdict:?}");
}

/// It had the rule at first, so the hand-off didn't lose it.
#[test]
fn what_the_next_ai_loses_itself_isnt_the_hand_offs_fault() {
    let mut s = Setup::new();
    s.connect();
    let rules = s.read("AGENTS.md").unwrap();
    let session = s.session(1, 9).loads(&[("AGENTS.md", &rules)]).you(ASKED);
    s.save_session(1, &session.sends(&[ASKED]).says("Every item has a price."));
    let handoff = s.start(ToolId::Codex, true).handoff;
    let mut lines = s.answered(&handoff.note);
    lines.push(compacted(&[you(&handoff.note)]));
    lines.extend(asks("And the cakes?"));
    lines.extend(installs());
    s.save_chat(1, &lines);
    let v = s.why(&chat_id(1), "R1");
    assert_eq!(v.kind, VerdictKind::LostAtContextChange);
    assert_eq!(v.reason.as_deref(), Some("compaction"));
}

/// The person can paste the note into a new chat of the same AI.
#[test]
fn the_note_can_go_to_a_new_session_of_the_same_ai() {
    let mut s = Setup::new();
    let claude = format!("- {R1}\n");
    s.write("CLAUDE.md", &claude);
    s.save_session(1, &worked(&s, &claude));
    let note = s.start(ToolId::Codex, false).handoff.note;
    let session = s.session(2, 11).you(&note).sends(&[&note]);
    s.save_session(2, &session.runs("npm install"));
    let v = s.why(&session_id(2), "R1");
    assert_eq!(v.kind, VerdictKind::LostInHandoff);
    assert!(
        v.sentence.contains(
            " R1 reached the session before it, but was lost in the hand-off: AGENTS.md, where R1 is kept, wasn't loaded."
        ),
        "{}",
        v.sentence
    );
}

/// The note names the rules that broke and the files that changed. It asks for
/// neither, even when a long rule is cut in it.
#[test]
fn what_the_note_tells_isnt_what_it_asks_for() {
    let long = "Never run npm install in this project: the lock file is pnpm's, and a second one confuses the build that puts the menu online every night.";
    let mut s = Setup::new();
    s.add_rule("R3", long, npm());
    s.connect();
    let rules = s.read("AGENTS.md").unwrap();
    let session = s.session(1, 9).loads(&[("AGENTS.md", &rules)]).you(ASKED);
    let session = session.sends(&[ASKED]).runs("npm install");
    s.save_session(1, &session.edits("migrations/001.sql"));
    assert_eq!(s.problems().len(), 3);
    let handoff = s.start(ToolId::Codex, true).handoff;
    let note = handoff.note.as_str();
    let told = |line: &str| note.lines().any(|one| one.starts_with(line));
    assert!(told("Files changed: migrations/001.sql."), "{note}");
    assert!(told("Open problems, rules an AI broke: "), "{note}");
    assert!(note.contains("“Never run npm install in this"), "{note}");
    assert!(!note.contains(long), "{note}");

    let mut lines = s.answered(note);
    lines.extend(installs());
    let sql = s.folder().join("migrations/001.sql").display().to_string();
    let change = json!({ "type": "update", "unified_diff": "@@ -1 +1 @@\n-1\n+2\n" });
    lines.push(edited("exec-10", json!({ sql: change })));
    s.save_chat(1, &lines);
    for rule in ["R2", "R3"] {
        let v = s.why(&chat_id(1), rule);
        assert_eq!(v.kind, VerdictKind::Ignored, "{rule}: {}", v.sentence);
    }
}

#[test]
fn what_the_note_asks_for_counts() {
    let mut s = Setup::new();
    s.connect();
    let asked = "Run npm install for the menu";
    s.save_session(1, &s.session(1, 9).you(asked));
    let handoff = s.start(ToolId::Codex, true).handoff;
    s.broken_in_codex(&handoff);
    let v = s.why(&chat_id(1), "R1");
    assert_eq!(v.kind, VerdictKind::Overridden);
    assert_eq!(v.conflict.unwrap().line, 3);
}

/// An open problem brings its rule along.
#[test]
fn a_rule_in_the_note_did_reach_the_next_ai() {
    let mut s = Setup::new();
    let claude = format!("- {R1}\n");
    s.write("CLAUDE.md", &claude);
    s.save_session(1, &worked(&s, &claude).runs("npm install"));
    assert_eq!(s.problems().len(), 1);
    let handoff = s.start(ToolId::Codex, false).handoff;
    assert!(handoff.note.contains(R1), "{}", handoff.note);
    s.broken_in_codex(&handoff);
    assert_eq!(s.why(&chat_id(1), "R1").kind, VerdictKind::Ignored);
}

// One notification when a hand-off loses rules.

#[test]
fn a_hand_off_that_loses_rules_is_one_notification() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {D1}\n"));
    let lines = s.answered(&handoff.note);
    // Before the first answer, nobody knows about the rules.
    s.save_chat(1, &lines[..3]);
    assert!(s.told().is_empty());
    s.save_chat(1, &lines);
    assert_eq!(
        s.told(),
        [[
            "2 rules were lost in a hand-off",
            "Maple & Moss: R1 and R2 didn't reach Codex. Open Grace to see why."
        ]]
    );
    assert!(s.told().is_empty());
    // Sent once more: it's the same hand-off.
    s.save_chat(2, &lines);
    assert!(s.told().is_empty());

    // With one, there's room for its words.
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {R2}\n- {D1}\n"));
    s.save_chat(1, &s.answered(&handoff.note));
    assert_eq!(
        s.told(),
        [[
            "R1 was lost in a hand-off",
            "Maple & Moss: “Use pnpm, never npm.” Open Grace to see why."
        ]]
    );
}

/// The rules aren't in that folder, and the chat isn't in this project.
#[test]
fn a_note_sent_in_another_folder_is_a_notification() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    let mut lines = asks(&handoff.note).to_vec();
    lines.push(said("assistant", "Which menu?"));
    let other = s.at("Projects/Fern").display().to_string();
    s.save_chat_in(&other, 1, &lines);
    assert_eq!(
        s.told(),
        [[
            "2 rules were lost in a hand-off",
            "Maple & Moss: R1 and R2 didn't reach Codex. Open Grace to see why."
        ]]
    );
}

#[test]
fn a_hand_off_that_goes_as_the_person_knows_stays_quiet() {
    // All of it arrived, whatever the person did to the note.
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    let (_, end) = handoff.note.split_once("Last asked").unwrap();
    s.save_chat(1, &s.answered(end));
    assert!(s.told().is_empty());

    // They went on without the rules, even a pinned one.
    let mut s = Setup::new();
    s.pin("R1");
    let handoff = s.handed_over(false);
    s.save_chat(1, &s.answered(&handoff.note));
    assert_eq!(s.arrivals(&handoff).len(), 1);
    assert!(s.told().is_empty());

    // They reworded one rule and took the other out before Codex started.
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    let mut keep = Keep::create(&s.folder(), "Maple & Moss");
    let other = "Install packages with yarn.";
    keep.add_rule_with_id("R1", other, false).unwrap();
    keep.save().unwrap();
    s.connect();
    s.save_chat(1, &s.answered(&handoff.note));
    assert!(s.told().is_empty());
}

/// Grace knows nothing about the first AI, so she blames no hand-off. A pinned
/// rule that isn't there is still worth a word, once.
#[test]
fn a_note_from_another_computer_is_no_hand_off_of_graces() {
    let mut s = Setup::new();
    s.pin("R1");
    let handoff = s.handed_over(false);
    s.database().execute("DELETE FROM handoffs", []).unwrap();
    let mut lines = s.answered(&handoff.note);
    s.save_chat(1, &lines);
    let body = "Maple & Moss: “Use pnpm, never npm.” Open Grace to see why.";
    assert_eq!(
        s.told(),
        [["R1 didn't load when the session started", body]]
    );
    lines.extend(asks(&handoff.note));
    lines.push(said("assistant", "Still on it."));
    s.save_chat(1, &lines);
    assert!(s.told().is_empty());
}

// Home and the project's timeline.

fn lost(id: &str, text: &str) -> LostRule {
    LostRule {
        rule_id: id.into(),
        rule_text: text.into(),
    }
}

const TODAY: &str = "2026-12-29T00:00:00Z";

/// Home names them until the person carries on with a chat that has them.
#[test]
fn home_names_the_rules_a_hand_off_lost() {
    let mut s = Setup::new();
    s.pin("R1");
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {D1}\n"));
    let lines = s.answered(&handoff.note);
    s.save_chat(1, &lines[..3]);
    assert_eq!(s.needs_a_look(TODAY), [], "nobody knows yet");
    s.save_chat(1, &lines);
    let one = |rules: Vec<LostRule>| NeedsALook::Handoff {
        mark: handoff.mark.clone(),
        tool: ToolId::Codex,
        rules,
        project_id: 1,
        project: "Maple & Moss".into(),
    };
    let both = one(vec![lost("R1", R1), lost("R2", R2)]);
    assert_eq!(
        s.needs_a_look(TODAY),
        [both],
        "one thing, also for a pinned rule"
    );
    assert_eq!(
        s.needs_a_look("2026-12-30T00:00:00Z"),
        [],
        "not the next day"
    );
    // The app hasn't told the person yet, only the page has.
    assert_eq!(s.told().len(), 1);
    assert_eq!(s.needs_a_look(TODAY).len(), 1);

    // They carry on again, with the rules this time.
    let again = s.start_from(ToolId::Codex, Some(ToolId::ClaudeCode), true);
    assert_eq!(s.needs_a_look(TODAY), []);
    s.save_chat(2, &s.answered(&again.handoff.note));
    assert_eq!(s.needs_a_look(TODAY), []);
}

#[test]
fn home_forgets_a_loss_when_the_work_went_on_elsewhere() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {D1}\n"));
    s.save_chat(1, &s.answered(&handoff.note));
    assert_eq!(s.needs_a_look(TODAY).len(), 1);
    let session = s.session(2, 11).you("Now the cakes");
    s.save_session(2, &session.sends(&["Now the cakes"]).says("Sure."));
    assert_eq!(s.needs_a_look(TODAY), []);
}

/// A chat saved from a web page isn't where the work went on: no rules reach it.
#[test]
fn home_still_names_them_after_a_web_chat_is_saved() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {D1}\n"));
    s.save_chat(1, &s.answered(&handoff.note));
    assert_eq!(s.needs_a_look(TODAY).len(), 1);
    let sent = serde_json::from_value(json!({
        "site": "chatgpt",
        "chat_id": null,
        "url": "https://chatgpt.com/c/a1",
        "title": "Cakes",
        "project_id": 1,
        "messages": [{ "role": "user", "text": "Name a cake." }],
    }))
    .unwrap();
    let (home, name) = (s.dir.path().join("grace home"), "a1".repeat(16));
    let folder = Some(s.folder().display().to_string());
    let redactor = grace_core::Redactor::default();
    grace_core::web_chats::save(&mut s.store, &home, &name, &sent, folder, &redactor).unwrap();
    assert_eq!(s.needs_a_look(TODAY).len(), 1);
}

/// Codex reads AGENTS.md again when its chat is opened again.
#[test]
fn home_is_content_once_the_rules_arrive_after_all() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {D1}\n"));
    let mut lines = s.answered(&handoff.note);
    s.save_chat(1, &lines);
    assert_eq!(s.needs_a_look(TODAY).len(), 1);
    let folder = s.folder().display().to_string();
    let now = wrapped(&folder, &replaced(&format!("- {R1}\n- {D1}\n")));
    lines.push(given("user", &[("agents_md.instructions", &now)]));
    lines.extend(asks("And the cakes?"));
    lines.push(said("assistant", "Those too."));
    s.save_chat(1, &lines);
    let found = s.needs_a_look(TODAY);
    let [NeedsALook::Handoff { rules, .. }] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(*rules, [lost("R2", R2)]);
    // The person takes that one back.
    let mut keep = Keep::create(&s.folder(), "Maple & Moss");
    keep.add_rule_with_id("R1", R1, false).unwrap();
    keep.save().unwrap();
    assert_eq!(s.needs_a_look(TODAY), []);
}

/// Why it broke already says that the hand-off lost it.
#[test]
fn a_rule_that_was_lost_and_then_broken_needs_one_look() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {D1}\n"));
    s.broken_in_codex(&handoff);
    assert_eq!(s.problems().len(), 1);
    let found = s.needs_a_look(TODAY);
    let [
        NeedsALook::Problem { rule_id, .. },
        NeedsALook::Handoff { rules, .. },
    ] = &found[..]
    else {
        panic!("{found:?}");
    };
    assert_eq!(rule_id, "R1");
    assert_eq!(*rules, [lost("R2", R2)]);
}

/// They went on without the rules, even a pinned one. That still counts when
/// Codex makes room.
#[test]
fn rules_left_behind_on_purpose_stay_out_of_it() {
    let mut s = Setup::new();
    s.pin("R1");
    let handoff = s.handed_over(false);
    let mut lines = s.answered(&handoff.note);
    s.save_chat(1, &lines);
    assert_eq!(s.arrivals(&handoff).len(), 1);
    assert_eq!(s.needs_a_look(TODAY), []);
    lines.push(compacted(&[you(&handoff.note)]));
    lines.extend(asks("And the cakes?"));
    lines.push(said("assistant", "Those too."));
    s.save_chat(1, &lines);
    assert_eq!(s.needs_a_look(TODAY), []);
    assert!(s.told().is_empty());
}

/// One timeline: the session in each AI, and what the note brought between
/// them.
#[test]
fn the_timeline_has_the_hand_off_between_the_two_sessions() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    s.write("AGENTS.md", &format!("- {R2}\n- {D1}\n"));
    assert_eq!(s.timeline().len(), 1, "it wasn't sent yet");
    let lines = s.answered(&handoff.note);
    s.save_chat(1, &lines[..3]);
    let session_ref = s.arrivals(&handoff)[0].session_ref;
    let between = |got| Happened::Handoff {
        mark: handoff.mark.clone(),
        from: ToolId::ClaudeCode,
        to: ToolId::Codex,
        source: Cite {
            session_ref,
            line_no: 4,
            turn: None,
        },
        note: NoteArrived::Whole,
        got,
    };
    assert_eq!(s.timeline()[1], between(None), "nobody knows yet");
    s.save_chat(1, &lines);
    let items = s.timeline();
    let tool = |item: &Happened| match item {
        Happened::Session { tool, .. } => Some(*tool),
        _ => None,
    };
    let tools: Vec<_> = items.iter().map(tool).collect();
    assert_eq!(tools, [Some(ToolId::Codex), None, Some(ToolId::ClaudeCode)]);
    let count = |arrived, of| Count {
        arrived,
        unsure: 0,
        of,
    };
    let got = Got {
        rules: count(1, 2),
        decisions: count(1, 1),
    };
    assert_eq!(items[1], between(Some(got)));

    // One from another computer is a context change like any other.
    s.database().execute("DELETE FROM handoffs", []).unwrap();
    let items = s.timeline();
    assert_eq!(items.len(), 3, "{items:?}");
    let change = grace_core::BoundaryKind::Handoff;
    assert!(
        matches!(&items[1], Happened::ContextChange { change: found, .. } if *found == change),
        "{items:?}"
    );
}

/// The project shows it, and so does the folder where the chat really was.
#[test]
fn both_folders_show_a_hand_off_that_went_astray() {
    let mut s = Setup::new();
    let handoff = s.all_handed_over();
    let mut lines = asks(&handoff.note).to_vec();
    lines.push(said("assistant", "Which menu?"));
    let other = s.at("Projects/Fern").display().to_string();
    s.save_chat_in(&other, 1, &lines);
    s.scan();
    let noon = parse_rfc3339_ms("2026-12-29T12:00:00Z").unwrap();
    for project in s.store.list_projects().unwrap() {
        let overview = overview::overview(&s.store, project.id, noon).unwrap();
        let items = overview.unwrap().items;
        let is_it = |item: &&overview::TimelineItem| matches!(item.what, Happened::Handoff { .. });
        assert_eq!(items.iter().filter(is_it).count(), 1, "{}", project.name);
    }
}

/// Which AI the button offers depends on where the person left off.
#[test]
fn a_project_knows_its_last_ai() {
    let mut s = Setup::new();
    s.save_session(1, &s.session(1, 9).you(ASKED));
    assert_eq!(s.project().last_tool, Some(ToolId::ClaudeCode));
    s.save_chat(1, &s.answered("What about the teas?"));
    assert_eq!(s.project().last_tool, Some(ToolId::Codex));
}
