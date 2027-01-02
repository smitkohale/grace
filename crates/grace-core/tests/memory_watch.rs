//! The Memory check connected: after each scan, for the tools switched on,
//! remembering what was found, dismissed and taken out. Every memory and
//! session here is made up.

use grace_core::ToolId;
use grace_core::changes;
use grace_core::config::{Config, ToolConfig};
use grace_core::discover::DiscoveryEnv;
use grace_core::keep::Keep;
use grace_core::live;
use grace_core::memory_check as mem;
use grace_core::memory_watch::{self as watch, Look};
use grace_core::resume::{self, NeedsALook};
use grace_core::scan;
use grace_core::store::Store;
use std::fs;
use std::path::{Path, PathBuf};

const NPM: &str = "# Memory\n\n- Use npm for installs.\n";

struct Setup {
    _dir: tempfile::TempDir,
    env: DiscoveryEnv,
    config: Config,
    project: PathBuf,
    store: Store,
}

impl Setup {
    /// A project that asks for pnpm, and where Claude Code worked once.
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let env = DiscoveryEnv {
            grace_home: home.join("grace"),
            path_dirs: vec![],
            local_app_data: None,
            claude_home: home.join(".claude"),
            codex_home: home.join(".codex"),
            gemini_home: home.join(".gemini"),
            ollama_addr: ([127, 0, 0, 1], 9).into(),
            opens_links: |_| false,
            home,
        };
        let mut s = Setup {
            store: Store::open(&env.grace_home.join("grace.db")).unwrap(),
            project: env.home.join("Maple & Moss"),
            config: Config::default(),
            env,
            _dir: dir,
        };
        let project = s.project.clone();
        s.add_project(&project, &["Use pnpm, never npm."]);
        s
    }

    fn add_project(&mut self, project: &Path, rules: &[&str]) {
        fs::create_dir_all(project).unwrap();
        let name = project.file_name().unwrap().to_string_lossy();
        let mut keep = Keep::create(project, &name);
        for rule in rules {
            keep.add_rule(rule, false).unwrap();
        }
        keep.save().unwrap();
        let folder = self.claude_folder(project);
        let id = format!("{name}-chat").replace([' ', '&'], "-");
        let line = serde_json::json!({
            "type": "user", "uuid": "u1", "sessionId": id, "cwd": project,
            "timestamp": "2027-01-01T09:00:00.000Z", "version": "2.1.330",
            "message": { "role": "user", "content": "Add a login page." },
        });
        write(&folder.join(format!("{id}.jsonl")), &format!("{line}\n"));
        let adapters = scan::adapters_for(&self.config, &self.env);
        let redactor = grace_core::Redactor::default();
        scan::scan(&mut self.store, &adapters, &redactor, &mut |_| {}).unwrap();
    }

    fn claude_folder(&self, project: &Path) -> PathBuf {
        let path = project.to_str().unwrap();
        let name: String = path
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        self.env.claude_home.join("projects").join(name)
    }

    fn claude(&self, text: &str) -> PathBuf {
        let folder = self.claude_folder(&self.project);
        write(&folder.join("memory/MEMORY.md"), text)
    }

    fn rules(&self, edit: impl FnOnce(&mut Keep)) {
        let mut keep = Keep::load(&self.project).unwrap().unwrap();
        edit(&mut keep);
        keep.save().unwrap();
    }

    fn turn(&mut self, tool: ToolId, enabled: bool) {
        let tools = &mut self.config.tools;
        tools.insert(tool.as_str().to_string(), ToolConfig { enabled });
    }

    fn places(&self) -> mem::Places {
        watch::places(&self.env, &self.config)
    }

    fn look(&self) -> Look {
        watch::look(&self.store, &self.places(), &self.project).unwrap()
    }

    /// The rules of the findings that are new after a scan.
    fn new_ones(&mut self) -> Vec<String> {
        let checked = watch::check_all(&self.store, &self.config, &self.env);
        assert_eq!(checked.errors, Vec::<String>::new());
        let found = checked.new.into_iter();
        found.map(|one| one.finding.rule_id).collect()
    }

    fn take_out(&mut self) -> mem::Removed {
        let key = self.look().findings[0].finding.key.clone();
        let (places, project) = (self.places(), self.project.clone());
        let plan = mem::plan_removal(&places, &project, &key).unwrap();
        let home = self.env.grace_home.clone();
        watch::take_out(&mut self.store, &home, &places, &project, &key, &plan.token).unwrap()
    }
}

fn write(path: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    path.to_path_buf()
}

#[test]
fn a_finding_is_new_once_and_stays_listed() {
    let mut s = Setup::new();
    assert!(s.new_ones().is_empty());
    s.claude(NPM);
    let checked = watch::check_all(&s.store, &s.config, &s.env);
    assert_eq!(checked.new.len(), 1);
    assert_eq!(checked.new[0].project, "Maple & Moss");
    assert!(s.new_ones().is_empty());

    let look = s.look();
    let [found] = &look.findings[..] else {
        panic!("{look:?}");
    };
    assert_eq!(found.finding.rule_id, "R1");
    assert!(!found.dismissed && !found.came_back);
    assert!(found.found_at.starts_with("20"), "{found:?}");
}

#[test]
fn a_changed_rule_is_compared_with_old_memories_too() {
    let mut s = Setup::new();
    s.claude("- Use yarn for installs.\n- Use tabs.\n");
    s.rules(|keep| {
        keep.update_rule("R1", Some("Small commits."), None)
            .unwrap();
    });
    assert!(s.new_ones().is_empty());
    s.rules(|keep| {
        keep.add_rule("Never use yarn.", false).unwrap();
    });
    assert_eq!(s.new_ones(), ["R2"]);
    // And it goes with its rule.
    s.rules(|keep| {
        keep.update_rule("R2", Some("Write tests."), None).unwrap();
    });
    assert!(s.look().findings.is_empty());
}

#[test]
fn a_memory_that_goes_takes_its_finding_along() {
    let mut s = Setup::new();
    s.claude(NPM);
    assert_eq!(s.new_ones(), ["R1"]);
    s.claude("- Small commits.\n");
    assert!(s.look().findings.is_empty());
    s.claude(NPM);
    assert_eq!(s.new_ones(), ["R1"], "it's news again");
}

#[test]
fn a_dismissed_finding_stays_dismissed_until_the_rule_says_something_else() {
    let mut s = Setup::new();
    s.claude(NPM);
    let key = s.look().findings[0].finding.key.clone();
    let set = |s: &Setup, rule: &str, dismissed| {
        watch::dismiss(&s.store, &s.project, &key, rule, dismissed).unwrap()
    };
    assert!(set(&s, "R1", true));
    assert!(s.look().findings[0].dismissed);
    assert!(!set(&s, "R9", true), "there's no such finding");

    // Gone for a while, and with other rules added.
    s.claude("- Small commits.\n");
    s.look();
    s.claude(NPM);
    s.rules(|keep| {
        keep.add_rule("Write tests.", false).unwrap();
    });
    assert!(s.new_ones().is_empty());
    assert!(s.look().findings[0].dismissed);

    assert!(set(&s, "R1", false));
    assert!(!s.look().findings[0].dismissed);
    set(&s, "R1", true);
    s.rules(|keep| {
        keep.update_rule("R1", Some("Never use npm."), None)
            .unwrap();
    });
    assert_eq!(s.new_ones(), ["R1"]);
    assert!(!s.look().findings[0].dismissed);
}

#[test]
fn undo_brings_a_finding_back_and_so_does_the_ai() {
    let mut s = Setup::new();
    let file = s.claude(NPM);
    assert_eq!(s.new_ones(), ["R1"]);
    let removed = s.take_out();
    assert!(!fs::read_to_string(&file).unwrap().contains("npm"));
    assert!(s.look().findings.is_empty());

    let home = s.env.grace_home.clone();
    changes::undo_group(&mut s.store, &home, removed.group_id).unwrap();
    assert!(s.new_ones().is_empty(), "the person knows about it");
    let look = s.look();
    assert_eq!(look.findings.len(), 1);
    assert!(!look.findings[0].came_back);

    // Taken out again, and the AI writes the same down once more.
    s.take_out();
    s.look();
    s.claude(NPM);
    assert!(s.look().findings[0].came_back);
    assert!(s.look().findings[0].came_back, "and it's still so later");
}

#[test]
fn what_was_taken_out_before_any_check_is_no_news_either() {
    let mut s = Setup::new();
    s.claude(NPM);
    let (places, project) = (s.places(), s.project.clone());
    let key = mem::read(&places, &project).entries[0].key.clone();
    let plan = mem::plan_removal(&places, &project, &key).unwrap();
    let home = s.env.grace_home.clone();
    let removed =
        watch::take_out(&mut s.store, &home, &places, &project, &key, &plan.token).unwrap();
    changes::undo_group(&mut s.store, &home, removed.group_id).unwrap();
    assert!(s.new_ones().is_empty());
    assert_eq!(s.look().findings.len(), 1);
}

#[test]
fn leaves_out_the_tools_that_are_switched_off() {
    let mut s = Setup::new();
    s.claude("- Small commits.\n");
    write(
        &s.env.codex_home.join("memories/memory_summary.md"),
        "## User preferences\n\n- Use npm for installs.\n",
    );
    let db = s.env.home.join(".claude-mem/claude-mem.db");
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    let rows = rusqlite::Connection::open(&db).unwrap();
    rows.execute_batch(
        "CREATE TABLE observations (id INTEGER PRIMARY KEY, project TEXT, title TEXT);
         INSERT INTO observations VALUES (7, 'Maple & Moss', 'Use npm for installs.');",
    )
    .unwrap();
    let sources = |s: &Setup| -> Vec<mem::Source> {
        let found = s.look().findings.into_iter();
        found.map(|one| one.finding.source).collect()
    };
    // Codex waits to be asked; claude-mem goes with Claude Code.
    assert_eq!(sources(&s), [mem::Source::ClaudeMem]);
    s.turn(ToolId::Codex, true);
    s.turn(ToolId::ClaudeCode, false);
    assert_eq!(sources(&s), [mem::Source::Codex]);

    // Nor can an entry of theirs be taken out.
    let key = s.look().findings[0].finding.key.clone();
    s.turn(ToolId::Codex, false);
    assert!(mem::plan_removal(&s.places(), &s.project, &key).is_err());
}

#[test]
fn watches_codex_memories_when_codex_is_on() {
    let mut s = Setup::new();
    let watched = |s: &Setup| scan::folders_for(&s.config, &s.env);
    let codex = s.env.codex_home.join("memories_v2");
    assert!(!watched(&s).contains(&codex));
    s.turn(ToolId::Codex, true);
    assert!(watched(&s).contains(&codex));
    assert!(watched(&s).contains(&s.env.codex_home.join("memories")));
}

#[test]
fn what_cant_be_read_for_now_isnt_gone() {
    let mut s = Setup::new();
    let db = s.env.home.join(".claude-mem/claude-mem.db");
    fs::create_dir_all(db.parent().unwrap()).unwrap();
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(
            "CREATE TABLE observations (id INTEGER PRIMARY KEY, project TEXT, title TEXT);
             INSERT INTO observations VALUES (7, 'Maple & Moss', 'Use npm for installs.'),
                 (8, 'Maple & Moss', 'Use tabs.');",
        )
        .unwrap();
    assert_eq!(s.new_ones(), ["R1"]);
    let bytes = fs::read(&db).unwrap();
    fs::write(&db, "not a database, for now, and longer than a header").unwrap();
    let look = s.look();
    assert_eq!(look.unread.len(), 1, "{look:?}");
    assert!(look.findings.is_empty());
    // Changed while it can't be read: it's compared with the new rules later.
    s.rules(|keep| {
        keep.add_rule("Never use tabs.", false).unwrap();
    });
    s.look();
    fs::write(&db, bytes).unwrap();
    assert_eq!(s.new_ones(), ["R2"]);
    assert_eq!(s.look().findings.len(), 2);
}

#[test]
fn one_project_that_cant_be_checked_doesnt_stop_the_others() {
    let mut s = Setup::new();
    let broken = s.env.home.join("broken");
    s.add_project(&broken, &["Use pnpm."]);
    fs::write(broken.join(".grace/keep.toml"), "rules = ").unwrap();
    let plain = s.env.home.join("plain");
    s.add_project(&plain, &[]);
    fs::remove_file(plain.join(".grace/keep.toml")).unwrap();
    s.claude(NPM);
    let checked = watch::check_all(&s.store, &s.config, &s.env);
    assert_eq!(checked.new.len(), 1);
    let [error] = &checked.errors[..] else {
        panic!("{checked:?}");
    };
    assert!(error.starts_with("broken: "), "{error}");
}

#[test]
fn rules_that_are_gone_leave_nothing_found() {
    let mut s = Setup::new();
    s.claude(NPM);
    assert_eq!(s.new_ones(), ["R1"]);
    let keep = s.project.join(".grace/keep.toml");
    let text = fs::read(&keep).unwrap();
    fs::remove_file(&keep).unwrap();
    assert!(s.look().findings.is_empty());
    fs::write(&keep, text).unwrap();
    assert_eq!(s.look().findings.len(), 1);
}

#[test]
fn the_database_holds_no_memory_text() {
    let mut s = Setup::new();
    s.claude("- Use npm for the zanzibar installs.\n");
    assert_eq!(s.new_ones(), ["R1"]);
    let db = s.env.grace_home.join("grace.db");
    drop(std::mem::replace(
        &mut s.store,
        Store::open_in_memory().unwrap(),
    ));
    let bytes = fs::read(db).unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("memory_findings"));
    assert!(!text.contains("zanzibar"));
}

#[test]
fn the_live_check_looks_at_memories_too() {
    let mut s = Setup::new();
    s.claude(NPM);
    let mut found = live::Found::default();
    live::check(&mut s.store, &s.config, &s.env, &mut found).unwrap();
    assert_eq!(found.memories.len(), 1, "{found:?}");
    let mut again = live::Found::default();
    live::check(&mut s.store, &s.config, &s.env, &mut again).unwrap();
    assert!(again.memories.is_empty(), "{again:?}");
}

// Home and the notification.

const SURE: &str = "# Memory\n\n- Use npm.\n";

impl Setup {
    /// What Home says about memories: whose, and which rules.
    fn on_home(&self) -> Vec<(mem::Source, Vec<String>)> {
        let home = resume::home(&self.store, 1_800_000_000_000, 0).unwrap();
        let named = home.needs_a_look.into_iter().filter_map(|item| match item {
            NeedsALook::Memory {
                source,
                rules,
                project,
                ..
            } => {
                assert_eq!(project, "Maple & Moss");
                Some((source, rules))
            }
            _ => None,
        });
        named.collect()
    }
}

#[test]
fn home_names_what_grace_is_sure_about_until_its_dealt_with() {
    let mut s = Setup::new();
    s.claude(NPM);
    s.look();
    assert_eq!(s.on_home(), [], "only likely");

    s.claude(SURE);
    let found = s.look().findings.remove(0);
    let named = [(mem::Source::ClaudeCode, vec!["R1".to_string()])];
    assert_eq!(s.on_home(), named);

    for dismissed in [true, false] {
        watch::dismiss(&s.store, &s.project, &found.finding.key, "R1", dismissed).unwrap();
        assert_eq!(s.on_home().is_empty(), dismissed);
    }

    let (places, home) = (s.places(), s.env.grace_home.clone());
    let key = &found.finding.key;
    let plan = mem::plan_removal(&places, &s.project, key).unwrap();
    let project = s.project.clone();
    let removed = watch::take_out(&mut s.store, &home, &places, &project, key, &plan.token);
    assert_eq!(s.on_home(), [], "taken out, and not looked at since");
    s.look();
    assert_eq!(s.on_home(), []);

    changes::undo_group(&mut s.store, &home, removed.unwrap().group_id).unwrap();
    s.look();
    assert_eq!(s.on_home(), named);
}

#[test]
fn home_names_an_ai_once_with_every_rule() {
    let s = Setup::new();
    s.rules(|keep| {
        keep.add_rule("Use tabs, never spaces.", false).unwrap();
    });
    s.claude("# Memory\n\n- Use npm.\n- Always use npm.\n- Use spaces.\n");
    assert!(s.look().findings.len() >= 2);
    let rules = vec!["R1".to_string(), "R2".to_string()];
    assert_eq!(s.on_home(), [(mem::Source::ClaudeCode, rules)]);
}

#[test]
fn notifies_once_and_only_when_sure() {
    let mut s = Setup::new();
    let check = |s: &mut Setup| {
        let mut found = live::Found::default();
        live::check(&mut s.store, &s.config, &s.env, &mut found).unwrap();
        let (title, body) = watch::notification(&found.memories)?;
        assert_eq!(watch::page(&found.memories), "/projects/1");
        Some((title, body))
    };
    s.claude(NPM);
    assert_eq!(check(&mut s), None, "only likely");
    s.claude(SURE);
    let (title, body) = check(&mut s).unwrap();
    assert_eq!(title, "Claude Code's memory goes against R1");
    assert_eq!(
        body,
        "Maple & Moss: it says “Use npm.” Open Grace to see what to do."
    );
    assert_eq!(check(&mut s), None, "said once");

    s.claude("# Memory\n\n- Use npm.\n- Always use npm.\n- Use only npm.\n");
    let (title, body) = check(&mut s).unwrap();
    assert_eq!(title, "2 memories go against your rules");
    assert_eq!(body, "In Maple & Moss. Open Grace to see what to do.");
}
