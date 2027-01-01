//! `grace memory` and `grace quick-check`, against a fake home folder. The
//! memories are made up, and the AI is a stand-in.

use grace_core::keep::Keep;
use programs::{Programs, claude_says};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

#[path = "../../grace-core/tests/programs/mod.rs"]
mod programs;

struct Home {
    _dir: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
    memory: PathBuf,
    programs: Programs,
}

/// How a command ended, and what it printed.
struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Home {
    /// A project that asks for pnpm, where Claude Code wrote down to use npm.
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let home = PathBuf::from(home.to_str().unwrap().trim_start_matches(r"\\?\"));
        let project = home.join("Maple & Moss");
        fs::create_dir_all(&project).unwrap();
        let mut keep = Keep::create(&project, "Maple & Moss");
        keep.add_rule("Use pnpm, never npm.", false).unwrap();
        keep.save().unwrap();
        let path = project.to_str().unwrap();
        let name: String = path
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let memory = home
            .join(".claude/projects")
            .join(name)
            .join("memory/MEMORY.md");
        fs::create_dir_all(memory.parent().unwrap()).unwrap();
        fs::write(&memory, "# Memory\n\n- Use npm.\n- Tabs.\n").unwrap();
        Home {
            programs: Programs::new(home.join("bin")),
            project,
            memory,
            home,
            _dir: dir,
        }
    }

    fn chat(&self) {
        let chat = json!({
            "type": "user", "uuid": "u1", "sessionId": "s1", "cwd": self.project,
            "timestamp": "2027-01-01T09:00:00.000Z", "version": "2.1.330",
            "message": { "role": "user", "content": "Add a login page." },
        });
        let folder = self.memory.parent().unwrap().parent().unwrap();
        fs::write(folder.join("s1.jsonl"), format!("{chat}\n")).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_grace"));
        command
            .args(args)
            .current_dir(&self.project)
            .env("GRACE_HOME", self.home.join("grace"))
            .env("GRACE_DISCOVERY_HOME", &self.home)
            .env("CLAUDE_CONFIG_DIR", self.home.join(".claude"))
            .env("CODEX_HOME", self.home.join(".codex"))
            .env("LOCALAPPDATA", self.home.join("local"))
            .env("PATH", &self.programs.0)
            .env_remove("CLAUDE_MEM_DATA_DIR")
            .env("GRACE_OLLAMA_ADDR", "127.0.0.1:9");
        command
    }

    /// Runs it and types `types`.
    fn run(&self, args: &[&str], types: &str) -> Ran {
        run(self.command(args), types)
    }

    fn remembered(&self) -> String {
        fs::read_to_string(&self.memory).unwrap()
    }

    fn key(&self) -> String {
        let look = self.run(&["memory", "--json"], "");
        let look: Value = serde_json::from_str(&look.out).unwrap();
        look["findings"][0]["key"].as_str().unwrap().to_string()
    }
}

fn run(mut command: Command, types: &str) -> Ran {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // One that asks nothing may be gone already.
    let _ = child.stdin.take().unwrap().write_all(types.as_bytes());
    let output = child.wait_with_output().unwrap();
    Ran {
        code: output.status.code().unwrap(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

#[test]
fn lists_memories_that_go_against_the_rules() {
    let home = Home::new();
    let ran = home.run(&["memory"], "");
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("R1"), "{}", ran.out);
    assert!(ran.out.contains("Sure"), "{}", ran.out);
    assert!(ran.out.contains("MEMORY.md, line 3"), "{}", ran.out);
    let remove = format!("grace memory remove {}", home.key());
    assert!(ran.out.contains(&remove), "{}", ran.out);

    fs::write(&home.memory, "- Tabs.\n").unwrap();
    let ran = home.run(&["memory"], "");
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("Nothing"), "{}", ran.out);

    fs::remove_file(home.project.join(".grace/keep.toml")).unwrap();
    let ran = home.run(&["memory"], "");
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("no rules yet"), "{}", ran.err);
}

#[test]
fn takes_a_memory_out_only_after_a_yes() {
    let home = Home::new();
    let (key, before) = (home.key(), home.remembered());
    for no in ["", "n\n", "\n"] {
        let ran = home.run(&["memory", "remove", &key], no);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
        assert!(ran.out.contains("- Use npm."), "{}", ran.out);
        assert!(ran.out.contains("Nothing was changed"), "{}", ran.out);
        assert_eq!(home.remembered(), before);
    }
    let ran = home.run(&["memory", "remove", &key], "y\n");
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(!home.remembered().contains("npm"));
    assert!(ran.out.contains("grace undo 1"), "{}", ran.out);
    assert_eq!(home.run(&["memory"], "").code, 0);

    assert_eq!(home.run(&["undo", "1"], "").code, 0);
    assert_eq!(home.remembered(), before);
    let ran = home.run(&["memory", "remove", &key, "--yes"], "");
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(!home.remembered().contains("npm"));

    let ran = home.run(&["memory", "remove", "nothing"], "y\n");
    assert_eq!(ran.code, 2);
}

#[test]
fn a_finding_that_is_fine_isnt_listed() {
    let home = Home::new();
    let key = home.key();
    let ran = home.run(&["memory", "dismiss", &key], "");
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    let ran = home.run(&["memory"], "");
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("1 that you said is fine"), "{}", ran.out);
    home.run(&["memory", "dismiss", &key, "--undo"], "");
    assert_eq!(home.run(&["memory"], "").code, 1);
    assert_eq!(home.run(&["memory", "dismiss", "nothing"], "").code, 2);
}

#[cfg(unix)]
#[test]
fn follows_claude_mem_when_it_was_moved() {
    let home = Home::new();
    fs::remove_file(&home.memory).unwrap();
    let moved = home.home.join("moved");
    fs::create_dir_all(&moved).unwrap();
    fs::write(moved.join("claude-mem.db"), "not a database").unwrap();
    let look = |own_home: bool| {
        let mut command = home.command(&["memory"]);
        command.env("CLAUDE_MEM_DATA_DIR", &moved);
        if own_home {
            command
                .env_remove("GRACE_DISCOVERY_HOME")
                .env("HOME", &home.home);
        }
        run(command, "")
    };
    let ran = look(true);
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.err.contains("moved"), "{}", ran.err);
    // A test's home never leads to the person's own memories.
    assert_eq!(look(false).err, "");
}

#[test]
fn quick_check_shows_the_cost_and_asks_first() {
    let home = Home::new();
    home.chat();
    home.programs.answers("claude", &claude_says("1. R1"));
    for no in ["", "n\n"] {
        let ran = home.run(&["quick-check"], no);
        assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
        assert!(ran.out.contains("tokens"), "{}", ran.out);
        assert!(ran.out.contains("Which rule"), "{}", ran.out);
        assert!(ran.out.contains("Add a login page."), "{}", ran.out);
        assert!(ran.out.contains("Nothing was asked"), "{}", ran.out);
        assert!(home.programs.saw("claude", "asked").is_none());
    }
    let ran = home.run(&["quick-check", "--session", "s1"], "yes\n");
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("knew the rule"), "{}", ran.out);
    let args = home.programs.saw("claude", "args").unwrap();
    assert!(args.contains("s1"), "{args}");

    home.programs
        .answers("claude", &claude_says("1. I don't know"));
    let ran = home.run(&["quick-check", "--ai", "claude-code", "--new"], "y\n");
    assert_eq!(ran.code, 1, "{}{}", ran.out, ran.err);
    assert!(ran.out.contains("missed R1"), "{}", ran.out);
    assert!(
        ran.out.contains("model opinion: “I don't know”"),
        "{}",
        ran.out
    );
    let args = home.programs.saw("claude", "args").unwrap();
    assert!(!args.contains("s1"), "{args}");
}

#[test]
fn quick_check_says_why_it_cant() {
    let home = Home::new();
    let ran = home.run(&["quick-check"], "y\n");
    assert_eq!(ran.code, 2);
    assert!(
        ran.err.contains("hasn't seen any AI sessions"),
        "{}",
        ran.err
    );
    home.chat();
    let ran = home.run(&["quick-check"], "y\n");
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("`claude` command"), "{}", ran.err);
    let ran = home.run(&["quick-check", "--ai", "gemini"], "y\n");
    assert_eq!(ran.code, 2);
    assert!(ran.err.contains("claude-code or codex"), "{}", ran.err);
}
