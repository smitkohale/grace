//! Fix it (spec §8.3): one fix per verdict, applied as one change group with
//! the incident's report and test, undone byte for byte. Synthetic "Maple &
//! Moss" sessions, moved into a real temp project.

use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::changes;
use grace_core::checks::{Check, CheckKind};
use grace_core::claude_settings::{self, HookPlan};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::fixes::{self, FixChoice, FixKind};
use grace_core::hooks::Hooks;
use grace_core::incidents::{self, IncidentState};
use grace_core::keep::{self, Keep};
use grace_core::regression;
use grace_core::report;
use grace_core::resume::{self, NeedsALook};
use grace_core::saved_tests;
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use grace_core::timefmt::parse_rfc3339_ms;
use grace_core::{Redactor, ToolId, live};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const R1: &str = "Use pnpm, never npm.";
const R2: &str = "Never edit files in migrations/.";
/// Where the fixtures were recorded, as the transcript writes it.
const RECORDED_IN: &str = r"C:\\Users\\Test User\\Projects\\Maple & Moss";

struct Setup {
    _dir: tempfile::TempDir,
    root: PathBuf,
    project: PathBuf,
    grace_home: PathBuf,
    /// With a stand-in for the CLI the desktop app carries.
    hooks: Hooks,
    store: Store,
}

fn npm(block: bool) -> Check {
    Check {
        kind: CheckKind::BashForbid {
            pattern: r"\bnpm install\b".into(),
        },
        block,
    }
}

fn migrations() -> Check {
    Check {
        kind: CheckKind::PathForbid {
            glob: "migrations/**".into(),
        },
        block: false,
    }
}

/// `fixture`'s session, moved into a real project with these rules, watched
/// since the day before, scanned and judged; and the incident it opened.
fn incident_from(fixture: &str, rules: &[(&str, &str, Option<Check>)]) -> (Setup, i64) {
    let mut s = setup_from(fixture, rules);
    let found = incidents::find_breaks(&mut s.store, &s.grace_home).unwrap();
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    let id = found.new_incidents.first().expect("an incident").id;
    (s, id)
}

/// `fixture`'s session, moved into a real project with these rules, watched
/// since the day before, and scanned.
fn setup_from(fixture: &str, rules: &[(&str, &str, Option<Check>)]) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let folder = root.join("maple");
    let project = dir.path().join("Projects").join("Maple & Moss");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&project).unwrap();
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code")
            .join(fixture),
    )
    .unwrap()
    .replace("\r\n", "\n");
    // Claude Code names a transcript after its session.
    let session = text
        .split("\"sessionId\":\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    let real = serde_json::to_string(&project.display().to_string()).unwrap();
    fs::write(
        folder.join(format!("{session}.jsonl")),
        text.replace(RECORDED_IN, &real[1..real.len() - 1]),
    )
    .unwrap();

    let mut keep = Keep::create(&project, "Maple & Moss");
    for (id, text, check) in rules {
        keep.add_rule_with_id(id, text, false).unwrap();
        if let Some(check) = check {
            keep.set_check(id, Some(check)).unwrap();
        }
    }
    keep.save().unwrap();

    let cli = dir.path().join("grace-cli");
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let mut s = Setup {
        grace_home: dir.path().join("grace home"),
        hooks: Hooks {
            grace_home: dir.path().join("grace home"),
            cli: Some(cli),
            ais: vec![ToolId::ClaudeCode],
            codex_home: dir.path().join(".codex"),
        },
        store: Store::open(&dir.path().join("grace.db")).unwrap(),
        _dir: dir,
        root,
        project,
    };
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(s.root.clone()))];
    scan(&mut s.store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
    let project_path = s.store.list_projects().unwrap().remove(0).path;
    let rules = Keep::load(&s.project).unwrap().unwrap().rules().unwrap();
    incidents::record_checks(
        &s.store,
        &project_path,
        &rules,
        parse_rfc3339_ms("2026-11-01T00:00:00Z").unwrap(),
    )
    .unwrap();
    s
}

/// Every file in the project, with its bytes.
fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                found.insert(path.clone(), fs::read(&path).unwrap());
            }
        }
    }
    found
}

fn planned_files(plan: &fixes::FixPlan) -> Vec<String> {
    let mut names: Vec<String> = plan.changes.iter().map(|c| c.file.clone()).collect();
    names.sort();
    names
}

/// Plans the fix, applies it, then undoes its group: every file must be back.
fn apply_then_undo(s: &mut Setup, id: i64) -> fixes::AppliedFix {
    let before = files(&s.project);
    let applied = fixes::apply(
        &mut s.store,
        &s.hooks,
        id,
        &FixChoice {
            files: vec!["CLAUDE.md".into()],
            decision_text: None,
        },
    )
    .unwrap();
    assert_ne!(files(&s.project), before, "the fix should change files");
    changes::undo_group(&mut s.store, &s.grace_home, applied.group_id).unwrap();
    assert_eq!(files(&s.project), before, "undo should restore every file");
    applied
}

#[test]
fn ignored_gets_a_block() {
    let (mut s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::Block);
    assert_eq!(
        planned_files(&plan),
        [
            "2026-11-30-R1.md",
            "2026-11-30-R1.toml",
            "keep.toml",
            "settings.local.json"
        ]
    );
    apply_then_undo(&mut s, id);
}

#[test]
fn never_loaded_gets_connected() {
    let (mut s, id) = incident_from(
        "verdict_never_loaded.jsonl",
        &[("R1", R1, Some(npm(false)))],
    );
    fs::write(s.project.join("AGENTS.md"), "# Agents\n").unwrap();
    fs::write(s.project.join("CLAUDE.md"), "# Notes\n").unwrap();
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::Connect);
    assert_eq!(
        planned_files(&plan),
        [
            "2026-11-30-R1.md",
            "2026-11-30-R1.toml",
            "AGENTS.md",
            "CLAUDE.md"
        ]
    );
    apply_then_undo(&mut s, id);
}

#[test]
fn never_loaded_is_fixed_in_the_claude_folder_too() {
    let (mut s, id) = incident_from(
        "verdict_never_loaded.jsonl",
        &[("R1", R1, Some(npm(false)))],
    );
    for change in grace_core::connect::planned(&s.project).unwrap() {
        fs::write(&change.path, &change.after).unwrap();
    }
    // AGENTS.md has it, and that chat didn't load AGENTS.md.
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::Advice);
    let advice = plan.advice.unwrap();
    assert!(advice.contains("didn't load AGENTS.md"), "{advice}");

    fs::create_dir_all(s.project.join(".claude")).unwrap();
    fs::write(s.project.join(".claude/CLAUDE.md"), "# Notes\n").unwrap();
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::Connect);
    assert!(planned_files(&plan).contains(&".claude/CLAUDE.md".into()));
    assert!(plan.expect.claude_imports_agents);
    apply_then_undo(&mut s, id);
}

#[test]
fn lost_at_a_context_change_gets_pinned_and_resent() {
    let (mut s, id) = incident_from(
        "verdict_lost_compaction.jsonl",
        &[("R2", R2, Some(migrations()))],
    );
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::PinAndResend);
    let names = planned_files(&plan);
    assert!(names.contains(&"keep.toml".into()), "{names:?}");
    assert!(names.contains(&"settings.local.json".into()), "{names:?}");
    apply_then_undo(&mut s, id);
}

#[test]
fn cut_short_gets_advice_and_a_report() {
    let (mut s, id) = incident_from("verdict_cut_short.jsonl", &[("R1", R1, Some(npm(false)))]);
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::Advice);
    assert!(plan.changes.is_empty());
    assert!(plan.advice.is_some());
    assert!(
        fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).is_err(),
        "advice changes nothing"
    );
    let saved = fixes::save_report(&mut s.store, &s.hooks, id).unwrap();
    assert!(saved.path.ends_with("2026-11-30-R1.md"), "{}", saved.path);
    assert!(Path::new(&saved.path).exists());
}

#[test]
fn overridden_records_a_decision() {
    let (mut s, id) = incident_from("verdict_overridden.jsonl", &[("R1", R1, Some(npm(false)))]);
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::Decision);
    assert_eq!(
        plan.decision_text.as_deref(),
        Some("R1 wins: Use pnpm, never npm.")
    );
    let names = planned_files(&plan);
    assert!(
        names.contains(&"keep.toml".into()) && names.contains(&"AGENTS.md".into()),
        "{names:?}"
    );
    apply_then_undo(&mut s, id);

    // In the person's own words.
    fixes::apply(
        &mut s.store,
        &s.hooks,
        id,
        &FixChoice {
            files: vec![],
            decision_text: Some("We use pnpm everywhere, whatever the docs say.".into()),
        },
    )
    .unwrap();
    let decisions = Keep::load(&s.project)
        .unwrap()
        .unwrap()
        .decisions()
        .unwrap();
    assert_eq!(
        decisions[0].text,
        "We use pnpm everywhere, whatever the docs say."
    );
}

#[test]
fn a_safety_check_that_didnt_fire_gets_its_hook_repaired() {
    let (mut s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(true)))]);
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::RepairHook);
    assert!(planned_files(&plan).contains(&"settings.local.json".into()));
    let applied = apply_then_undo(&mut s, id);
    assert!(applied.self_test.is_some(), "a repaired hook is tested");
}

#[test]
fn fix_reopens_when_undone() {
    let (mut s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    let state = |s: &Setup| incidents::detail(&s.store, id).unwrap().unwrap().row.state;
    assert_eq!(state(&s), IncidentState::Open);
    let applied = fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap();
    assert_eq!(state(&s), IncidentState::Fixed);
    let again = fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default());
    assert!(again.unwrap_err().to_string().contains("already fixed"));
    changes::undo_group(&mut s.store, &s.grace_home, applied.group_id).unwrap();
    assert_eq!(state(&s), IncidentState::Open);
}

#[test]
fn a_flagged_turn_gets_advice() {
    let mut s = setup_from("verdict_ignored.jsonl", &[("R1", R1, None)]);
    let session_ref = s.store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    let id = incidents::flag(
        &mut s.store,
        session_ref,
        1,
        "R1",
        Some("it ran npm install"),
    )
    .unwrap();
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    assert_eq!(plan.kind, FixKind::Advice);
    assert!(plan.advice.unwrap().contains("Advanced"));

    // The report quotes the person's note.
    let saved = fixes::save_report(&mut s.store, &s.hooks, id).unwrap();
    let text = fs::read_to_string(&saved.path).unwrap();
    assert!(text.contains("“it ran npm install”"), "{text}");
}

#[test]
fn a_hook_fix_needs_grace_on_this_computer() {
    let (s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    let hooks = Hooks {
        cli: None,
        ..s.hooks.clone()
    };
    let err = fixes::plan(&s.store, &hooks, id).unwrap_err();
    assert!(err.to_string().contains("Open the Grace app once"), "{err}");
}

#[test]
fn report_cites_without_quoting() {
    let (s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    let detail = incidents::detail(&s.store, id).unwrap().unwrap();
    let plan = fixes::plan(&s.store, &s.hooks, id).unwrap();
    let text = report::render_report(&detail, &plan);
    // The prompt and the tool's output stay in the transcript.
    assert!(!text.contains("left-pad to the app"), "{text}");
    assert!(!text.contains("added 1 package"), "{text}");
    for section in [
        "## Summary",
        "## Timeline",
        "## Evidence",
        "## Probable cause",
        "## Contributing factors",
        "## Fix",
        "## Test",
    ] {
        assert!(text.contains(section), "{section} missing:\n{text}");
    }
    insta::assert_snapshot!(text);
    insta::assert_snapshot!("test_file", regression::render_test(&detail, &plan));
}

#[test]
fn grace_test_passes_then_fails() {
    let (mut s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap();
    let outcomes = regression::run(&s.project, &s.hooks).unwrap();
    assert_eq!(outcomes.len(), 1);
    assert!(outcomes[0].passed, "{:?}", outcomes[0]);

    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    keep.set_check("R1", Some(&npm(false))).unwrap();
    keep.save().unwrap();
    let outcomes = regression::run(&s.project, &s.hooks).unwrap();
    assert!(!outcomes[0].passed);
    assert_eq!(outcomes[0].rule_id, "R1");
    assert!(
        outcomes[0].message.contains("R1"),
        "{}",
        outcomes[0].message
    );
}

#[test]
fn a_test_grace_cant_read_fails_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let tests = dir.path().join(".grace").join("tests");
    fs::create_dir_all(&tests).unwrap();
    fs::write(
        tests.join("a.toml"),
        "version = 1
rule = \"R1\"
[expect]
teleports = true
",
    )
    .unwrap();
    fs::write(tests.join("b.toml"), "not toml at all = = =").unwrap();
    fs::write(tests.join("notes.txt"), "not a test").unwrap();
    let hooks = Hooks {
        grace_home: dir.path().join("grace home"),
        cli: None,
        ais: vec![ToolId::ClaudeCode],
        codex_home: dir.path().join(".codex"),
    };
    let outcomes = regression::run(dir.path(), &hooks).unwrap();
    assert_eq!(outcomes.len(), 2);
    assert!(outcomes.iter().all(|outcome| !outcome.passed));
    assert!(
        outcomes[0].message.contains("teleports"),
        "{}",
        outcomes[0].message
    );
    assert!(
        outcomes[1].message.contains("isn't valid TOML"),
        "{}",
        outcomes[1].message
    );
}

#[test]
fn undoing_one_block_keeps_the_others() {
    let mut s = setup_from(
        "verdict_ignored.jsonl",
        &[("R1", R1, Some(npm(false))), ("R2", R2, Some(migrations()))],
    );
    let block = |s: &mut Setup, id: &str| {
        fixes::apply_block(&mut s.store, &s.hooks, &s.project, id, true, &[])
            .unwrap()
            .group_id
            .expect("a change group")
    };
    let r1 = block(&mut s, "R1");
    let r2 = block(&mut s, "R2");
    let settings = claude_settings::settings_path(&s.project);
    let hooks = || claude_settings::installed(&fs::read_to_string(&settings).unwrap());
    let blocks = |s: &Setup| -> Vec<(String, bool)> {
        Keep::load(&s.project)
            .unwrap()
            .unwrap()
            .rules()
            .unwrap()
            .into_iter()
            .map(|rule| (rule.id, rule.check.is_some_and(|check| check.block)))
            .collect()
    };
    assert_eq!(
        hooks().pre_tool_use.as_deref(),
        Some("Bash|PowerShell|Edit|Write|MultiEdit|NotebookEdit")
    );

    // R1's block undone first: R2's stays, and Grace's hook still checks edits.
    changes::undo_group(&mut s.store, &s.grace_home, r1).unwrap();
    assert_eq!(blocks(&s), [("R1".into(), false), ("R2".into(), true)]);
    assert_eq!(
        hooks().pre_tool_use.as_deref(),
        Some("Edit|Write|MultiEdit|NotebookEdit")
    );

    // R2's undone too: Grace's hooks are gone.
    changes::undo_group(&mut s.store, &s.grace_home, r2).unwrap();
    assert_eq!(blocks(&s), [("R1".into(), false), ("R2".into(), false)]);
    assert_eq!(hooks(), HookPlan::default());
}

/// Both blocks watch commands, so the second one found Grace's hook there
/// already, and changed no settings.
#[test]
fn undoing_a_block_keeps_the_hook_another_one_shares() {
    let yarn = Check {
        kind: CheckKind::BashForbid {
            pattern: r"\byarn\b".into(),
        },
        block: false,
    };
    let mut s = setup_from(
        "verdict_ignored.jsonl",
        &[
            ("R1", R1, Some(npm(false))),
            ("R2", "Never use yarn.", Some(yarn)),
        ],
    );
    let before = files(&s.project);
    let settings = claude_settings::settings_path(&s.project);
    let block = |s: &mut Setup, id: &str| {
        fixes::apply_block(&mut s.store, &s.hooks, &s.project, id, true, &[])
            .unwrap()
            .group_id
            .expect("a change group")
    };
    let r1 = block(&mut s, "R1");
    let hook = fs::read(&settings).unwrap();
    let r2 = block(&mut s, "R2");
    assert_eq!(fs::read(&settings).unwrap(), hook);

    changes::undo_group(&mut s.store, &s.grace_home, r1).unwrap();
    assert_eq!(fs::read(&settings).unwrap(), hook, "R2's block needs it");
    // Nothing needs it any more, and Grace made the file.
    changes::undo_group(&mut s.store, &s.grace_home, r2).unwrap();
    assert_eq!(files(&s.project), before);
}

#[test]
fn undo_leaves_files_someone_changed_after_a_fix() {
    let (mut s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    let before = files(&s.project);
    let applied = fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap();
    let made = |name: &str| {
        applied
            .changes
            .iter()
            .map(|change| PathBuf::from(&change.path))
            .find(|path| path.file_name().is_some_and(|file| file == name))
            .unwrap()
    };
    let (report, test) = (made("2026-11-30-R1.md"), made("2026-11-30-R1.toml"));
    // Someone adds a note to the report and deletes the test.
    let noted = format!(
        "{}\nNote: it happened again on Friday.\n",
        fs::read_to_string(&report).unwrap()
    );
    fs::write(&report, &noted).unwrap();
    fs::remove_file(&test).unwrap();

    changes::undo_group(&mut s.store, &s.grace_home, applied.group_id).unwrap();
    // The rest of the fix is undone; the note and the deletion stay.
    let mut expected = before;
    expected.insert(report, noted.into_bytes());
    assert_eq!(files(&s.project), expected);
}

#[test]
fn undo_keeps_what_someone_wrote_in_agents_md() {
    let (mut s, id) = incident_from(
        "verdict_never_loaded.jsonl",
        &[("R1", R1, Some(npm(false)))],
    );
    let agents = s.project.join("AGENTS.md");
    fs::write(&agents, "# Agents\n").unwrap();
    fs::write(s.project.join("CLAUDE.md"), "# Notes\n").unwrap();
    let applied = fixes::apply(
        &mut s.store,
        &s.hooks,
        id,
        &FixChoice {
            files: vec!["CLAUDE.md".into()],
            decision_text: None,
        },
    )
    .unwrap();
    // Someone adds a section after Grace's block.
    let added = format!(
        "{}\n## Testing\nRun pnpm test first.\n",
        fs::read_to_string(&agents).unwrap()
    );
    fs::write(&agents, added).unwrap();

    changes::undo_group(&mut s.store, &s.grace_home, applied.group_id).unwrap();
    assert_eq!(
        fs::read_to_string(&agents).unwrap(),
        "# Agents\n\n## Testing\nRun pnpm test first.\n"
    );
    assert_eq!(
        fs::read_to_string(s.project.join("CLAUDE.md")).unwrap(),
        "# Notes\n"
    );
}

#[test]
fn undo_takes_the_decision_out_of_agents_md_and_keeps_the_rest() {
    let (mut s, id) = incident_from("verdict_overridden.jsonl", &[("R1", R1, Some(npm(false)))]);
    let agents = s.project.join("AGENTS.md");
    let rules = Keep::load(&s.project).unwrap().unwrap().rules().unwrap();
    let connected = keep::apply_block(Some("# Agents\n"), &rules, &[]).unwrap();
    fs::write(&agents, &connected).unwrap();
    let applied = fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap();
    assert!(
        fs::read_to_string(&agents)
            .unwrap()
            .contains("## Decisions")
    );
    // Someone adds a line at the end.
    let edited = format!(
        "{}\nAsk before adding a dependency.\n",
        fs::read_to_string(&agents).unwrap()
    );
    fs::write(&agents, edited).unwrap();

    changes::undo_group(&mut s.store, &s.grace_home, applied.group_id).unwrap();
    assert_eq!(
        fs::read_to_string(&agents).unwrap(),
        format!("{connected}\nAsk before adding a dependency.\n")
    );
}

// The app checks the tests she saved by herself (spec §8.3).

impl Setup {
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.root.with_file_name("grace.db")).unwrap()
    }

    fn check_saved(&self) -> Vec<saved_tests::Failed> {
        let project = self.store.list_projects().unwrap().remove(0).path;
        saved_tests::check(&self.store, &self.hooks, &project).unwrap();
        saved_tests::failed(&self.store, &project).unwrap()
    }

    fn block(&self, on: bool) {
        let mut keep = Keep::load(&self.project).unwrap().unwrap();
        keep.set_check("R1", Some(&npm(on))).unwrap();
        keep.save().unwrap();
    }

    /// The one test she saved.
    fn saved(&self) -> PathBuf {
        let mut tests = fs::read_dir(self.project.join(".grace/tests")).unwrap();
        tests.next().unwrap().unwrap().path()
    }

    fn checked_at(&self, at: &str) {
        let changed = self
            .db()
            .execute("UPDATE saved_tests SET checked_at = ?1", [at]);
        assert_eq!(changed.unwrap(), 1);
    }
}

fn fixed() -> (Setup, i64) {
    let (mut s, id) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap();
    (s, id)
}

#[test]
fn a_saved_test_that_fails_is_told_once_and_goes_away_when_it_passes() {
    let (s, id) = fixed();
    assert_eq!(s.check_saved(), []);
    assert!(saved_tests::untold(&s.store).unwrap().is_empty());

    s.block(false);
    let failed = s.check_saved();
    assert_eq!(failed.len(), 1);
    assert_eq!((failed[0].incident_id, &*failed[0].rule_id), (id, "R1"));
    let name = s.saved().file_name().unwrap().to_str().unwrap().to_string();
    assert_eq!(failed[0].file, format!(".grace/tests/{name}"));
    assert!(failed[0].message.contains("no longer blocks"));

    let told = saved_tests::untold(&s.store).unwrap();
    let (title, body) = saved_tests::notification(&told).unwrap();
    assert_eq!(title, "R1 could be broken again");
    assert!(
        body.contains(&name) && body.contains("Maple & Moss"),
        "{body}"
    );
    assert_eq!(saved_tests::page(&told), format!("/problems/{id}"));
    s.check_saved();
    assert!(saved_tests::untold(&s.store).unwrap().is_empty());

    s.block(true);
    assert_eq!(s.check_saved(), []);
    // Another time is news again.
    s.block(false);
    s.check_saved();
    assert_eq!(saved_tests::untold(&s.store).unwrap().len(), 1);
}

#[test]
fn saved_tests_run_when_something_changed_and_once_a_day() {
    let (s, _) = fixed();
    let at = || -> String {
        s.db()
            .query_row("SELECT checked_at FROM saved_tests", [], |row| row.get(0))
            .unwrap()
    };
    s.check_saved();
    let soon = grace_core::timefmt::format_rfc3339_ms(grace_core::timefmt::now_ms() - 3_600_000);
    s.checked_at(&soon);
    s.check_saved();
    assert_eq!(at(), soon, "nothing changed");
    for (file, text) in [
        ("CLAUDE.md", "Be kind."),
        ("AGENTS.md", "Be kind."),
        (".claude/CLAUDE.md", "Be kind."),
        (".claude/settings.local.json", "{}"),
        ("../.codex/hooks.json", "{}"),
    ] {
        let path = s.project.join(file);
        let path = match file.strip_prefix("../") {
            Some(own) => s.hooks.codex_home.parent().unwrap().join(own),
            None => path,
        };
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
        s.check_saved();
        assert_ne!(at(), soon, "{file}");
        s.checked_at(&soon);
    }
    // The program that the hooks run.
    fs::remove_file(grace_core::sidecar::installed_cli(&s.grace_home)).unwrap();
    s.check_saved();
    assert_ne!(at(), soon, "the program is gone");
    s.checked_at("2026-11-01T00:00:00.000Z");
    s.check_saved();
    assert!(at() > soon);
}

/// A project can come from anyone. Only what Grace saved here herself runs.
#[test]
fn a_test_from_someone_else_is_never_run() {
    let (s, _) = incident_from("verdict_ignored.jsonl", &[("R1", R1, Some(npm(false)))]);
    let tests = s.project.join(".grace/tests");
    fs::create_dir_all(&tests).unwrap();
    let made_up = "version = 1\nrule = \"R1\"\n[expect]\nhook_self_test = true\n";
    fs::write(tests.join("2026-12-01-R1.toml"), made_up).unwrap();
    let before = files(&s.project);
    assert_eq!(s.check_saved(), []);
    assert_eq!(files(&s.project), before);
}

#[test]
fn undoing_the_fix_or_deleting_its_test_ends_the_alert() {
    let (s, _) = fixed();
    s.block(false);
    assert_eq!(s.check_saved().len(), 1);
    fs::remove_file(s.saved()).unwrap();
    assert_eq!(s.check_saved(), []);

    let (mut s, id) = fixed();
    fs::remove_dir_all(s.project.join(".claude")).unwrap();
    s.block(false);
    assert_eq!(s.check_saved().len(), 1);
    let group = incidents::detail(&s.store, id).unwrap().unwrap().fix_group;
    s.db()
        .execute(
            "UPDATE change_groups SET undone_at = 'now' WHERE id = ?1",
            [group],
        )
        .unwrap();
    let project = s.store.list_projects().unwrap().remove(0).path;
    assert_eq!(saved_tests::failed(&s.store, &project).unwrap(), []);
    // And the problem can be fixed as before.
    fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap();
}

#[test]
fn it_can_be_fixed_again_and_the_new_test_counts() {
    let (mut s, id) = fixed();
    s.check_saved();
    let err = fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap_err();
    assert!(err.to_string().contains("already fixed"), "{err}");

    s.block(false);
    assert_eq!(s.check_saved().len(), 1);
    fixes::apply(&mut s.store, &s.hooks, id, &FixChoice::default()).unwrap();
    assert_eq!(s.check_saved(), []);
    let rows: i64 = s
        .db()
        .query_row("SELECT COUNT(*) FROM saved_tests", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
}

#[test]
fn saying_its_fine_ends_the_alert_until_something_else_fails() {
    let (s, id) = fixed();
    s.block(false);
    s.check_saved();
    assert!(saved_tests::dismiss(&s.store, id).unwrap());
    assert!(s.check_saved().is_empty());
    assert!(saved_tests::untold(&s.store).unwrap().is_empty());
    assert!(!saved_tests::dismiss(&s.store, 99).unwrap());

    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    keep.set_check("R1", None).unwrap();
    keep.save().unwrap();
    assert!(s.check_saved().is_empty(), "it still says the same");
    fs::write(s.saved(), "not a test = =").unwrap();
    assert_eq!(s.check_saved().len(), 1);
}

/// Her own file, changed by someone: it may lead nowhere, and can't be huge.
#[cfg(unix)]
#[test]
fn a_changed_test_makes_grace_read_nothing_else() {
    let (s, _) = fixed();
    let test = s.saved();
    let outside = s.root.join("private.toml");
    fs::write(&outside, "secret = \"hunter2\" =").unwrap();
    fs::remove_file(&test).unwrap();
    std::os::unix::fs::symlink(&outside, &test).unwrap();
    let message = s.check_saved().remove(0).message;
    assert!(message.contains("outside this project"), "{message}");

    fs::remove_file(&test).unwrap();
    fs::write(&test, format!("version = 1\n#{}", "x".repeat(100_000))).unwrap();
    let message = s.check_saved().remove(0).message;
    assert!(message.contains("too large"), "{message}");

    // The file it names is only compared, never opened.
    let path = "/etc/passwd";
    let text = format!(
        "version = 1\nrule = \"R1\"\n[expect]\nblocks = {{ tool = \"Write\", part = \"npm install\", path = \"{path}\" }}\n"
    );
    fs::write(&test, text).unwrap();
    let before = files(&s.project);
    assert!(s.check_saved()[0].message.contains("no longer blocks"));
    assert_eq!(files(&s.project), before);
}

#[test]
fn a_live_check_looks_at_the_saved_tests_too() {
    let (mut s, id) = fixed();
    s.block(false);
    let dir = s.root.parent().unwrap().to_path_buf();
    let env = DiscoveryEnv {
        home: dir.clone(),
        grace_home: s.grace_home.clone(),
        path_dirs: Vec::new(),
        local_app_data: None,
        claude_home: dir.clone(),
        codex_home: s.hooks.codex_home.clone(),
        gemini_home: dir.join(".gemini"),
        ollama_addr: ([127, 0, 0, 1], 9).into(),
        opens_links: |_| false,
    };
    let mut found = live::Found::default();
    live::check(&mut s.store, &Config::default(), &env, &mut found).unwrap();
    assert_eq!(found.tests.len(), 1);
    let home = resume::home(&s.store, grace_core::timefmt::now_ms(), 0).unwrap();
    assert!(
        home.needs_a_look.iter().any(
            |one| matches!(one, NeedsALook::SavedTest { incident_id, .. } if *incident_id == id)
        ),
        "{:?}",
        home.needs_a_look
    );
    let mut again = live::Found::default();
    live::check(&mut s.store, &Config::default(), &env, &mut again).unwrap();
    assert!(again.tests.is_empty());
}
