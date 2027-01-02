//! Safe stop in a project (spec §8.8): the switch, the hooks, what an AI can
//! ask for, and what it reads after going back. On throwaway repositories
//! only.

mod common;

use common::{Fixture, NOW, Spec, ms};
use grace_core::checkpoints::{self, Reason, Stop};
use grace_core::codex_settings::{HookState, hooks_path};
use grace_core::hook::HookInput;
use grace_core::hooks::Hooks;
use grace_core::safe_stop::{self, Applied, Event, Kind};
use grace_core::store::{ProjectRow, Store};
use grace_core::{ToolId, changes, claude_settings};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};
use std::time::{Duration, Instant};

const DAY: i64 = 24 * 60 * 60 * 1000;
const PLENTY: Duration = Duration::from_secs(30);

/// Hooks have 2 seconds for real. Tests that run one have the computer to
/// themselves, or they'd measure the git of all the others.
static COMPUTER: RwLock<()> = RwLock::new(());

#[allow(dead_code)] // Only held.
enum Turn {
    Shared(RwLockReadGuard<'static, ()>),
    Alone(RwLockWriteGuard<'static, ()>),
}

struct Setup {
    _turn: Turn,
    f: Fixture,
    folder: PathBuf,
    hooks: Hooks,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Sam", "-c", "user.email=sam@example.com"])
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join("no-such-settings"))
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "git {args:?}: {said}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A project in a repository of its own, with one chat from this morning.
fn project(f: &mut Fixture, name: &str) -> PathBuf {
    let folder = f.project(name);
    git(&folder, &["init", "-q", "-b", "main"]);
    // Claude Code adds its settings file to what a person's git ignores.
    git(&folder, &["config", "core.excludesFile", ""]);
    fs::write(folder.join("menu.txt"), "tea\n").unwrap();
    git(&folder, &["add", "-A"]);
    git(&folder, &["commit", "-q", "-m", "Start"]);
    f.session(
        &folder,
        Spec {
            id: name,
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            prompts: &[("Make the tea menu printable", 2)],
            ..Spec::default()
        },
    );
    folder
}

fn setup() -> Setup {
    let turn = COMPUTER.read().unwrap_or_else(PoisonError::into_inner);
    setup_in(Turn::Shared(turn))
}

/// For a test that runs a hook.
fn setup_alone() -> Setup {
    let turn = COMPUTER.write().unwrap_or_else(PoisonError::into_inner);
    setup_in(Turn::Alone(turn))
}

fn setup_in(turn: Turn) -> Setup {
    let mut f = Fixture::new();
    let folder = project(&mut f, "Maple & Moss");
    let cli = f.dir.path().join("grace-cli");
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let codex_home = f.dir.path().join(".codex");
    fs::create_dir(&codex_home).unwrap();
    let hooks = Hooks {
        grace_home: f.dir.path().join("grace home"),
        cli: Some(cli),
        ais: vec![ToolId::ClaudeCode, ToolId::Codex],
        codex_home,
    };
    Setup {
        _turn: turn,
        f,
        folder,
        hooks,
    }
}

impl Setup {
    fn home(&self) -> &Path {
        &self.hooks.grace_home
    }

    fn row(&self, folder: &Path) -> ProjectRow {
        let path = folder.to_string_lossy();
        let rows = self.f.store.list_projects().unwrap();
        rows.into_iter().find(|row| row.path == path).unwrap()
    }

    fn switch_in(&mut self, folder: &Path, on: bool) -> Applied {
        let row = self.row(folder);
        safe_stop::apply(&mut self.f.store, &self.hooks, &row, on, &[], ms(NOW)).unwrap()
    }

    fn switch(&mut self, on: bool) -> Applied {
        self.switch_in(&self.folder.clone(), on)
    }

    fn undo(&mut self, made: &Applied) {
        let group = made.switch.group_id.unwrap();
        changes::undo_group(&mut self.f.store, &self.hooks.grace_home, group).unwrap();
    }

    fn claude(&self) -> String {
        fs::read_to_string(claude_settings::settings_path(&self.folder)).unwrap_or_default()
    }

    fn codex(&self) -> String {
        fs::read_to_string(hooks_path(&self.hooks.codex_home)).unwrap_or_default()
    }

    fn is_on(&self) -> bool {
        safe_stop::is_on(self.home(), &self.folder)
    }

    fn state(&self) -> safe_stop::State {
        safe_stop::state(&self.hooks, &self.folder, ms(NOW)).unwrap()
    }

    fn input(&self, cwd: &Path) -> HookInput {
        HookInput {
            session_id: "s1".into(),
            cwd: Some(cwd.to_path_buf()),
            ..HookInput::default()
        }
    }

    fn starts(&self, source: &str) {
        let input = HookInput {
            source: Some(source.into()),
            ..self.input(&self.folder)
        };
        let said = safe_stop::hook(
            ToolId::ClaudeCode,
            Event::SessionStart,
            input,
            self.home(),
            Instant::now(),
        );
        assert_eq!(said, None);
    }

    fn runs_in(&self, cwd: &Path, command: &str, wait: Duration) {
        let input = HookInput {
            tool_name: Some("Bash".into()),
            tool_input: json!({ "command": command }),
            tool_use_id: Some("call-1".into()),
            ..self.input(cwd)
        };
        // As if that much of the time was left.
        let started = Instant::now()
            .checked_sub(safe_stop::WAIT.saturating_sub(wait))
            .unwrap();
        for ai in [ToolId::ClaudeCode, ToolId::Codex] {
            let event = Event::PreToolUse;
            let said = safe_stop::hook(ai, event, input.clone(), self.home(), started);
            assert_eq!(said, None, "the command always goes ahead");
        }
    }

    fn runs(&self, command: &str) {
        self.runs_in(&self.folder, command, safe_stop::WAIT);
    }

    /// What the AI gets with the person's next prompt.
    fn prompt(&self, ai: ToolId, cwd: &Path) -> Option<String> {
        let event = Event::UserPromptSubmit;
        safe_stop::hook(ai, event, self.input(cwd), self.home(), Instant::now())
    }

    fn checkpoints(&self) -> Vec<checkpoints::Checkpoint> {
        checkpoints::list(&self.folder).unwrap()
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.folder.join(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.folder.join(name)).unwrap()
    }

    fn back(&self, id: &str) -> safe_stop::WentBack {
        let preview = checkpoints::preview(&self.folder, id).unwrap();
        let card = self.f.card("Maple & Moss");
        safe_stop::go_back(
            self.home(),
            &self.folder,
            id,
            &preview.seen,
            true,
            Some(&card),
            ms(NOW),
        )
        .unwrap()
    }
}

// ---- The switch ----

#[test]
fn it_is_off_until_the_person_turns_it_on() {
    let mut s = setup();
    assert!(!s.is_on());
    let state = s.state();
    assert!(!state.on && state.runs.is_empty() && state.checkpoints.is_empty());

    let row = s.row(&s.folder);
    let plan = safe_stop::plan(&s.hooks, &row, true).unwrap();
    let files: Vec<_> = plan
        .changes
        .iter()
        .map(|one| (&*one.file, one.optional))
        .collect();
    assert_eq!(
        files,
        [
            ("safe-stop-projects.txt", false),
            ("settings.local.json", false),
            (".gitignore", true),
            ("hooks.json", false),
        ]
    );
    assert!(!s.is_on() && s.claude().is_empty() && s.codex().is_empty());

    let on = s.switch(true);
    assert!(s.is_on());
    assert_eq!(on.problem, None);
    // The person's work is safe from the first moment on.
    assert_eq!(s.checkpoints(), [on.checkpoint.unwrap()]);
    for settings in [s.claude(), s.codex()] {
        let settings: Value = serde_json::from_str(&settings).unwrap();
        let events = settings["hooks"].as_object().unwrap();
        let events: Vec<&String> = events.keys().collect();
        assert_eq!(events, ["SessionStart", "PreToolUse", "UserPromptSubmit"]);
        // Nobody waits for the checkpoint when a session starts.
        let start = &settings["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(start["async"], true);
        let before = &settings["hooks"]["PreToolUse"][0]["hooks"][0];
        assert_eq!(before["async"], Value::Null);
    }
    let states: Vec<_> = s
        .state()
        .runs
        .iter()
        .map(|one| (one.tool, one.state))
        .collect();
    let waiting = HookState::Waiting;
    assert_eq!(
        states,
        [
            (ToolId::ClaudeCode, HookState::On),
            (ToolId::Codex, waiting)
        ]
    );

    let row = s.row(&s.folder);
    let again = safe_stop::plan(&s.hooks, &row, true).unwrap();
    assert_eq!(again.changes, []);
}

#[test]
fn undo_and_off_take_out_all_of_it() {
    let mut s = setup();
    let settings = claude_settings::settings_path(&s.folder);
    fs::create_dir(settings.parent().unwrap()).unwrap();
    let theirs = "{\n  \"model\": \"x\",\n  \"hooks\": {\n    \"PreToolUse\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"mine\"\n          }\n        ]\n      }\n    ]\n  }\n}\n";
    fs::write(&settings, theirs).unwrap();
    let on = s.switch(true);
    assert!(s.claude().contains("\"mine\""));
    s.undo(&on);
    assert!(!s.is_on());
    assert_eq!(s.claude(), theirs);
    assert_eq!(s.codex(), "");

    s.switch(true);
    let off = s.switch(false);
    assert!(!s.is_on());
    assert_eq!(s.claude(), theirs);
    assert!(!s.codex().contains("safe-stop"));
    // What was kept stays.
    assert_eq!(s.checkpoints().len(), 1);
    s.undo(&off);
    assert!(s.is_on());
    assert!(s.claude().contains("safe-stop") && s.codex().contains("safe-stop"));
}

/// Codex has one list of hooks for all projects.
#[test]
fn codex_keeps_its_hooks_while_a_project_needs_them() {
    let mut s = setup();
    let fern = project(&mut s.f, "Fern");
    let maple_on = s.switch(true);
    let fern_on = s.switch_in(&fern, true);
    assert!(safe_stop::is_on(s.home(), &fern));
    s.undo(&maple_on);
    assert!(!s.is_on() && safe_stop::is_on(s.home(), &fern));
    assert!(s.codex().contains("safe-stop"));
    s.undo(&fern_on);
    assert!(!s.codex().contains("safe-stop"));

    s.switch(true);
    s.switch_in(&fern, true);
    s.switch(false);
    assert!(s.codex().contains("safe-stop"));
    s.switch_in(&fern, false);
    assert!(!s.codex().contains("safe-stop"));
}

/// The block and the note have hooks in the same files.
#[test]
fn the_other_hooks_of_grace_and_these_leave_each_other_alone() {
    let mut s = setup();
    let row = s.row(&s.folder);
    let note = |s: &mut Setup, on: bool| {
        grace_core::briefs::apply(&mut s.f.store, &s.hooks, &row, on, &[], ms(NOW)).unwrap()
    };
    let noted = note(&mut s, true);
    let (claude, codex) = (s.claude(), s.codex());
    let on = s.switch(true);
    assert!(s.claude().contains("hook claude-code session-start"));
    changes::undo_group(&mut s.f.store, &s.hooks.grace_home, noted.group_id.unwrap()).unwrap();
    assert!(!s.claude().contains("hook claude-code session-start"));
    assert_eq!(s.state().runs[0].state, HookState::On);
    assert!(s.codex().contains("safe-stop"));

    note(&mut s, true);
    s.undo(&on);
    let same = |a: &str, b: &str| {
        let parse = |text: &str| serde_json::from_str::<Value>(text).unwrap();
        assert_eq!(parse(a), parse(b));
    };
    same(&s.claude(), &claude);
    assert!(!s.codex().contains("safe-stop"));
    assert!(s.codex().contains("hook codex session-start"));
    assert!(codex.contains("hook codex session-start"));
}

#[test]
fn a_folder_without_a_repository_says_why_it_cannot() {
    let mut s = setup();
    let folder = s.f.project("Plain");
    s.f.session(
        &folder,
        Spec {
            id: "p",
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            prompts: &[("Hi", 2)],
            ..Spec::default()
        },
    );
    let row = s.row(&folder);
    let err = safe_stop::plan(&s.hooks, &row, true).unwrap_err();
    assert_eq!(err.downcast::<Stop>().unwrap(), Stop::NotARepository);
    let state = safe_stop::state(&s.hooks, &folder, ms(NOW)).unwrap();
    assert_eq!(state.unavailable, Some(Stop::NotARepository.to_string()));
}

#[test]
fn the_uninstaller_takes_these_hooks_out_too() {
    let mut s = setup();
    s.switch(true);
    let claude = safe_stop::settings::without_grace(ToolId::ClaudeCode, &s.claude());
    assert_eq!(claude.unwrap().unwrap().trim(), "{}");
    let codex = safe_stop::settings::without_grace(ToolId::Codex, &s.codex());
    assert_eq!(codex.unwrap().unwrap().trim(), "{}");
    assert_eq!(
        safe_stop::settings::without_grace(ToolId::Codex, "{}").unwrap(),
        None
    );
}

// ---- The hooks ----

#[test]
fn a_session_that_starts_gets_a_checkpoint_and_old_ones_go() {
    let mut s = setup_alone();
    s.switch(true);
    s.write("menu.txt", "tea\ncoffee\n");
    s.starts("compact");
    assert_eq!(s.checkpoints().len(), 1);
    s.starts("startup");
    let made = s.checkpoints();
    assert_eq!(made.len(), 2);
    assert_eq!(made[0].reason, Reason::SessionStart);

    // One from before going back that has had its time.
    let long_ago = ms(NOW) - 400 * DAY;
    let preview = checkpoints::preview(&s.folder, &made[1].id).unwrap();
    checkpoints::restore(&s.folder, &made[1].id, &preview.seen, true, long_ago).unwrap();
    assert!(
        s.checkpoints()
            .iter()
            .any(|one| one.reason == Reason::BeforeRestore)
    );
}

/// A command that didn't wait: the next one finds Grace prepared, and there's
/// no checkpoint of a moment when the command was running.
#[test]
fn after_a_miss_grace_gets_to_know_the_files_once() {
    let mut s = setup_alone();
    s.switch(true);
    s.write("menu.txt", "only copy\n");
    let list = || {
        let found = fs::read_dir(s.folder.join(".git/grace")).unwrap();
        let mut paths = found.map(|one| one.unwrap().path());
        paths.find(|path| path.to_string_lossy().contains("known-"))
    };
    fs::remove_file(list().unwrap()).unwrap();
    safe_stop::catch_up(s.home()).unwrap();
    assert_eq!(list(), None, "nothing was missed");

    s.runs_in(&s.folder, "rm -rf .", Duration::ZERO);
    assert!(!s.state().missed.is_empty());
    safe_stop::catch_up(s.home()).unwrap();
    fs::remove_file(list().unwrap()).unwrap();
    assert_eq!(s.checkpoints().len(), 1);
    safe_stop::catch_up(s.home()).unwrap();
    assert_eq!(list(), None, "once is enough");
}

#[test]
fn a_risky_command_waits_for_its_checkpoint() {
    let mut s = setup_alone();
    s.switch(true);
    s.write("menu.txt", "only copy\n");
    s.runs("ls");
    assert_eq!(s.checkpoints().len(), 1);
    s.runs("rm -rf .");
    let made = s.checkpoints();
    assert_eq!(made.len(), 2);
    assert_eq!(made[0].reason, Reason::RiskyCommand);
    assert_eq!(s.state().missed, []);
}

#[test]
fn a_command_goes_ahead_when_the_checkpoint_takes_too_long_and_it_is_noted() {
    let mut s = setup_alone();
    s.switch(true);
    s.write("menu.txt", "only copy\n");
    let started = Instant::now();
    s.runs_in(&s.folder, "rm -rf .", Duration::ZERO);
    assert!(started.elapsed() < Duration::from_secs(1));
    let missed = s.state().missed;
    assert_eq!(missed.len(), 2, "one for each AI");
    assert_eq!(missed[0].kind, Kind::Missed);
    assert_eq!(missed[0].session_id.as_deref(), Some("s1"));
    assert_eq!(missed[0].tool_use_id.as_deref(), Some("call-1"));
    assert!(missed[0].text.as_ref().unwrap().contains("2 seconds"));
    let whole = fs::read_dir(s.home().join("safe-stop")).unwrap();
    for file in whole.flatten() {
        let text = fs::read_to_string(file.path()).unwrap_or_default();
        assert!(!text.contains("rm -rf"), "what was run isn't written down");
    }
}

#[test]
fn a_checkpoint_that_fails_lets_the_command_go_and_is_noted() {
    let mut s = setup_alone();
    s.switch(true);
    fs::remove_dir_all(s.folder.join(".git")).unwrap();
    s.runs("rm -rf .");
    s.starts("startup");
    let missed = s.state().missed;
    assert_eq!(missed.len(), 3);
    assert!(missed[0].text.as_ref().unwrap().contains("git repository"));
}

#[test]
fn a_project_where_it_is_off_gets_nothing() {
    let mut s = setup_alone();
    let fern = project(&mut s.f, "Fern");
    s.switch(true);
    s.runs_in(&fern, "rm -rf .", PLENTY);
    assert_eq!(checkpoints::list(&fern).unwrap(), []);
    // Codex can run a command somewhere else than where the chat is.
    let chat = s.f.dir.path().join("rollout.jsonl");
    let line = json!({ "type": "session_meta", "payload": { "cwd": s.folder } });
    fs::write(&chat, format!("{line}\n")).unwrap();
    s.write("menu.txt", "changed\n");
    let input = HookInput {
        transcript_path: Some(chat),
        tool_name: Some("Bash".into()),
        tool_input: json!({ "command": "rm -rf ." }),
        ..s.input(&fern)
    };
    let event = Event::PreToolUse;
    safe_stop::hook(ToolId::Codex, event, input, s.home(), Instant::now());
    assert_eq!(s.checkpoints().len(), 2);
    assert_eq!(checkpoints::list(&fern).unwrap(), []);
}

/// Claude Code works in worktrees inside the project.
#[test]
fn a_worktree_inside_the_project_gets_its_own_checkpoints() {
    let mut s = setup_alone();
    s.switch(true);
    let side = s.folder.join(".claude").join("worktrees").join("side");
    git(
        &s.folder,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            side.to_str().unwrap(),
        ],
    );
    let inside = side.join("src");
    fs::create_dir(&inside).unwrap();
    fs::write(inside.join("a.txt"), "only copy\n").unwrap();
    s.runs_in(&inside, "rm -rf src", PLENTY);
    assert_eq!(checkpoints::list(&side).unwrap().len(), 1);
    assert_eq!(s.checkpoints().len(), 1, "the first one, of the project");
}

// ---- Going back, and what the AI reads then ----

#[test]
fn the_ai_hears_about_going_back_once() {
    let mut s = setup();
    let on = s.switch(true);
    s.write("menu.txt", "broken\n");
    let went = s.back(&on.checkpoint.unwrap().id);
    assert_eq!(went.problem, None);
    assert_eq!(s.read("menu.txt"), "tea\n");

    // Another project's chat isn't told.
    let fern = project(&mut s.f, "Fern");
    assert_eq!(s.prompt(ToolId::ClaudeCode, &fern), None);
    let inside = s.folder.join("src");
    fs::create_dir(&inside).unwrap();
    let told = s.prompt(ToolId::Codex, &inside).unwrap();
    assert!(told.contains("Safe stop"), "{told}");
    assert!(told.contains("Make the tea menu printable"), "{told}");
    assert_eq!(s.prompt(ToolId::Codex, &s.folder), None);
    assert_eq!(s.prompt(ToolId::ClaudeCode, &s.folder), None);
}

/// Its files are another copy, which didn't go back.
#[test]
fn a_chat_in_a_worktree_leaves_it_to_the_projects_chat() {
    let mut s = setup();
    let on = s.switch(true);
    let side = s.folder.join("side");
    git(
        &s.folder,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "side",
            side.to_str().unwrap(),
        ],
    );
    s.write("menu.txt", "broken\n");
    s.back(&on.checkpoint.unwrap().id);
    assert_eq!(s.prompt(ToolId::ClaudeCode, &side), None);
    assert!(s.prompt(ToolId::ClaudeCode, &s.folder).is_some());
}

/// Checkpoints stay when it's turned off, and nobody tells the AI then.
#[test]
fn going_back_while_it_is_off_says_that_the_ai_wont_hear() {
    let mut s = setup();
    let on = s.switch(true);
    s.switch(false);
    s.write("menu.txt", "broken\n");
    let went = s.back(&on.checkpoint.unwrap().id);
    assert_eq!(s.read("menu.txt"), "tea\n");
    assert!(went.problem.unwrap().contains("Safe stop is off"));
    s.switch(true);
    assert_eq!(s.prompt(ToolId::ClaudeCode, &s.folder), None);
}

#[test]
fn undoing_it_before_the_ai_heard_leaves_nothing_to_tell() {
    let mut s = setup();
    let on = s.switch(true);
    s.write("menu.txt", "broken\n");
    let went = s.back(&on.checkpoint.unwrap().id);
    s.back(&went.restored.undo.unwrap().id);
    assert_eq!(s.read("menu.txt"), "broken\n");
    assert_eq!(s.prompt(ToolId::ClaudeCode, &s.folder), None);
}

#[test]
fn undoing_it_after_the_ai_heard_is_told_as_that() {
    let mut s = setup();
    let on = s.switch(true);
    s.write("menu.txt", "broken\n");
    let went = s.back(&on.checkpoint.unwrap().id);
    s.prompt(ToolId::ClaudeCode, &s.folder).unwrap();
    s.back(&went.restored.undo.unwrap().id);
    let told = s.prompt(ToolId::ClaudeCode, &s.folder).unwrap();
    assert!(told.contains("took back"), "{told}");
    assert!(!told.contains("the last try was stopped"), "{told}");
}

#[test]
fn an_old_brief_is_not_sent_any_more() {
    let mut s = setup();
    let on = s.switch(true);
    s.write("menu.txt", "broken\n");
    s.back(&on.checkpoint.unwrap().id);
    let found = fs::read_dir(s.home().join("safe-stop")).unwrap().flatten();
    let brief = found
        .map(|one| one.path())
        .find(|path| path.extension().is_some_and(|end| end == "md"));
    let brief = fs::File::options()
        .write(true)
        .open(brief.unwrap())
        .unwrap();
    let long_ago = std::time::SystemTime::now() - Duration::from_secs(8 * 24 * 3600);
    brief.set_modified(long_ago).unwrap();
    drop(brief);
    assert_eq!(s.prompt(ToolId::ClaudeCode, &s.folder), None);
}

#[test]
fn going_back_without_a_yes_changes_and_tells_nothing() {
    let mut s = setup();
    let on = s.switch(true);
    s.write("menu.txt", "broken\n");
    let id = on.checkpoint.unwrap().id;
    let seen = checkpoints::preview(&s.folder, &id).unwrap().seen;
    let stopped = safe_stop::go_back(s.home(), &s.folder, &id, &seen, false, None, ms(NOW));
    let stopped = stopped.unwrap_err().downcast::<Stop>().unwrap();
    assert_eq!(stopped, Stop::NeedsYes);
    assert_eq!(s.read("menu.txt"), "broken\n");
    assert_eq!(s.prompt(ToolId::ClaudeCode, &s.folder), None);
}

// ---- When an AI asks ----

fn ask(s: &Setup, folder: &Path, why: &str) -> String {
    safe_stop::ask(
        s.home(),
        ToolId::Codex,
        folder,
        Some("s1".into()),
        None,
        why,
        ms(NOW),
    )
}

#[test]
fn an_ai_can_only_ask() {
    let mut s = setup();
    s.switch(true);
    s.write("menu.txt", "half done\n");
    let said = ask(&s, &s.folder, "The migration deleted rows.");
    assert!(said.contains("only the person can go back"), "{said}");
    assert_eq!(s.read("menu.txt"), "half done\n");
    let state = s.state();
    assert_eq!(state.checkpoints[0].reason, Reason::Asked);
    let asked = state.asked.unwrap();
    assert_eq!(asked.ai, Some(ToolId::Codex));
    assert_eq!(asked.text.as_deref(), Some("The migration deleted rows."));
    assert_eq!(asked.checkpoint.as_deref(), Some(&*state.checkpoints[0].id));

    safe_stop::dismiss(s.home(), &s.folder, ms(NOW) + 1).unwrap();
    assert_eq!(s.state().asked, None);

    ask(&s, &s.folder, "Stuck again.");
    let first = s.checkpoints().pop().unwrap();
    s.back(&first.id);
    assert_eq!(s.state().asked, None, "the person did something about it");
}

#[test]
fn a_request_from_a_worktree_stays_until_something_is_done_there() {
    let mut s = setup();
    let on = s.switch(true);
    let side = s.folder.join(".claude").join("worktrees").join("side");
    fs::create_dir_all(side.parent().unwrap()).unwrap();
    git(
        &s.folder,
        &["worktree", "add", "-q", "--detach", &side.to_string_lossy()],
    );
    ask(&s, &side, "I deleted the menu.");
    let state = s.state();
    assert!(state.asked.is_some());
    let asked_in = state.asked_in.unwrap();
    assert!(asked_in.ends_with("side"), "{asked_in}");

    // Going back in the project's own folder doesn't mend the worktree.
    s.write("menu.txt", "mine\n");
    s.back(&on.checkpoint.unwrap().id);
    assert!(s.state().asked.is_some());
    safe_stop::dismiss(s.home(), &s.folder, ms(NOW) + 1).unwrap();
    assert_eq!((s.state().asked, s.state().asked_in), (None, None));
}

#[test]
fn a_project_inside_another_keeps_its_requests_to_itself() {
    let mut s = setup();
    s.switch(true);
    let inner = s.folder.join("inner");
    fs::create_dir_all(&inner).unwrap();
    git(&inner, &["init", "-q"]);
    let list = s.home().join("safe-stop-projects.txt");
    let listed = fs::read_to_string(&list).unwrap();
    fs::write(&list, format!("{listed}{}\n", inner.display())).unwrap();

    ask(&s, &inner, "Stuck in the inner one.");
    assert_eq!(s.state().asked, None);
    let waiting = safe_stop::waiting(s.home()).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(Path::new(&waiting[0].project), inner);

    ask(&s, &s.folder, "Stuck in the outer one.");
    safe_stop::dismiss(s.home(), &inner, ms(NOW) + 1).unwrap();
    assert!(s.state().asked.is_some());
}

#[test]
fn an_ai_that_asks_where_it_is_off_is_told_to_stop_all_the_same() {
    let s = setup();
    let said = ask(&s, &s.folder, "Stuck.");
    assert!(said.contains("isn't on") && said.contains("Stop"), "{said}");
    assert_eq!(s.checkpoints(), []);
    assert_eq!(s.state().asked, None);
}

// ---- When a project opens ----

#[test]
fn a_cut_off_restore_is_shown_with_the_way_to_bring_it_back() {
    let mut s = setup();
    let on = s.switch(true);
    assert_eq!(s.state().cut_off, None);
    s.write("menu.txt", "mine\n");
    // The state that a power cut leaves: the file is only in Grace's folder.
    let made = checkpoints::make(&s.folder, Reason::BeforeRestore, ms(NOW)).unwrap();
    let work = s.folder.join(".git/grace/going-back");
    fs::create_dir_all(work.join("before")).unwrap();
    fs::write(work.join("undo"), &made.id).unwrap();
    fs::rename(s.folder.join("menu.txt"), work.join("before/0")).unwrap();

    let found = s.state().cut_off.unwrap();
    assert_eq!(found.bring_back.as_deref(), Some(&*made.id));
    assert_eq!(found.folders.len(), 1);
    s.back(&made.id);
    assert_eq!(s.read("menu.txt"), "mine\n");
    assert_eq!(s.state().cut_off, None);
    assert!(
        s.checkpoints()
            .iter()
            .any(|one| one.id == on.checkpoint.as_ref().unwrap().id)
    );
}

#[test]
fn the_log_keeps_to_its_limit() {
    let s = setup();
    for day in 0..4 {
        safe_stop::dismiss(s.home(), &s.folder, ms(NOW) + day * 31 * DAY).unwrap();
    }
    let logs = fs::read_dir(s.home().join("safe-stop")).unwrap().flatten();
    let logs = logs.filter(|one| one.path().extension().is_some_and(|end| end == "jsonl"));
    assert_eq!(logs.count(), 2, "this month's and the last one's");
}

#[test]
fn no_database_is_needed() {
    let s = setup();
    let _: &Store = &s.f.store;
    assert!(
        !s.home().join("safe-stop").exists(),
        "nothing until it's on"
    );
}

// ---- Telling the person ----

#[test]
fn the_person_hears_about_each_request_once() {
    let mut s = setup();
    s.switch(true);
    assert_eq!(safe_stop::untold(s.home(), &[]).unwrap(), []);
    ask(&s, &s.folder, "The migration deleted rows.");
    ask(&s, &s.folder, "Nothing works now.");
    // Two in a row are one thing to look at, and the newest says it.
    let row = s.row(&s.folder);
    let told = safe_stop::untold(s.home(), std::slice::from_ref(&row)).unwrap();
    assert_eq!(told[0].page, format!("/projects/{}/safe-stop", row.id));
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].title, "Codex asks you for Safe stop");
    assert_eq!(
        told[0].body,
        "Maple & Moss: Codex says “Nothing works now.” Open Grace to look."
    );
    assert_eq!(safe_stop::untold(s.home(), &[]).unwrap(), []);
    // It still waits for them in the app.
    let waiting = safe_stop::waiting(s.home()).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].project, s.folder.to_string_lossy());

    safe_stop::dismiss(s.home(), &s.folder, ms(NOW) + 1).unwrap();
    assert_eq!(safe_stop::waiting(s.home()).unwrap(), []);
}

#[test]
fn a_request_that_was_dealt_with_notifies_nobody() {
    let mut s = setup();
    s.switch(true);
    ask(&s, &s.folder, "Stuck.");
    safe_stop::dismiss(s.home(), &s.folder, ms(NOW) + 1).unwrap();
    assert_eq!(safe_stop::untold(s.home(), &[]).unwrap(), []);
}

/// Its files are still missing after going back to something else.
#[test]
fn going_back_elsewhere_does_not_hide_a_restore_that_was_cut_off() {
    let mut s = setup();
    let first = s.switch(true).checkpoint.unwrap();
    s.write("extra.txt", "mine\n");
    let held = checkpoints::make(&s.folder, Reason::BeforeRestore, ms(NOW)).unwrap();
    let work = s.folder.join(".git/grace/going-back");
    fs::create_dir_all(work.join("before")).unwrap();
    fs::write(work.join("undo"), &held.id).unwrap();
    fs::rename(s.folder.join("extra.txt"), work.join("before/0")).unwrap();
    s.write("menu.txt", "coffee\n");

    s.back(&first.id);
    assert_eq!(s.read("menu.txt"), "tea\n");
    let left = s.state().cut_off.unwrap();
    assert_eq!(left.bring_back.as_deref(), Some(&*held.id));
    s.back(&held.id);
    assert_eq!(s.read("extra.txt"), "mine\n");
    assert_eq!(s.state().cut_off, None);
}
