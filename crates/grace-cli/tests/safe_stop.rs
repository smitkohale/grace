//! Safe stop from the terminal, and its hooks as the AIs start them. On
//! throwaway repositories only.

use grace_core::{checkpoints, claude_settings, codex_settings, safe_stop, sidecar};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Instant;

struct Home {
    dir: tempfile::TempDir,
    project: PathBuf,
}

fn git(folder: &Path, args: &[&str]) {
    let done = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .output();
    assert!(done.unwrap().status.success(), "git {args:?}");
}

/// A project in git, with a chat in Claude Code and one file.
fn home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("Test User");
    let project = user.join("Projects").join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    git(&project, &["init", "-q"]);
    fs::write(project.join("menu.txt"), "tea\n").unwrap();
    let chats = user.join(".claude/projects/maple");
    fs::create_dir_all(&chats).unwrap();
    let chat = json!({
        "type": "user", "sessionId": "s1", "cwd": project, "uuid": "u1",
        "timestamp": "2026-12-17T08:00:00.000Z",
        "message": { "role": "user", "content": "Make the tea menu printable" }
    });
    fs::write(chats.join("s1.jsonl"), format!("{chat}\n")).unwrap();
    fs::create_dir_all(user.join(".codex/sessions")).unwrap();
    // As the app puts it there.
    let cli = sidecar::installed_cli(&dir.path().join("grace home"));
    fs::create_dir_all(cli.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_grace"), cli).unwrap();
    let reads = "[tools.codex]\nenabled = true\n";
    fs::write(dir.path().join("grace home/config.toml"), reads).unwrap();
    Home { dir, project }
}

impl Home {
    fn grace_home(&self) -> PathBuf {
        self.dir.path().join("grace home")
    }

    fn user(&self) -> PathBuf {
        self.dir.path().join("Test User")
    }

    fn grace(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_grace"));
        command
            .current_dir(&self.project)
            .env("GRACE_HOME", self.grace_home())
            .env("GRACE_DISCOVERY_HOME", self.user())
            .env("CLAUDE_CONFIG_DIR", self.user().join(".claude"))
            .env("CODEX_HOME", self.user().join(".codex"))
            .env("LOCALAPPDATA", self.dir.path().join("local"))
            .env("GRACE_OLLAMA_ADDR", "127.0.0.1:9");
        command
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.grace().args(args).output().unwrap();
        let (out, err) = said(&output);
        assert!(output.status.success(), "{args:?}: {out}{err}");
        out
    }

    fn claude(&self) -> String {
        fs::read_to_string(claude_settings::settings_path(&self.project)).unwrap_or_default()
    }

    fn codex(&self) -> String {
        let path = codex_settings::hooks_path(&self.user().join(".codex"));
        fs::read_to_string(path).unwrap_or_default()
    }

    fn checkpoints(&self) -> Vec<checkpoints::Checkpoint> {
        checkpoints::list(&self.project).unwrap()
    }

    /// One of Safe stop's hooks with `input`, as an AI runs it.
    fn hook(&self, mut command: Command, ai: &str, event: &str, input: &str) -> Output {
        let mut child = command
            .args(["safe-stop-for", ai, event])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        // Anything else can be a refusal to an AI.
        assert!(output.status.success(), "{:?}", said(&output));
        output
    }

    fn before(&self, command: &str) -> String {
        json!({
            "session_id": "s1", "cwd": self.project, "hook_event_name": "PreToolUse",
            "tool_name": "Bash", "tool_input": { "command": command }, "tool_use_id": "t1"
        })
        .to_string()
    }
}

fn said(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn it_is_shown_then_turned_on_and_off_again() {
    let home = home();
    assert!(
        home.ok(&["safe-stop"])
            .contains("Save points are off in Maple & Moss.")
    );
    let out = home.ok(&["safe-stop", "on"]);
    assert!(out.contains("Nothing was changed.") && out.contains("settings.local.json"));
    assert_eq!(home.claude(), "");

    let out = home.ok(&["safe-stop", "on", "--yes"]);
    assert!(out.contains("Save points are on in Maple & Moss."), "{out}");
    assert!(out.contains("grace undo"), "{out}");
    assert!(home.claude().contains("safe-stop-for claude-code"));
    assert_eq!(home.checkpoints().len(), 1);
    let state: Value = serde_json::from_str(&home.ok(&["safe-stop", "--json"])).unwrap();
    assert_eq!(state["on"], true);
    let listed: Value = serde_json::from_str(&home.ok(&["checkpoints", "--json"])).unwrap();
    assert_eq!(listed[0]["id"], *home.checkpoints()[0].id);
    assert!(
        home.ok(&["checkpoints"])
            .contains(&home.checkpoints()[0].id)
    );

    home.ok(&["safe-stop", "off", "--yes"]);
    assert!(!home.claude().contains("safe-stop"));
    assert_eq!(home.checkpoints().len(), 1, "what was kept stays");
}

/// An AI has a shell too. Without the person at a terminal, nothing goes back.
#[test]
fn going_back_needs_a_person_at_the_terminal() {
    let home = home();
    home.ok(&["safe-stop", "on", "--yes"]);
    fs::write(home.project.join("menu.txt"), "broken\n").unwrap();
    let id = home.checkpoints()[0].id.clone();
    let mut child = home
        .grace()
        .args(["safe-stop", "back", &id])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(b"yes\nyes\n");
    let output = child.wait_with_output().unwrap();
    let (out, err) = said(&output);
    assert!(!output.status.success());
    assert!(out.contains("menu.txt"), "the preview is shown: {out}");
    assert!(err.contains("Only a person"), "{err}");
    let menu = || fs::read_to_string(home.project.join("menu.txt")).unwrap();
    assert_eq!(menu(), "broken\n");

    for more in ["--yes", "-y"] {
        let tried = home.grace().args(["safe-stop", "back", &id, more]).output();
        assert!(!tried.unwrap().status.success(), "there's no such way");
        assert_eq!(menu(), "broken\n");
    }
}

#[test]
fn the_hooks_work_as_the_ais_run_them() {
    let home = home();
    home.ok(&["safe-stop", "on", "--yes"]);
    fs::write(home.project.join("menu.txt"), "only copy\n").unwrap();
    let input = home.before("rm menu.txt");
    let output = home.hook(home.grace(), "claude-code", "pre-tool-use", &input);
    assert_eq!(said(&output), (String::new(), String::new()));
    assert_eq!(home.checkpoints().len(), 2);

    let first = home.checkpoints()[1].id.clone();
    let seen = checkpoints::preview(&home.project, &first).unwrap().seen;
    let now = grace_core::timefmt::now_ms();
    safe_stop::go_back(
        &home.grace_home(),
        &home.project,
        &first,
        &seen,
        true,
        None,
        now,
    )
    .unwrap();
    let input = json!({ "session_id": "s1", "cwd": home.project, "prompt": "Go on" }).to_string();
    let tell = || {
        let output = home.hook(home.grace(), "codex", "user-prompt-submit", &input);
        said(&output).0
    };
    let told: Value = serde_json::from_str(&tell()).unwrap();
    let told = &told["hookSpecificOutput"];
    assert_eq!(told["hookEventName"], "UserPromptSubmit");
    assert!(
        told["additionalContext"]
            .as_str()
            .unwrap()
            .contains("Safe stop")
    );
    assert_eq!(tell(), "");
}

/// A broken call is no reason to stop anyone's work.
#[test]
fn a_hook_never_refuses_whatever_it_gets() {
    let home = home();
    home.ok(&["safe-stop", "on", "--yes"]);
    for (ai, event, input) in [
        ("claude-code", "pre-tool-use", "not json"),
        ("claude-code", "pre-tool-use", ""),
        ("claude-code", "no-such-event", "{}"),
        ("gemini", "pre-tool-use", "{}"),
        ("--help", "--nope", "{}"),
    ] {
        let output = home.hook(home.grace(), ai, event, input);
        assert_eq!(said(&output), (String::new(), String::new()));
    }
    let bare = home.grace().arg("safe-stop-for").output().unwrap();
    assert!(bare.status.success());
}

/// Git that hangs, such as on a network drive: the command goes ahead in
/// time, and git doesn't go on by itself.
#[cfg(unix)]
#[test]
fn a_command_goes_ahead_when_git_hangs() {
    use std::os::unix::fs::PermissionsExt;
    let home = home();
    home.ok(&["safe-stop", "on", "--yes"]);
    let slow = home.dir.path().join("slow");
    fs::create_dir(&slow).unwrap();
    let program = slow.join("git");
    let pid = home.dir.path().join("pid");
    let script = format!(
        "#!/bin/sh\necho $$ > '{}'\nexec /bin/sleep 20\n",
        pid.display()
    );
    fs::write(&program, script).unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = home.grace();
    command.env("PATH", &slow);
    let started = Instant::now();
    let input = home.before("rm -rf .");
    home.hook(command, "claude-code", "pre-tool-use", &input);
    let took = started.elapsed();
    assert!(took >= std::time::Duration::from_millis(1900), "{took:?}");
    assert!(took < std::time::Duration::from_secs(4), "{took:?}");
    let pid = fs::read_to_string(pid).unwrap();
    let alive = Command::new("/bin/sh")
        .args(["-c", &format!("kill -0 {}", pid.trim())])
        .output();
    assert!(!alive.unwrap().status.success(), "git was left running");
    let state: Value = serde_json::from_str(&home.ok(&["safe-stop", "--json"])).unwrap();
    assert_eq!(state["missed"][0]["kind"], "missed");
    assert!(home.ok(&["safe-stop"]).contains("without a save point"));
}

#[test]
fn the_uninstaller_takes_its_hooks_out() {
    let home = home();
    home.ok(&["safe-stop", "on", "--yes"]);
    assert!(home.codex().contains("safe-stop"));
    let out = home.ok(&["hook", "remove", "--all"]);
    assert!(
        out.contains("settings.local.json") && out.contains("hooks.json"),
        "{out}"
    );
    home.ok(&["hook", "remove", "--all", "--yes"]);
    assert!(!home.claude().contains("safe-stop") && !home.codex().contains("safe-stop"));
}

/// At most 30 ms of Grace's own time, as for her other hook: where Safe stop
/// is off, and for a command that isn't risky where it's on.
#[test]
#[ignore = "speed check: run in release with --ignored --nocapture"]
fn a_hook_with_nothing_to_do_is_quick() {
    let home = home();
    let measure = |what: &str| {
        let mut took: Vec<f64> = Vec::new();
        for command in ["ls -la", "rm -rf build"].iter().cycle().take(100) {
            if what == "on" && command.starts_with("rm") {
                continue;
            }
            let input = home.before(command);
            let started = Instant::now();
            home.hook(home.grace(), "codex", "pre-tool-use", &input);
            took.push(started.elapsed().as_secs_f64() * 1000.0);
        }
        took.sort_by(f64::total_cmp);
        let (half, most) = (took[took.len() / 2], took[took.len() * 95 / 100]);
        println!("Safe stop {what}: start to exit p50 {half:.1} ms, p95 {most:.1} ms");
        assert!(most <= 30.0);
    };
    measure("off");
    home.ok(&["safe-stop", "on", "--yes"]);
    measure("on");
}
