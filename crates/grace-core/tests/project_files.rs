//! How Grace handles a project's own files: links, files that aren't plain
//! text, and programs that the project's settings name. A project can come
//! from anyone, so none of them may lead her out of it.

use grace_core::keep::{self, Keep};
use grace_core::store::Store;
use grace_core::{changes, connect};
use std::fs;
use std::path::{Path, PathBuf};

struct Setup {
    _dir: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
}

/// A project with one rule, in a home folder of its own.
fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let project = home.join("maple");
    fs::create_dir_all(&project).unwrap();
    let mut keep = Keep::create(&project, "maple");
    keep.add_rule("Use pnpm, never npm.", true).unwrap();
    keep.save().unwrap();
    Setup {
        _dir: dir,
        home,
        project,
    }
}

impl Setup {
    fn write(&self, path: &Path, text: &str) -> anyhow::Result<Option<changes::Change>> {
        let grace_home = self.home.join("grace");
        let mut store = Store::open(&grace_home.join("grace.db")).unwrap();
        changes::write_file(&mut store, &grace_home, path, text, "A test")
    }

    fn refusal(&self) -> String {
        format!("{:#}", connect::planned(&self.project).unwrap_err())
    }
}

/// What's in a folder, by name.
fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn saving_changes_no_file_beside_it() {
    let s = setup();
    let others = [".AGENTS.md.grace-tmp", ".grace/keep.toml.tmp"].map(|name| s.project.join(name));
    for other in &others {
        fs::write(other, "someone else's").unwrap();
    }
    let agents = s.project.join("AGENTS.md");
    s.write(&agents, "rules\n").unwrap().unwrap();
    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    keep.add_rule("Never edit migrations/.", false).unwrap();
    keep.save().unwrap();

    assert_eq!(fs::read_to_string(&agents).unwrap(), "rules\n");
    for other in &others {
        assert_eq!(fs::read_to_string(other).unwrap(), "someone else's");
    }
}

#[test]
fn saving_leaves_nothing_else_behind() {
    let s = setup();
    s.write(&s.project.join("AGENTS.md"), "rules\n").unwrap();
    assert_eq!(names(&s.project), [".grace", "AGENTS.md"]);
    assert_eq!(names(&s.project.join(".grace")), ["keep.toml"]);
    // A folder is in the way, so it can't be saved.
    fs::create_dir(s.project.join("CLAUDE.md")).unwrap();
    assert!(s.write(&s.project.join("CLAUDE.md"), "x").is_err());
    assert_eq!(names(&s.project), [".grace", "AGENTS.md", "CLAUDE.md"]);
}

#[cfg(unix)]
#[test]
fn asking_git_about_a_project_runs_none_of_its_programs() {
    use std::os::unix::fs::PermissionsExt;
    let s = setup();
    let git = |args: &[&str]| {
        let mut git = std::process::Command::new("git");
        let done = git.arg("-C").arg(&s.project).args(args).status();
        assert!(done.unwrap().success());
    };
    git(&["init", "-q"]);
    let (program, ran) = (s.project.join("program"), s.home.join("ran"));
    fs::write(&program, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    git(&["add", "program"]);
    let _ = fs::remove_file(&ran);
    git(&["config", "core.fsmonitor", &program.display().to_string()]);

    let change = grace_core::claude_settings::gitignore_change(&s.project);
    assert!(change.is_some());
    assert!(!ran.exists());
}

#[cfg(unix)]
#[test]
fn a_link_to_a_login_is_never_read_or_written() {
    use std::os::unix::fs::symlink;
    for (folder, name) in [
        (".codex", "auth.json"),
        (".ssh", "id_ed25519"),
        (".docker", "config.json"),
    ] {
        for file in ["AGENTS.md", "CLAUDE.md"] {
            let s = setup();
            // In the project's own repository, so only its name tells.
            let login = s.project.join(folder).join(name);
            fs::create_dir_all(login.parent().unwrap()).unwrap();
            fs::write(&login, "- made-up login\n").unwrap();
            let link = s.project.join(file);
            symlink(&login, &link).unwrap();

            let why = s.refusal();
            assert!(why.contains(file) && why.contains("login"), "{why}");
            assert!(!why.contains("made-up"), "{why}");
            assert_eq!(keep::suggested_rules(&s.project), []);
            assert!(s.write(&link, "rules\n").is_err());
            assert_eq!(fs::read_to_string(&login).unwrap(), "- made-up login\n");
            assert!(!s.home.join("grace/backups").exists());
        }
    }
}

#[cfg(unix)]
#[test]
fn an_instruction_file_outside_the_project_is_left_alone() {
    let s = setup();
    let outside = s.home.join("notes.txt");
    fs::write(&outside, "- my own notes\n").unwrap();
    std::os::unix::fs::symlink(&outside, s.project.join("AGENTS.md")).unwrap();
    let why = s.refusal();
    assert!(why.contains("outside this project"), "{why}");
    assert_eq!(keep::suggested_rules(&s.project), []);
}

#[cfg(unix)]
#[test]
fn a_folder_that_leads_to_logins_gets_no_new_files() {
    let s = setup();
    let logins = s.home.join(".ssh");
    fs::create_dir(&logins).unwrap();
    std::os::unix::fs::symlink(&logins, s.project.join(".claude")).unwrap();
    let settings = grace_core::claude_settings::settings_path(&s.project);
    assert!(s.write(&settings, "{}").is_err());
    assert!(names(&logins).is_empty());
}

#[cfg(unix)]
#[test]
fn a_gitignore_outside_the_project_is_left_alone() {
    let s = setup();
    fs::create_dir(s.home.join("other")).unwrap();
    let git = |folder: &Path| {
        let mut git = std::process::Command::new("git");
        let done = git.arg("init").arg("-q").arg(folder).status();
        assert!(done.unwrap().success());
    };
    git(&s.project);
    assert!(grace_core::claude_settings::gitignore_change(&s.project).is_some());
    let outside = s.home.join("other/list");
    fs::write(&outside, "mine\n").unwrap();
    std::os::unix::fs::symlink(&outside, s.project.join(".gitignore")).unwrap();
    assert!(grace_core::claude_settings::gitignore_change(&s.project).is_none());
}

#[cfg(unix)]
#[test]
fn a_link_inside_the_repository_still_works() {
    let s = setup();
    fs::create_dir(s.home.join(".git")).unwrap();
    let shared = s.home.join("SHARED.md");
    fs::write(&shared, "- Shared rule\n").unwrap();
    std::os::unix::fs::symlink(&shared, s.project.join("AGENTS.md")).unwrap();
    let planned = connect::planned(&s.project).unwrap();
    assert_eq!(planned[0].before.as_deref(), Some("- Shared rule\n"));
    assert_eq!(keep::suggested_rules(&s.project).len(), 1);
}

#[test]
fn a_file_that_isnt_plain_text_is_never_taken_for_a_missing_one() {
    for name in ["AGENTS.md", "CLAUDE.md"] {
        let s = setup();
        // "Café" as an old Windows editor saves it.
        fs::write(s.project.join(name), b"# Caf\xe9\n").unwrap();
        let why = s.refusal();
        assert!(why.contains(name) && why.contains("UTF-8"), "{why}");
    }
}

#[test]
fn a_rule_stays_on_its_line_in_graces_block() {
    let s = setup();
    let keep_toml = Keep::path_for(&s.project);
    let with = |text: &str| {
        let toml = format!(
            "version = 1\n[[rules]]\nid = \"R1\"\ntext = {text}\n[[decisions]]\nid = \"D1\"\ntext = {text}\n"
        );
        fs::write(&keep_toml, toml).unwrap();
        Keep::load(&s.project).unwrap().unwrap()
    };
    let keep = with("\"Use pnpm.\\n\\n# More\\n- and this\"");
    assert_eq!(keep.rules().unwrap()[0].text, "Use pnpm. # More - and this");
    let decisions = keep.decisions().unwrap();
    assert_eq!(decisions[0].text, "Use pnpm. # More - and this");
    for marker in [keep::BLOCK_END, keep::BLOCK_BEGIN] {
        let keep = with(&format!("\"Use pnpm. {marker}\""));
        assert!(keep.rules().is_err());
        assert!(keep.decisions().is_err());
    }
}
