//! Where Grace's hooks go (M4 Task 7): into Claude Code's settings for one
//! project, and into Codex's once for all of them.

mod common;

use common::{Fixture, NOW, Spec, ms};
use grace_core::claude_settings::{self, HookPlan};
use grace_core::codex_settings::{self, CodexHooks, HookState};
use grace_core::fixes::{self, AppliedSwitch, SwitchPlan};
use grace_core::hooks::{Hooks, Runs};
use grace_core::keep::Keep;
use grace_core::store::ProjectRow;
use grace_core::{ToolId, briefs, changes, sidecar};
use serde_json::json;
use std::fs;
use std::path::PathBuf;

const BOTH: [ToolId; 2] = [ToolId::ClaudeCode, ToolId::Codex];
const CHECKS: CodexHooks = CodexHooks {
    pre_tool_use: true,
    session_start: false,
};
const NOTES: CodexHooks = CodexHooks {
    pre_tool_use: false,
    session_start: true,
};

struct Setup {
    f: Fixture,
    hooks: Hooks,
}

/// Two projects with the same two rules, and someone's own hook in Codex.
fn setup(ais: &[ToolId]) -> Setup {
    let mut f = Fixture::new();
    for (name, id) in [("Maple & Moss", "m1"), ("Fern & Fig", "f1")] {
        let folder = f.project(name);
        let spec = Spec {
            id,
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            prompts: &[("Write the menu", 2)],
            ..Spec::default()
        };
        f.session(&folder, spec);
        let mut keep = Keep::create(&folder, name);
        keep.add_rule("Use pnpm, never npm.", false).unwrap();
        keep.add_rule("Never use yarn.", false).unwrap();
        keep.save().unwrap();
    }
    let cli = f.dir.path().join("grace-cli");
    // No system can start it: macOS would hand plain text to its shell.
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let hooks = Hooks {
        grace_home: f.dir.path().join("grace home"),
        cli: Some(cli),
        ais: ais.to_vec(),
        codex_home: f.dir.path().join(".codex"),
    };
    let s = Setup { f, hooks };
    fs::create_dir_all(&s.hooks.codex_home).unwrap();
    let theirs = json!({ "hooks": { "PreToolUse": [
        { "matcher": "Bash", "hooks": [{ "type": "command", "command": "lint.exe" }] }
    ] } });
    fs::write(s.codex_file(), format!("{theirs:#}\n")).unwrap();
    s
}

impl Setup {
    fn codex_file(&self) -> PathBuf {
        codex_settings::hooks_path(&self.hooks.codex_home)
    }

    /// What's in Codex's settings: the text, and which hooks are Grace's.
    fn codex(&self) -> (String, CodexHooks) {
        let text = fs::read_to_string(self.codex_file()).unwrap_or_default();
        let hooks = codex_settings::installed(&text);
        (text, hooks)
    }

    fn row(&self, name: &str) -> ProjectRow {
        let rows = self.f.store.list_projects().unwrap();
        rows.into_iter().find(|row| row.name == name).unwrap()
    }

    fn plan(&self, name: &str, rule: &str, on: bool) -> SwitchPlan {
        let folder = self.f.project(name);
        fixes::plan_block(&self.f.store, &self.hooks, &folder, rule, on).unwrap()
    }

    fn block(&mut self, name: &str, rule: &str, on: bool) -> AppliedSwitch {
        let folder = self.f.project(name);
        fixes::apply_block(&mut self.f.store, &self.hooks, &folder, rule, on, &[]).unwrap()
    }

    fn note(&mut self, name: &str, on: bool) -> AppliedSwitch {
        let row = self.row(name);
        briefs::apply(&mut self.f.store, &self.hooks, &row, on, &[], ms(NOW)).unwrap()
    }

    fn gets_a_note(&self, name: &str) -> bool {
        let folder = self.f.project(name);
        let on = briefs::is_on(&self.hooks.grace_home, &folder);
        let note = briefs::read(&self.hooks.grace_home, &folder).unwrap();
        assert_eq!(on, note.is_some(), "the note is there when it's on");
        on
    }

    fn undo(&mut self, made: &AppliedSwitch) {
        let (home, group) = (&self.hooks.grace_home, made.group_id.unwrap());
        changes::undo_group(&mut self.f.store, home, group).unwrap();
        briefs::refresh(&self.f.store, home, ms(NOW)).unwrap();
    }
}

fn files(plan: &SwitchPlan) -> Vec<&str> {
    plan.changes.iter().map(|one| one.file.as_str()).collect()
}

/// A block that an AI doesn't run is no block there, and the person has to
/// know.
#[test]
fn says_which_ais_run_a_projects_hooks() {
    let mut s = setup(&[ToolId::ClaudeCode]);
    let folder = s.f.project("Maple & Moss");
    let states = |runs: Vec<Runs>| -> Vec<(ToolId, HookState)> {
        runs.iter().map(|one| (one.tool, one.state)).collect()
    };
    assert_eq!(states(s.hooks.blocks(&folder).unwrap()), []);
    assert_eq!(states(s.hooks.notes(&folder).unwrap()), []);

    s.block("Maple & Moss", "R1", true);
    let claude_code = (ToolId::ClaudeCode, HookState::On);
    assert_eq!(states(s.hooks.blocks(&folder).unwrap()), [claude_code]);
    // Grace reads Codex from now on, and its settings don't have the block.
    s.hooks.ais = BOTH.to_vec();
    let off = (ToolId::Codex, HookState::Off);
    assert_eq!(states(s.hooks.blocks(&folder).unwrap()), [claude_code, off]);
    s.block("Maple & Moss", "R1", true);
    let waits = (ToolId::Codex, HookState::Waiting);
    assert_eq!(
        states(s.hooks.blocks(&folder).unwrap()),
        [claude_code, waits]
    );
    assert_eq!(states(s.hooks.notes(&folder).unwrap()), []);
    assert_eq!(
        states(s.hooks.blocks(&s.f.project("Fern & Fig")).unwrap()),
        [],
        "nothing is blocked there"
    );

    s.note("Maple & Moss", true);
    assert_eq!(
        states(s.hooks.notes(&folder).unwrap()),
        [claude_code, waits]
    );
    // Someone took Grace out of Claude Code's settings.
    fs::remove_file(claude_settings::settings_path(&folder)).unwrap();
    assert_eq!(
        states(s.hooks.blocks(&folder).unwrap()),
        [(ToolId::ClaudeCode, HookState::Off), waits]
    );
}

/// The settings alone do nothing: the program that they name has to be there.
#[test]
fn hooks_are_off_while_their_program_is_missing() {
    let mut s = setup(&BOTH);
    let folder = s.f.project("Maple & Moss");
    s.block("Maple & Moss", "R1", true);
    s.note("Maple & Moss", true);
    let states = |s: &Setup| {
        let blocks = s.hooks.blocks(&folder).unwrap();
        let notes = s.hooks.notes(&folder).unwrap();
        Vec::from_iter(blocks.iter().chain(&notes).map(|one| one.state))
    };
    let (on, waits, off) = (HookState::On, HookState::Waiting, HookState::Off);
    assert_eq!(states(&s), [on, waits, on, waits]);

    let program = sidecar::installed_cli(&s.hooks.grace_home);
    for switch in [0, 1] {
        fs::remove_file(&program).unwrap();
        assert_eq!(states(&s), [off; 4]);
        // Turning it on brings the program back, with no settings to change.
        let made = match switch {
            0 => s.block("Maple & Moss", "R1", true),
            _ => s.note("Maple & Moss", true),
        };
        assert_eq!(made.group_id, None);
        assert_eq!(states(&s), [on, waits, on, waits]);
    }
}

#[test]
fn a_block_goes_into_every_ai_that_grace_reads() {
    let s = setup(&BOTH);
    let plan = s.plan("Maple & Moss", "R1", true);
    assert_eq!(
        files(&plan),
        ["keep.toml", "settings.local.json", "hooks.json"]
    );
    assert_eq!(
        plan.summary,
        "Give R1 Grace's suggested check, and refuse calls that break it before Claude Code or Codex runs them."
    );
    assert_eq!(
        plan.changes[2].summary,
        "Add Grace's hook to Codex, to refuse tool calls that break a blocked rule. Codex has one list of hooks for all your projects, so it asks Grace before every command. That takes about a quarter of a second."
    );
    let after = &plan.changes[2].after;
    assert_eq!(codex_settings::installed(after), CHECKS);
    assert!(after.contains("lint.exe"), "{after}");

    let s = setup(&[ToolId::ClaudeCode]);
    let plan = s.plan("Maple & Moss", "R1", true);
    assert_eq!(files(&plan), ["keep.toml", "settings.local.json"]);
    assert!(plan.summary.ends_with("before Claude Code runs them."));

    let s = setup(&[ToolId::Codex]);
    let plan = s.plan("Maple & Moss", "R1", true);
    assert_eq!(files(&plan), ["keep.toml", "hooks.json"]);
    assert!(plan.summary.ends_with("before Codex runs them."));
}

/// Someone who used blocks before Grace read Codex: the block is on already,
/// and only Codex's part is missing.
#[test]
fn a_block_that_is_on_can_still_be_added_to_codex() {
    let mut s = setup(&[ToolId::ClaudeCode]);
    s.block("Maple & Moss", "R1", true);
    s.block("Maple & Moss", "R2", true);
    s.hooks.ais = BOTH.to_vec();
    assert_eq!(files(&s.plan("Maple & Moss", "R1", true)), ["hooks.json"]);
    // Turning one off is no moment to add something.
    assert_eq!(files(&s.plan("Maple & Moss", "R1", false)), ["keep.toml"]);
}

#[test]
fn codexs_entry_goes_with_the_last_block_in_any_project() {
    let mut s = setup(&BOTH);
    let before = s.codex().0;
    s.block("Maple & Moss", "R1", true);
    let with = s.codex().0;
    s.block("Maple & Moss", "R2", true);
    s.block("Fern & Fig", "R1", true);
    assert_eq!(s.codex(), (with.clone(), CHECKS));

    s.block("Maple & Moss", "R1", false);
    s.block("Maple & Moss", "R2", false);
    assert_eq!(s.codex().0, with, "Fern & Fig still has a block");
    // Also once Grace doesn't read Codex any more.
    s.hooks.ais = vec![ToolId::ClaudeCode];
    let plan = s.plan("Fern & Fig", "R1", false);
    assert_eq!(
        files(&plan),
        ["keep.toml", "settings.local.json", "hooks.json"]
    );
    assert_eq!(plan.changes[2].summary, "Take Grace's hook out of Codex");
    // Rules that Grace can't read now may still have a block.
    let keep = Keep::path_for(&s.f.project("Maple & Moss"));
    let text = fs::read_to_string(&keep).unwrap();
    fs::write(&keep, "rules = 7").unwrap();
    assert_eq!(
        files(&s.plan("Fern & Fig", "R1", false)),
        ["keep.toml", "settings.local.json"]
    );
    fs::write(&keep, text).unwrap();
    s.block("Fern & Fig", "R1", false);
    assert_eq!(s.codex(), (before, CodexHooks::default()));
}

/// A project leaves Grace's list with its last session, but its blocks stay.
#[test]
fn codexs_entry_stays_for_a_project_whose_sessions_are_gone() {
    let mut s = setup(&BOTH);
    s.block("Maple & Moss", "R1", true);
    s.block("Fern & Fig", "R1", true);
    let gone = s.row("Maple & Moss").id;
    let db = rusqlite::Connection::open(s.hooks.grace_home.join("grace.db")).unwrap();
    db.execute("DELETE FROM sessions WHERE project_id = ?1", [gone])
        .unwrap();
    s.f.store.remove_empty_projects().unwrap();
    assert_eq!(s.f.store.list_projects().unwrap().len(), 1);
    s.block("Fern & Fig", "R1", false);
    assert_eq!(s.codex().1, CHECKS, "Maple & Moss still has a block");
}

/// Codex's settings are no reason to refuse a change for Claude Code when
/// Grace doesn't read Codex.
#[test]
fn a_broken_codex_file_doesnt_matter_without_codex() {
    let mut s = setup(&[ToolId::ClaudeCode]);
    fs::write(s.codex_file(), "{ half").unwrap();
    for on in [true, false] {
        s.block("Maple & Moss", "R1", on);
        s.note("Maple & Moss", on);
    }
    assert_eq!(s.codex().0, "{ half");
}

#[test]
fn undoing_a_block_leaves_codex_what_other_blocks_need() {
    let mut s = setup(&BOTH);
    let before = s.codex().0;
    let maple = s.block("Maple & Moss", "R1", true);
    let with = s.codex().0;
    let fern = s.block("Fern & Fig", "R1", true);
    s.undo(&maple);
    assert_eq!(s.codex().0, with, "Fern & Fig still has a block");
    // It was there already when that block was turned on.
    s.undo(&fern);
    assert_eq!(s.codex(), (before.clone(), CodexHooks::default()));

    // Turning the last one off, and thinking better of it.
    s.block("Maple & Moss", "R1", true);
    let off = s.block("Maple & Moss", "R1", false);
    assert_eq!(s.codex().0, before);
    s.undo(&off);
    assert_eq!(s.codex().0, with);
}

/// The person added a hook of their own since.
#[test]
fn undo_keeps_what_someone_added_to_codexs_settings() {
    let mut s = setup(&BOTH);
    let on = s.block("Maple & Moss", "R1", true);
    let text = s.codex().0.replace("lint.exe", "lint.exe --fix");
    fs::write(s.codex_file(), text).unwrap();
    s.undo(&on);
    let (text, hooks) = s.codex();
    assert_eq!(hooks, CodexHooks::default());
    assert!(text.contains("lint.exe --fix"), "{text}");
}

#[test]
fn one_switch_brings_the_note_to_both() {
    let mut s = setup(&BOTH);
    let before = s.codex().0;
    let row = s.row("Maple & Moss");
    let plan = briefs::plan(&s.f.store, &s.hooks, &row, true).unwrap();
    assert_eq!(
        plan.summary,
        "Tell each new Claude Code and Codex session in Maple & Moss where you left off."
    );
    assert_eq!(files(&plan), ["settings.local.json", "hooks.json"]);
    assert_eq!(
        plan.changes[1].summary,
        "Add Grace's hook to Codex, to tell new sessions where you left off"
    );
    let maple = s.note("Maple & Moss", true);
    assert_eq!(s.codex().1, NOTES);
    assert!(s.gets_a_note("Maple & Moss") && !s.gets_a_note("Fern & Fig"));

    let fern = s.note("Fern & Fig", true);
    s.undo(&maple);
    assert_eq!(s.codex().1, NOTES, "Fern & Fig still has it on");
    assert!(!s.gets_a_note("Maple & Moss") && s.gets_a_note("Fern & Fig"));
    s.undo(&fern);
    assert_eq!(s.codex().0, before);
}

/// Without Claude Code no file in the project says that it's on.
#[test]
fn the_note_works_with_codex_alone() {
    let mut s = setup(&[ToolId::Codex]);
    let before = s.codex().0;
    let row = s.row("Maple & Moss");
    let plan = briefs::plan(&s.f.store, &s.hooks, &row, true).unwrap();
    assert_eq!(files(&plan), ["note-projects.txt", "hooks.json"]);
    assert_eq!(
        plan.changes[0].summary,
        "Remember that new sessions in Maple & Moss start with this note"
    );
    let maple = s.note("Maple & Moss", true);
    let fern = s.note("Fern & Fig", true);
    assert!(s.gets_a_note("Maple & Moss") && s.gets_a_note("Fern & Fig"));
    let settings = claude_settings::installed_in(&s.f.project("Maple & Moss")).unwrap();
    assert_eq!(settings, HookPlan::default());

    s.undo(&maple);
    assert!(!s.gets_a_note("Maple & Moss") && s.gets_a_note("Fern & Fig"));
    let off = s.note("Fern & Fig", false);
    assert!(!s.gets_a_note("Fern & Fig"));
    assert_eq!(s.codex().0, before);
    s.undo(&off);
    assert!(s.gets_a_note("Fern & Fig"));
    assert_eq!(s.codex().1, NOTES);
    s.undo(&fern);
    assert!(!s.gets_a_note("Fern & Fig"));
    assert_eq!(s.codex().0, before);
}

/// Both hooks are in one file, and each goes when nothing needs it.
#[test]
fn a_block_and_the_note_dont_take_each_other_out() {
    let mut s = setup(&BOTH);
    let block = s.block("Maple & Moss", "R1", true);
    let note = s.note("Fern & Fig", true);
    let both = CodexHooks {
        pre_tool_use: true,
        session_start: true,
    };
    assert_eq!(s.codex().1, both);
    s.undo(&block);
    assert_eq!(s.codex().1, NOTES);
    s.block("Maple & Moss", "R1", true);
    s.undo(&note);
    assert_eq!(s.codex().1, CHECKS);
}
