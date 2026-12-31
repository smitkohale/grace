//! The brief on start (spec §8.4): turning it on and off for one project,
//! what Grace writes after each scan, and what a new session gets.

mod common;

use common::{Fixture, NOW, Spec, ms};
use grace_core::checks::{Check, CheckKind};
use grace_core::claude_settings::{self, settings_path};
use grace_core::fixes::{self, AppliedSwitch};
use grace_core::hook::{HookInput, Reply, session_start};
use grace_core::hooks::Hooks;
use grace_core::keep::Keep;
use grace_core::resume;
use grace_core::store::{ProjectRow, Store};
use grace_core::{ToolId, briefs, changes};
use std::fs;
use std::path::{Path, PathBuf};

struct Setup {
    f: Fixture,
    folder: PathBuf,
    grace_home: PathBuf,
    /// With a stand-in for the CLI the desktop app carries.
    hooks: Hooks,
}

/// Maple & Moss, with one session from this morning.
fn setup() -> Setup {
    let mut f = Fixture::new();
    let folder = f.project("Maple & Moss");
    session(&mut f, &folder, "m1", "Make the tea menu printable");
    let grace_home = f.dir.path().join("grace home");
    let cli = f.dir.path().join("grace-cli");
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let hooks = Hooks {
        grace_home: grace_home.clone(),
        cli: Some(cli),
        ais: vec![ToolId::ClaudeCode],
        codex_home: f.dir.path().join(".codex"),
    };
    Setup {
        f,
        folder,
        grace_home,
        hooks,
    }
}

fn session(f: &mut Fixture, folder: &Path, id: &str, prompt: &str) {
    f.session(
        folder,
        Spec {
            id,
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            prompts: &[(prompt, 2)],
            ..Spec::default()
        },
    );
}

impl Setup {
    fn row(&self) -> ProjectRow {
        let path = self.folder.to_string_lossy();
        let rows = self.f.store.list_projects().unwrap();
        rows.into_iter().find(|row| row.path == path).unwrap()
    }

    fn switch(&mut self, on: bool) -> AppliedSwitch {
        let row = self.row();
        briefs::apply(&mut self.f.store, &self.hooks, &row, on, &[], ms(NOW)).unwrap()
    }

    /// What Grace's hook answers when a session starts in `folder`.
    fn starts(&self, source: &str, folder: &Path) -> Reply {
        let input = HookInput {
            session_id: "s1".into(),
            cwd: Some(folder.to_path_buf()),
            hook_event_name: "SessionStart".into(),
            source: Some(source.into()),
            ..HookInput::default()
        };
        session_start(&input, &self.grace_home)
    }

    fn brief_files(&self) -> usize {
        fs::read_dir(self.grace_home.join("briefs")).map_or(0, |found| found.count())
    }
}

#[test]
fn turning_it_on_shows_its_change_first_then_new_sessions_get_the_brief() {
    let mut s = setup();
    assert!(!briefs::is_on(&s.grace_home, &s.folder));
    let plan = briefs::plan(&s.f.store, &s.hooks, &s.row(), true).unwrap();
    assert_eq!(
        plan.summary,
        "Tell each new Claude Code session in Maple & Moss where you left off."
    );
    let files: Vec<&str> = plan.changes.iter().map(|c| c.file.as_str()).collect();
    assert_eq!(files, ["settings.local.json"]);
    assert_eq!(
        plan.changes[0].summary,
        "Add Grace's hook to Claude Code, to tell new sessions where you left off"
    );
    assert!(!settings_path(&s.folder).exists(), "nothing before the yes");
    assert_eq!(s.starts("startup", &s.folder), Reply::Allow);

    let applied = s.switch(true);
    assert!(briefs::is_on(&s.grace_home, &s.folder));
    assert_eq!(
        fs::read_to_string(settings_path(&s.folder)).unwrap(),
        plan.changes[0].after
    );
    // It works at once, without waiting for the next scan.
    let brief = resume::brief(&s.f.card("Maple & Moss"), ms(NOW));
    assert!(brief.contains("Make the tea menu printable"), "{brief}");
    let docs = s.folder.join("docs");
    fs::create_dir_all(&docs).unwrap();
    for source in ["startup", "resume", "clear"] {
        assert_eq!(s.starts(source, &docs), Reply::Context(brief.clone()));
    }
    // After a compaction only pinned rules go back, and here there are none.
    assert_eq!(s.starts("compact", &s.folder), Reply::Allow);

    // One Undo takes it all back.
    changes::undo_group(&mut s.f.store, &s.grace_home, applied.group_id.unwrap()).unwrap();
    assert!(!settings_path(&s.folder).exists());
    assert!(!briefs::is_on(&s.grace_home, &s.folder));
    briefs::refresh(&s.f.store, &s.grace_home, ms(NOW)).unwrap();
    assert_eq!(s.brief_files(), 0, "a brief nobody asked for is removed");
}

#[test]
fn each_scan_writes_it_again_only_where_it_is_on() {
    let mut s = setup();
    let fern = s.f.project("Fern");
    session(&mut s.f, &fern, "f1", "Water the fern");
    s.switch(true);
    assert_eq!(s.brief_files(), 1);

    session(&mut s.f, &s.folder.clone(), "m2", "Now add the prices");
    let later = ms("2026-12-17T15:30:00.000Z");
    briefs::refresh(&s.f.store, &s.grace_home, later).unwrap();
    let Reply::Context(brief) = s.starts("startup", &s.folder) else {
        panic!("a new session gets the brief");
    };
    assert!(brief.contains("Now add the prices"), "{brief}");
    assert!(brief.contains("written 2026-12-17 15:30 UTC"), "{brief}");
    assert_eq!(s.brief_files(), 1);
    assert_eq!(s.starts("startup", &fern), Reply::Allow);

    // A folder that's gone takes its brief with it.
    fs::remove_dir_all(&s.folder).unwrap();
    briefs::refresh(&s.f.store, &s.grace_home, later).unwrap();
    assert_eq!(s.brief_files(), 0);
}

/// The app's live check and a scan can end at the same moment.
#[test]
fn briefs_written_at_the_same_moment_dont_collide() {
    let mut s = setup();
    s.switch(true);
    let db = s.grace_home.join("grace.db");
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let store = Store::open(&db).unwrap();
                for _ in 0..25 {
                    briefs::refresh(&store, &s.grace_home, ms(NOW)).unwrap();
                }
            });
        }
    });
    assert_eq!(s.brief_files(), 1);
}

#[test]
fn it_keeps_graces_other_hooks_and_they_keep_it() {
    let mut s = setup();
    let mut keep = Keep::create(&s.folder, "Maple & Moss");
    keep.add_rule("Use pnpm, never npm.", true).unwrap();
    let npm = Check {
        kind: CheckKind::BashForbid {
            pattern: r"\bnpm\b".into(),
        },
        block: false,
    };
    keep.set_check("R1", Some(&npm)).unwrap();
    keep.save().unwrap();
    let hooks = |s: &Setup| claude_settings::installed_in(&s.folder).unwrap();
    let block = |s: &mut Setup, on: bool| {
        fixes::apply_block(&mut s.f.store, &s.hooks, &s.folder, "R1", on, &[]).unwrap()
    };

    let brief = s.switch(true);
    let blocked = block(&mut s, true);
    assert!(hooks(&s).session_start_brief, "a block keeps the brief");
    assert_eq!(hooks(&s).pre_tool_use.as_deref(), Some("Bash|PowerShell"));

    // Undoing the older change takes out only its own part.
    changes::undo_group(&mut s.f.store, &s.grace_home, brief.group_id.unwrap()).unwrap();
    assert!(!hooks(&s).session_start_brief);
    assert_eq!(hooks(&s).pre_tool_use.as_deref(), Some("Bash|PowerShell"));

    s.switch(true);
    let off = s.switch(false);
    assert!(!hooks(&s).session_start_brief);
    assert!(hooks(&s).pre_tool_use.is_some(), "the block stays");
    assert_eq!(s.brief_files(), 0);
    // Undoing "off" turns it on again.
    changes::undo_group(&mut s.f.store, &s.grace_home, off.group_id.unwrap()).unwrap();
    assert!(hooks(&s).session_start_brief);
    changes::undo_group(&mut s.f.store, &s.grace_home, blocked.group_id.unwrap()).unwrap();
    assert!(
        hooks(&s).session_start_brief,
        "undoing a block keeps the brief"
    );
    assert_eq!(hooks(&s).pre_tool_use, None);
}

#[test]
fn turning_it_on_twice_changes_nothing_and_it_needs_graces_program() {
    let mut s = setup();
    s.switch(true);
    assert_eq!(s.switch(true).group_id, None);

    let mut other = setup();
    other.hooks.cli = None;
    let plan = |on| briefs::plan(&other.f.store, &other.hooks, &other.row(), on);
    let err = plan(true).unwrap_err();
    assert!(
        err.to_string().contains("isn't on this computer yet"),
        "{err}"
    );
    // Turning it off never needs the program.
    assert!(plan(false).is_ok());
}
