//! The `grace` binary against a fake home folder (with a space in its name).

use grace_core::changes::{self, Structural};
use grace_core::claude_settings::{self, HookPlan};
use grace_core::codex_settings::{self, CodexHooks};
use grace_core::store::Store;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::Duration;

#[path = "../../grace-core/tests/bisect_chats/mod.rs"]
mod bisect_chats;
#[path = "../../grace-core/tests/chat/mod.rs"]
mod chat;
#[path = "../../grace-core/tests/standin/mod.rs"]
mod standin;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/claude_code")
        .join(name)
}

struct FakeHome {
    _dir: tempfile::TempDir,
    home: PathBuf,
    grace_home: PathBuf,
    local: PathBuf,
    empty: PathBuf,
}

fn fake_home() -> FakeHome {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Test User");
    let grace_home = dir.path().join("grace home");
    let local = dir.path().join("local");
    let empty = dir.path().join("empty");
    for folder in [&home, &local, &empty] {
        fs::create_dir_all(folder).unwrap();
    }
    let project = home.join(".claude/projects/C--Users-Test-User-Projects-Maple---Moss");
    fs::create_dir_all(&project).unwrap();
    fs::copy(
        fixture("basic.jsonl"),
        project.join("11111111-1111-4111-8111-111111111111.jsonl"),
    )
    .unwrap();

    let day = home.join(".codex/sessions/2026/08/18");
    fs::create_dir_all(&day).unwrap();
    fs::write(
        day.join("rollout-2026-08-18T13-48-50-01a2c000-0000-7000-8000-000000000001.jsonl"),
        "{\"timestamp\":\"2026-08-18T08:18:50Z\",\"type\":\"session_meta\",\"payload\":{\"originator\":\"codex_vscode\",\"cli_version\":\"0.146.0-alpha.3.1\"}}\n",
    )
    .unwrap();
    // A credential file Grace must never open.
    fs::write(
        home.join(".codex/auth.json"),
        r#"{"token":"SENTINEL-NEVER-READ"}"#,
    )
    .unwrap();
    fs::create_dir_all(home.join(".gemini/antigravity-cli/conversations")).unwrap();

    FakeHome {
        _dir: dir,
        home,
        grace_home,
        local,
        empty,
    }
}

impl FakeHome {
    fn grace(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_grace"));
        command
            .env("GRACE_HOME", &self.grace_home)
            .env("GRACE_DISCOVERY_HOME", &self.home)
            .env("CLAUDE_CONFIG_DIR", self.home.join(".claude"))
            .env("CODEX_HOME", self.home.join(".codex"))
            .env("LOCALAPPDATA", &self.local)
            .env("PATH", &self.empty)
            .env("GRACE_OLLAMA_ADDR", "127.0.0.1:9");
        command
    }
}

#[test]
fn doctor_json_lists_five_tools() {
    let home = fake_home();
    let out = home.grace().args(["doctor", "--json"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(!text.contains("SENTINEL"));
    let report: Value = serde_json::from_str(&text).unwrap();
    let tools = report["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 5);
    let tool = |id: &str| tools.iter().find(|t| t["tool"] == id).unwrap().clone();

    let claude = tool("claude_code");
    assert_eq!(claude["found"], true);
    assert_eq!(claude["sessions"], 1);
    assert_eq!(claude["version"], "2.1.330");
    assert_eq!(claude["readable_now"], true);
    let codex = tool("codex");
    assert_eq!(codex["found"], true);
    assert_eq!(codex["sessions"], 1);
    assert_eq!(codex["version"], "0.146.0-alpha.3.1");
    assert_eq!(codex["readable_now"], true);
    assert_eq!(tool("antigravity")["found"], true);
    assert_eq!(tool("ollama")["found"], false);
    assert_eq!(tool("cursor")["found"], false);
}

#[test]
fn doctor_table_is_plain_words() {
    let home = fake_home();
    let out = home.grace().arg("doctor").output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("nothing was changed"), "{text}");
    assert!(text.contains("Claude Code"), "{text}");
    assert!(text.contains("Ollama       not found"), "{text}");
}

#[test]
fn sessions_json_lists_fixture_sessions() {
    let home = fake_home();
    let out = home.grace().args(["sessions", "--json"]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rows: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["title"], "Fix the sprite sheet");
    assert_eq!(rows[0]["project_name"], "Maple & Moss");
    assert_eq!(rows[0]["turns"], 2);

    let again = home.grace().arg("sessions").output().unwrap();
    let text = String::from_utf8_lossy(&again.stdout);
    assert!(text.contains("Fix the sprite sheet"), "{text}");
    assert!(text.contains("2 turns"), "{text}");

    let (ok, out, err) = run(home.grace().args(["sessions", "--search", "saffron"]));
    assert!(ok, "{err}");
    assert_eq!(out, "No sessions match.\n");
}

#[test]
fn with_nothing_to_show_yet_the_commands_name_the_ais_that_grace_reads() {
    let home = fake_home();
    let start = |ais: &str| format!("Start a chat in {ais} and Grace will pick it up.");
    let (ok, out, err) = run(home.grace().args(["sessions", "--no-scan"]));
    assert!(ok, "{err}");
    assert_eq!(out, format!("No sessions yet. {}\n", start("Claude Code")));

    read_codex_too(&home);
    let (_, out, _) = run(home.grace().args(["sessions", "--no-scan"]));
    let both = start("Claude Code or Codex");
    assert_eq!(out, format!("No sessions yet. {both}\n"));
    let (ok, _, err) = run(home.grace().args(["resume", "--no-scan"]));
    assert!(!ok);
    assert!(
        err.contains(&format!("Grace hasn't seen any AI sessions yet. {both}")),
        "{err}"
    );

    let neither = "[tools.claude_code]\nenabled = false\n";
    fs::write(home.grace_home.join("config.toml"), neither).unwrap();
    let (_, out, _) = run(home.grace().args(["sessions", "--no-scan"]));
    assert_eq!(
        out,
        "No sessions yet. Grace isn't reading any AI's sessions. Turn one on in the app, under Connections.\n"
    );
}

#[test]
fn a_project_without_a_session_says_so_whatever_the_ai() {
    let home = fake_home();
    let project = project_with_agents(&home);
    assert!(run(home.grace().args(["init", "--project"]).arg(&project)).0);
    let (ok, _, err) = run(home.grace().args(["manifest", "--project"]).arg(&project));
    assert!(!ok);
    assert!(
        err.contains(
            "No session found for this project. Pass --session with an ID from `grace sessions`."
        ),
        "{err}"
    );
}

fn http(port: u16, request: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(15)))
        .unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let status = response
        .split(' ')
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let body = response
        .split_once("\r\n\r\n")
        .map(|(_, body)| body.to_string())
        .unwrap_or_default();
    (status, body)
}

/// Starts `grace serve` and waits until it says where it runs.
fn serve(home: &FakeHome, stderr: Stdio) -> (Child, BufReader<ChildStdout>, u16) {
    let mut child = home
        .grace()
        .args(["serve", "--port", "0", "--token", "test-token"])
        .stdout(Stdio::piped())
        .stderr(stderr)
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    reader.read_line(&mut first).unwrap();
    let port: u16 = first
        .split("127.0.0.1:")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .and_then(|port| port.parse().ok())
        .unwrap_or_else(|| panic!("no port in {first:?}"));
    assert!(first.contains("#token=test-token"), "{first}");
    (child, reader, port)
}

#[test]
fn serve_logs_a_check_that_failed() {
    let home = fake_home();
    fs::create_dir_all(&home.grace_home).unwrap();
    fs::write(home.grace_home.join("config.toml"), "onboarding_done = ").unwrap();
    let (mut child, reader, port) = serve(&home, Stdio::piped());
    let call = |method: &str| {
        let head = format!("{method} /api/scan HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
        let auth = "Authorization: Bearer test-token\r\nContent-Length: 0\r\n";
        http(port, &format!("{head}{auth}Connection: close\r\n\r\n")).1
    };
    call("POST");
    for _ in 0..200 {
        if call("GET").contains("\"running\":false") {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.kill().unwrap();
    let mut log = String::new();
    let mut stderr = child.stderr.take().unwrap();
    stderr.read_to_string(&mut log).unwrap();
    let _ = child.wait();
    drop(reader);
    assert!(
        log.contains("Grace couldn't check your sessions: "),
        "{log}"
    );
    assert!(log.contains("isn't valid TOML"), "{log}");
}

#[test]
fn commands_name_a_tool_they_cannot_read() {
    let home = fake_home();
    let projects = home.home.join(".claude/projects");
    fs::remove_dir_all(&projects).unwrap();
    fs::write(&projects, "not a folder").unwrap();
    // Neither may pass off finding nothing as there being nothing.
    for command in ["sessions", "incidents"] {
        let out = home.grace().arg(command).output().unwrap();
        let log = String::from_utf8_lossy(&out.stderr);
        assert!(
            log.contains("Couldn't read all of Claude Code's sessions: couldn't list"),
            "{command}: {log}"
        );
        assert!(!log.contains("Couldn't read a session"), "{command}: {log}");
    }
}

#[test]
fn serve_requires_token_and_local_host() {
    let home = fake_home();
    let (mut child, reader, port) = serve(&home, Stdio::null());

    let get = |path: &str, extra: &str| {
        http(
            port,
            &format!(
                "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra}Connection: close\r\n\r\n"
            ),
        )
    };
    let auth = "Authorization: Bearer test-token\r\n";
    assert_eq!(get("/api/health", "").0, 401);
    let (status, body) = get("/api/health", auth);
    assert_eq!(status, 200);
    assert!(body.contains("\"ok\":true"), "{body}");
    let (status, _) = http(
        port,
        "GET /api/health HTTP/1.1\r\nHost: evil.example\r\nAuthorization: Bearer test-token\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(status, 403, "DNS-rebinding style Host must be refused");
    let (status, _) = get(
        "/api/health",
        &format!("{auth}Origin: https://evil.example\r\n"),
    );
    assert_eq!(status, 403, "unknown origins must be refused");
    let (status, body) = get("/api/sessions", auth);
    assert_eq!(status, 200);
    assert!(body.contains('['), "{body}");
    assert_eq!(get("/", "").0, 200);

    child.kill().unwrap();
    let _ = child.wait();
    drop(reader);
}

/// A project folder (with `&` and a space in its name) holding an AGENTS.md.
fn project_with_agents(home: &FakeHome) -> PathBuf {
    let project = home.home.join("Projects").join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("AGENTS.md"),
        "# Agents\r\n\r\n- Spec: docs/SPEC.md\r\n- [R1] Use pnpm, never npm.\r\n- [R2] Never edit migrations/.\r\n",
    )
    .unwrap();
    fs::write(
        project.join("CLAUDE.md"),
        "- [R3] Write tests first.\n- [R1] Clash with AGENTS.md.\n",
    )
    .unwrap();
    project
}

fn run(command: &mut Command) -> (bool, String, String) {
    let output = command.output().unwrap();
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn init_imports_rules_from_agents_md_and_claude_md() {
    let home = fake_home();
    let project = project_with_agents(&home);
    let (ok, out, err) = run(home.grace().args(["init", "--project"]).arg(&project));
    assert!(ok, "{err}");
    assert!(out.contains("4 rules"), "{out}");
    assert!(out.contains("R1  Use pnpm, never npm."), "{out}");
    assert!(out.contains("R3  Write tests first."), "{out}");
    // A clashing ID gets the next free one instead of overwriting R1.
    assert!(out.contains("R4  Clash with AGENTS.md."), "{out}");
    let keep = fs::read_to_string(project.join(".grace/keep.toml")).unwrap();
    assert!(keep.contains("project = \"Maple & Moss\""), "{keep}");

    let (ok, out, _) = run(home.grace().args(["init", "--project"]).arg(&project));
    assert!(ok);
    assert!(out.contains("already has rules"), "{out}");
}

#[test]
fn keep_add_decide_and_list() {
    let home = fake_home();
    let project = project_with_agents(&home);
    assert!(run(home.grace().args(["init", "--project"]).arg(&project)).0);

    let (ok, out, err) = run(home
        .grace()
        .args([
            "keep",
            "add",
            "Keep secrets out of logs.",
            "--pin",
            "--project",
        ])
        .arg(&project));
    assert!(ok, "{err}");
    assert_eq!(out.trim(), "Added R5: Keep secrets out of logs.");
    let (ok, out, _) = run(home
        .grace()
        .args(["decide", "Use PostgreSQL, not MySQL.", "--project"])
        .arg(&project));
    assert!(ok);
    assert_eq!(out.trim(), "Recorded D1: Use PostgreSQL, not MySQL.");

    let (ok, out, _) = run(home
        .grace()
        .args(["keep", "list", "--json", "--project"])
        .arg(&project));
    assert!(ok);
    let rules: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(rules.as_array().unwrap().len(), 5);
    assert_eq!(rules[4]["id"], "R5");
    assert_eq!(rules[4]["pinned"], true);

    let (ok, out, _) = run(home
        .grace()
        .args(["keep", "list", "--project"])
        .arg(&project));
    assert!(ok);
    assert!(
        out.contains("R5  Keep secrets out of logs. (pinned)"),
        "{out}"
    );
}

#[test]
fn keep_add_with_a_watched_check() {
    let home = fake_home();
    let project = project_with_agents(&home);
    assert!(run(home.grace().args(["init", "--project"]).arg(&project)).0);

    let (ok, out, err) = run(home
        .grace()
        .args([
            "keep",
            "add",
            "Never install with npm.",
            "--check",
            r"bash_forbid=\bnpm install\b",
            "--project",
        ])
        .arg(&project));
    assert!(ok, "{err}");
    assert!(
        out.starts_with("Added R5: Never install with npm."),
        "{out}"
    );
    let (ok, _, err) = run(home
        .grace()
        .args([
            "keep",
            "add",
            "Run pnpm test before git commit.",
            "--check",
            r"require_before=\bpnpm test\b => \bgit commit\b",
            "--project",
        ])
        .arg(&project));
    assert!(ok, "{err}");

    let (ok, out, _) = run(home
        .grace()
        .args(["keep", "list", "--json", "--project"])
        .arg(&project));
    assert!(ok);
    let rules: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        rules[4]["check"],
        json!({ "type": "bash_forbid", "pattern": r"\bnpm install\b", "block": false })
    );
    assert_eq!(
        rules[5]["check"],
        json!({ "type": "require_before", "first": r"\bpnpm test\b", "then": r"\bgit commit\b", "block": false })
    );
    let keep = fs::read_to_string(project.join(".grace/keep.toml")).unwrap();
    assert!(keep.contains(r"pattern = '\bnpm install\b'"), "{keep}");
}

#[test]
fn keep_add_refuses_a_bad_check_in_plain_words() {
    let home = fake_home();
    let project = project_with_agents(&home);
    assert!(run(home.grace().args(["init", "--project"]).arg(&project)).0);
    let before = fs::read(project.join(".grace/keep.toml")).unwrap();

    let (ok, _, err) = run(home
        .grace()
        .args([
            "keep",
            "add",
            "A.",
            "--check",
            "bash_forbid=(npm",
            "--project",
        ])
        .arg(&project));
    assert!(!ok);
    assert!(err.contains("can't read") && err.contains("(npm"), "{err}");
    let (ok, _, err) = run(home
        .grace()
        .args(["keep", "add", "A.", "--check", "npm install", "--project"])
        .arg(&project));
    assert!(!ok);
    assert!(err.contains("bash_forbid="), "{err}");
    assert_eq!(
        fs::read(project.join(".grace/keep.toml")).unwrap(),
        before,
        "nothing is saved"
    );
}

#[test]
fn keep_sync_previews_without_touching_agents_md() {
    let home = fake_home();
    let project = project_with_agents(&home);
    assert!(run(home.grace().args(["init", "--project"]).arg(&project)).0);
    let before = fs::read(project.join("AGENTS.md")).unwrap();

    let (ok, out, err) = run(home
        .grace()
        .args(["keep", "sync", "--project"])
        .arg(&project));
    assert!(ok, "{err}");
    assert!(out.contains("<!-- grace:begin"), "{out}");
    assert!(out.contains("- [R4] Clash with AGENTS.md."), "{out}");
    assert_eq!(
        fs::read(project.join("AGENTS.md")).unwrap(),
        before,
        "sync must only preview for now"
    );
}

#[test]
fn keep_commands_explain_a_project_without_rules() {
    let home = fake_home();
    let project = home.home.join("Projects").join("Empty");
    fs::create_dir_all(&project).unwrap();
    let (ok, _, err) = run(home
        .grace()
        .args(["keep", "add", "Anything.", "--project"])
        .arg(&project));
    assert!(!ok);
    assert!(err.contains("grace init"), "{err}");
}

#[test]
fn keep_sync_writes_the_block_and_undo_restores_agents_md() {
    let home = fake_home();
    let project = project_with_agents(&home);
    assert!(run(home.grace().args(["init", "--project"]).arg(&project)).0);
    let before = fs::read(project.join("AGENTS.md")).unwrap();

    let (ok, out, err) = run(home
        .grace()
        .args(["keep", "sync", "--yes", "--project"])
        .arg(&project));
    assert!(ok, "{err}");
    assert!(out.contains("grace undo 1"), "{out}");
    let after = fs::read_to_string(project.join("AGENTS.md")).unwrap();
    assert!(
        after.starts_with("# Agents\r\n"),
        "text outside the block must stay: {after}"
    );
    assert!(
        after.contains("- [R4] Clash with AGENTS.md.\r\n"),
        "{after}"
    );

    let (ok, out, _) = run(home
        .grace()
        .args(["keep", "sync", "--yes", "--project"])
        .arg(&project));
    assert!(ok);
    assert!(out.contains("already has these rules"), "{out}");

    let (ok, out, _) = run(home.grace().arg("changes"));
    assert!(ok);
    assert!(out.contains("1  ") && out.contains("AGENTS.md"), "{out}");

    let (ok, out, err) = run(home.grace().args(["undo", "1"]));
    assert!(ok, "{err}");
    assert!(out.contains("Undid change 1"), "{out}");
    assert_eq!(fs::read(project.join("AGENTS.md")).unwrap(), before);

    let (ok, _, err) = run(home.grace().args(["undo", "1"]));
    assert!(!ok);
    assert!(err.contains("already undone"), "{err}");
}

fn project_with_rules(home: &FakeHome, pin_r2: bool) -> PathBuf {
    let folder = home
        .home
        .join(".claude/projects/C--Users-Test-User-Projects-Maple---Moss");
    fs::copy(
        fixture("delivery.jsonl"),
        folder.join("33333333-3333-4333-8333-333333333333.jsonl"),
    )
    .unwrap();
    let project = home.home.join("Projects").join("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    fs::write(
        project.join(".grace/keep.toml"),
        format!("version = 1\n[[rules]]\nid = \"R1\"\ntext = \"Use pnpm, never npm.\"\n[[rules]]\nid = \"R2\"\ntext = \"Never edit files in migrations/.\"\npinned = {pin_r2}\n"),
    )
    .unwrap();
    project
}

#[test]
fn manifest_shows_a_pinned_rule_lost_at_compaction_and_fails() {
    let home = fake_home();
    let project = project_with_rules(&home, true);
    let output = home
        .grace()
        .args([
            "manifest",
            "--session",
            "33333333-3333-4333-8333-333333333333",
            "--project",
        ])
        .arg(&project)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        output.status.code(),
        Some(1),
        "a lost pinned rule must fail: {out}"
    );
    assert!(out.contains("Context compacted (line 11)"), "{out}");
    assert!(out.contains("R2  lost (pinned)"), "{out}");
    assert!(out.contains("line 17"), "{out}");

    let (_, json, _) = run(home
        .grace()
        .args([
            "manifest",
            "--json",
            "--session",
            "33333333-3333-4333-8333-333333333333",
            "--project",
        ])
        .arg(&project));
    let report: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(report["checks"][1]["deliveries"][1]["status"], "lost");
}

/// Codex keeps no requests, so its answers show what its model had.
#[test]
fn manifest_checks_a_codex_chat() {
    let home = fake_home();
    fs::create_dir_all(&home.grace_home).unwrap();
    let config = "[tools.codex]\nenabled = true\n";
    fs::write(home.grace_home.join("config.toml"), config).unwrap();
    let project = project_with_rules(&home, true);
    let folder = full_name(&project);
    let with = |rules: &str| {
        let text = chat::wrapped(&folder, rules);
        chat::given("user", &[("agents_md.instructions", &text)])
    };
    let lines = [
        with("- [R1] Use pnpm, never npm.\n- [R2] Never edit files in migrations/."),
        chat::prompt("Add a price to every item."),
        chat::said("assistant", "Every item has a price."),
        with(&chat::replaced("- [R1] Use pnpm, never npm.")),
        chat::said("assistant", "One rule now."),
        ("compacted", json!({ "message": "A summary." })),
        chat::said("assistant", "Where were we?"),
    ];
    let id = "01a2c000-0000-7000-8000-000000000002";
    let day = home.home.join(".codex/sessions/2026/12/29");
    fs::create_dir_all(&day).unwrap();
    let file = day.join(format!("rollout-2026-12-29T10-00-00-{id}.jsonl"));
    fs::write(file, chat::text(&folder, &json!({ "id": id }), &lines)).unwrap();
    let (ok, out, err) = run(home
        .grace()
        .args(["manifest", "--session", id, "--project"])
        .arg(&project));
    let (_, checks) = out.split_once('\n').unwrap();
    assert_eq!(
        checks.replace('\r', ""),
        "
Session started (line 2): first answer at line 4; loaded AGENTS.md
  R1  reached
  R2  reached (pinned)

AGENTS.md changed (line 5): first answer at line 6; loaded AGENTS.md
  R1  reached
  R2  lost (pinned)

Context compacted (line 7): first answer at line 8
  Codex didn't write down what it kept when it compacted this chat.
  R1  couldn't check
  R2  couldn't check (pinned)
",
        "{err}"
    );
    assert!(ok, "nobody knows whether it's lost now: {err}");
}

/// A session that moved to another folder leaves its older copy behind. In
/// its first folder that copy is still the latest session.
#[test]
fn manifest_finds_a_session_that_moved_to_another_folder() {
    let home = fake_home();
    let project = project_with_rules(&home, true);
    // The delivery fixture's session ran in the project's own folder here.
    let folder = home.home.join(".claude/projects");
    let id = "33333333-3333-4333-8333-333333333333";
    let text = fs::read_to_string(fixture("delivery.jsonl"))
        .unwrap()
        .replace("\r\n", "\n");
    let in_folder = |folder: &Path| {
        let escaped = serde_json::to_string(&full_name(folder)).unwrap();
        text.replace(
            r"C:\\Users\\Test User\\Projects\\Maple & Moss",
            &escaped[1..escaped.len() - 1],
        )
    };
    let moved = home.home.join("Projects").join("Moved");
    fs::create_dir_all(&moved).unwrap();
    fs::remove_dir_all(folder.join("C--Users-Test-User-Projects-Maple---Moss")).unwrap();
    for (name, text) in [
        ("maple", in_folder(&project)),
        (
            "moved",
            in_folder(&moved).replace("2026-11-25", "2026-11-26"),
        ),
    ] {
        fs::create_dir_all(folder.join(name)).unwrap();
        fs::write(folder.join(name).join(format!("{id}.jsonl")), text).unwrap();
    }

    let manifest = |more: &[&str]| {
        let mut command = home.grace();
        command
            .arg("manifest")
            .args(more)
            .arg("--project")
            .arg(&project);
        let output = command.output().unwrap();
        let err = String::from_utf8_lossy(&output.stderr).into_owned();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned() + &err,
        )
    };
    let (code, out) = manifest(&[]);
    assert!(out.contains("R2  lost (pinned)"), "{out}");
    assert_eq!(code, Some(1), "{out}");

    // By Grace's number too, which `grace sessions --json` prints.
    let store = Store::open(&home.grace_home.join("grace.db")).unwrap();
    let query = grace_core::store::SessionQuery {
        project: Some(full_name(&project)),
        ..Default::default()
    };
    let number = store.list_sessions(&query).unwrap()[0].id.to_string();
    let (_, out) = manifest(&["--session", &number]);
    assert!(out.contains("R2  lost (pinned)"), "{out}");
}

#[test]
fn manifest_passes_when_no_pinned_rule_is_lost() {
    let home = fake_home();
    let project = project_with_rules(&home, false);
    let (ok, out, err) = run(home
        .grace()
        .args([
            "manifest",
            "--session",
            "33333333-3333-4333-8333-333333333333",
            "--project",
        ])
        .arg(&project));
    assert!(ok, "{out}{err}");
    assert!(out.contains("R2  lost"), "{out}");
}

fn project_with_blocks(home: &FakeHome) -> PathBuf {
    let project = home.home.join("Projects").join("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    fs::write(
        project.join(".grace/keep.toml"),
        r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm install\b', block = true }
[[rules]]
id = "R2"
text = "Never edit files in migrations/."
check = { type = "path_forbid", glob = "migrations/**", block = true }
"#,
    )
    .unwrap();
    project
}

/// Runs `grace hook claude-code EVENT` with `input` on stdin: (exit code, stdout).
fn hook(home: &FakeHome, event: &str, input: &str) -> (Option<i32>, String) {
    hook_for(home, "claude-code", event, input)
}

fn hook_for(home: &FakeHome, ai: &str, event: &str, input: &str) -> (Option<i32>, String) {
    let mut child = home
        .grace()
        .args(["hook", ai, event])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

#[test]
fn hook_prints_claude_codes_deny_json() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let call = |command: &str| {
        json!({
            "session_id": "s1", "transcript_path": "", "cwd": project,
            "hook_event_name": "PreToolUse", "permission_mode": "default",
            "tool_name": "Bash", "tool_input": { "command": command, "description": "x" },
            "tool_use_id": "toolu_1"
        })
        .to_string()
    };
    let (code, out) = hook(&home, "pre-tool-use", &call("npm install left-pad"));
    assert_eq!(code, Some(0));
    let reply: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(
        reply,
        json!({ "hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": "R1: Use pnpm, never npm."
        }})
    );
    // Allowed: nothing printed.
    assert_eq!(
        hook(&home, "pre-tool-use", &call("pnpm install")),
        (Some(0), String::new())
    );
    // Whatever goes wrong, the call goes ahead.
    assert_eq!(
        hook(&home, "pre-tool-use", "not JSON"),
        (Some(0), String::new())
    );
    assert_eq!(
        hook(&home, "post-tool-use", &call("npm install")),
        (Some(0), String::new())
    );

    let log = grace_core::hooklog::read_since(&home.grace_home, 0).unwrap();
    let decisions: Vec<_> = log.entries.iter().map(|e| e.decision).collect();
    use grace_core::hooklog::Decision;
    assert_eq!(
        decisions,
        [Decision::Deny, Decision::Allow, Decision::Error]
    );
}

/// Codex takes the same answers, but doesn't tell its model which of the
/// commands it ran was refused.
#[test]
fn hook_answers_codex_too() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let call = |command: &str| {
        json!({
            "session_id": "s1", "transcript_path": null, "cwd": project,
            "hook_event_name": "PreToolUse", "tool_name": "Bash",
            "tool_input": { "command": command }, "tool_use_id": "exec-1"
        })
        .to_string()
    };
    let ask = |event: &str, input: &str| hook_for(&home, "codex", event, input);
    let (code, out) = ask("pre-tool-use", &call("npm install left-pad"));
    assert_eq!(code, Some(0));
    let reply: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(
        reply["hookSpecificOutput"]["permissionDecisionReason"],
        "R1: Use pnpm, never npm. (Grace stopped `npm install`.)"
    );
    // Allowed, or whatever goes wrong: nothing printed, and the call goes ahead.
    let nothing = (Some(0), String::new());
    assert_eq!(ask("pre-tool-use", &call("pnpm install")), nothing);
    assert_eq!(ask("pre-tool-use", "not JSON"), nothing);
    assert_eq!(ask("stop", &call("npm install")), nothing);

    let log = grace_core::hooklog::read_since(&home.grace_home, 0).unwrap();
    let entries: Vec<_> = log.entries.iter().map(|e| (e.ai, e.decision)).collect();
    use grace_core::hooklog::Decision;
    let codex = grace_core::ToolId::Codex;
    assert_eq!(
        entries,
        [
            (codex, Decision::Deny),
            (codex, Decision::Allow),
            (codex, Decision::Error)
        ]
    );
    let why = log.entries[2].error.as_deref().unwrap();
    assert!(why.contains("what Codex sent"), "{why}");
}

/// Grace's hooks in the project's Claude Code settings, running this build.
fn install_hooks(project: &Path, matcher: &str) -> String {
    install_hooks_running(project, matcher, Path::new(env!("CARGO_BIN_EXE_grace")))
}

fn install_hooks_running(project: &Path, matcher: &str, program: &Path) -> String {
    let plan = HookPlan {
        pre_tool_use: Some(matcher.into()),
        session_start_compact: true,
        ..HookPlan::default()
    };
    install_plan(project, &plan, program)
}

/// Grace's hook entries, written as Grace writes them, running `program`.
fn install_plan(project: &Path, plan: &HookPlan, program: &Path) -> String {
    let text = claude_settings::with_grace_hooks(None, program, plan)
        .unwrap()
        .unwrap();
    let path = claude_settings::settings_path(project);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, &text).unwrap();
    text
}

#[test]
fn self_test_runs_only_graces_own_program() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    // A settings file can name any program as Grace's hook. This one would
    // refuse every sample if it ran, but it's neither the copy in Grace's
    // folder nor the program running the test.
    let other = home
        .home
        .join("Downloads")
        .join(Path::new(env!("CARGO_BIN_EXE_grace")).file_name().unwrap());
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_grace"), &other).unwrap();
    install_hooks_running(
        &project,
        "Bash|PowerShell|Edit|Write|MultiEdit|NotebookEdit",
        &other,
    );
    let output = home
        .grace()
        .args(["hook", "self-test", "--project"])
        .arg(&project)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(out.contains("R1  let through"), "{out}");
    assert!(
        out.contains("runs another program as Grace's hook, so Grace didn't run it"),
        "{out}"
    );
}

/// A project's settings can start Grace's own program too, to do something
/// else. Here it would take her hooks out of every project.
#[test]
fn self_test_starts_graces_program_only_as_the_hook() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let grace = Path::new(env!("CARGO_BIN_EXE_grace"));
    install_hooks_running(&project, "Bash|Edit|Write", grace);
    let path = project.join(".claude/settings.local.json");
    let settings = fs::read_to_string(&path).unwrap();
    let other = r#"hook remove --all \"hook claude-code pre-tool-use\""#;
    let changed = settings.replace("hook claude-code pre-tool-use", other);
    assert_ne!(settings, changed);
    fs::write(&path, &changed).unwrap();
    let output = home
        .grace()
        .args(["hook", "self-test", "--project"])
        .arg(&project)
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(
        out.contains("runs another program as Grace's hook"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), changed);
}

#[test]
fn self_test_fails_when_a_block_is_off() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    install_hooks(
        &project,
        "Bash|PowerShell|Edit|Write|MultiEdit|NotebookEdit",
    );
    let (ok, out, err) = run(home
        .grace()
        .args(["hook", "self-test", "--project"])
        .arg(&project));
    assert!(ok, "{out}{err}");
    assert!(out.contains("R1") && out.contains("R2"), "{out}");
    // Its sample calls don't count as blocks.
    assert!(!home.grace_home.join("logs").exists());

    // A hook command that never refuses, as when Grace's hook is off.
    let output = home
        .grace()
        .args(["hook", "self-test", "--project"])
        .arg(&project)
        .arg("--")
        .arg(env!("CARGO_BIN_EXE_grace"))
        .args(["hook", "claude-code", "session-start"])
        .output()
        .unwrap();
    let out = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(1), "{out}");
    assert!(out.contains("R1") && out.contains("R2"), "{out}");
}

#[test]
fn self_test_follows_the_installed_entry() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let self_test = || {
        let output = home
            .grace()
            .args(["hook", "self-test", "--project"])
            .arg(&project)
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    };
    // Not in Claude Code's settings: no block can refuse anything.
    let (code, out) = self_test();
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("R1  let through"), "{out}");
    assert!(
        out.contains("Grace's hook isn't in Claude Code's settings for this project."),
        "{out}"
    );

    // Installed for commands only: an edit never reaches the hook.
    install_hooks(&project, "Bash|PowerShell");
    let (code, out) = self_test();
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("R1  refused"), "{out}");
    assert!(out.contains("R2  let through"), "{out}");
    assert!(
        out.contains("Claude Code doesn't run Grace's hook for Edit calls in this project."),
        "{out}"
    );
}

/// Grace's hooks in Codex's settings beside what's there, running this build.
fn install_in_codex(home: &FakeHome) -> PathBuf {
    let path = codex_settings::hooks_path(&home.home.join(".codex"));
    let both = CodexHooks {
        pre_tool_use: true,
        session_start: true,
    };
    let now = fs::read_to_string(&path).ok();
    let grace = Path::new(env!("CARGO_BIN_EXE_grace"));
    let text = codex_settings::with_grace_hooks(now.as_deref(), grace, both).unwrap();
    fs::write(&path, text.unwrap()).unwrap();
    path
}

/// Codex asks about a call in its own words, and runs a hook only once it's
/// trusted.
#[test]
fn self_test_covers_codex_too() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let rules = project.join(".grace/keep.toml");
    let text = fs::read_to_string(&rules).unwrap()
        + r#"[[rules]]
id = "R3"
text = "Prices are in rupees."
check = { type = "text_forbid", pattern = '\$\d', block = true }
"#;
    fs::write(&rules, text).unwrap();
    read_codex_too(&home);
    let plan = HookPlan {
        pre_tool_use: Some("Bash|PowerShell|Edit|Write|MultiEdit|NotebookEdit".into()),
        session_start_brief: true,
        ..HookPlan::default()
    };
    let grace = env!("CARGO_BIN_EXE_grace");
    install_plan(&project, &plan, Path::new(grace));
    let self_test = |more: &[&str]| {
        let mut command = home.grace();
        command.args(["hook", "self-test", "--project"]);
        let (ok, out, err) = run(command.arg(&project).args(more));
        assert_eq!(err, "");
        (ok, out.replace('\r', ""))
    };
    let refused = "3 of 3 blocks refused their sample call.\n";
    let by_ai = |out: &str| {
        let (claude, codex) = out.split_once("\nCodex\n").expect(out);
        let note = "A new session gets the note on where you left off.\n";
        let all_well = format!("{refused}{note}");
        assert!(claude.starts_with("Claude Code\nR1  refused"), "{out}");
        assert!(claude.ends_with(&all_well), "{out}");
        (codex.to_string(), all_well)
    };
    let (ok, out) = self_test(&[]);
    assert!(!ok, "{out}");
    let (codex, _) = by_ai(&out);
    assert!(codex.starts_with("R1  let through"), "{out}");
    let isnt_there = "Grace's hook isn't in Codex's settings.";
    assert_eq!(codex.matches(isnt_there).count(), 4, "{out}");

    install_in_codex(&home);
    let (ok, out) = self_test(&[]);
    assert!(!ok, "{out}");
    let (codex, _) = by_ai(&out);
    let waits =
        "is waiting in Codex for your Trust. Open Settings > Hooks there, and press Trust beside";
    let end = format!(
        "{refused}Grace's safety check {waits} “Checking your rules with Grace”.\n\
         A new session doesn't get the note on where you left off. Grace's note {waits} “Getting your notes from Grace”.\n"
    );
    assert!(codex.ends_with(&end), "{out}");

    // Codex has run both by now.
    for tool in ["Bash", "SessionStart"] {
        let entry = json!({
            "ts": grace_core::timefmt::now_rfc3339(), "ai": "codex", "project": null,
            "session_id": "s1", "tool_use_id": null, "input_hash": "", "tool": tool,
            "decision": "allow", "rule_id": null, "matched": null, "ms": 1.0, "error": null
        });
        let entry = serde_json::from_value(entry).unwrap();
        grace_core::hooklog::append(&home.grace_home, &entry).unwrap();
    }
    let (ok, out) = self_test(&[]);
    assert!(ok, "{out}");
    let (codex, all_well) = by_ai(&out);
    assert!(codex.starts_with("R1  refused"), "{out}");
    assert!(codex.ends_with(&all_well), "{out}");

    // One command by itself, whatever the settings say.
    let (ok, out) = self_test(&["--", grace, "hook", "codex", "pre-tool-use"]);
    assert!(ok && out.ends_with(refused), "{out}");
    let (ok, out) = self_test(&["--", grace, "hook", "codex", "session-start"]);
    assert!(!ok && out.contains("R2  let through"), "{out}");
}

#[test]
fn a_new_session_gets_where_you_left_off_and_the_self_test_covers_it() {
    let home = fake_home();
    let project = project_with_a_session(&home, "version = 1\n");
    // It works in a project without rules too.
    fs::remove_dir_all(project.join(".grace")).unwrap();
    let plan = HookPlan {
        session_start_brief: true,
        ..HookPlan::default()
    };
    install_plan(&project, &plan, Path::new(env!("CARGO_BIN_EXE_grace")));
    let below = Path::new(&full_name(&project)).join("src");
    let starts = || {
        let input = json!({
            "session_id": "new", "transcript_path": "", "cwd": below,
            "hook_event_name": "SessionStart", "source": "startup"
        });
        hook(&home, "session-start", &input.to_string())
    };
    assert_eq!(starts(), (Some(0), String::new()), "nothing read yet");

    let (ok, out, err) = run(home.grace().arg("resume").current_dir(&project));
    assert!(ok, "{out}{err}");
    let (code, out) = starts();
    assert_eq!(code, Some(0));
    let reply: Value = serde_json::from_str(out.trim()).unwrap();
    let note = reply["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        note.starts_with("Where you left off in Maple & Moss, from Grace, written "),
        "{note}"
    );
    assert!(note.contains("Last asked: “"), "{note}");

    let self_test = || {
        let mut command = home.grace();
        command
            .args(["hook", "self-test", "--project"])
            .arg(&project);
        run(&mut command)
    };
    let (ok, out, err) = self_test();
    assert!(ok, "{out}{err}");
    assert_eq!(
        out.trim(),
        "A new session gets the note on where you left off."
    );

    // Another program named as Grace's hook is never run, so the test fails.
    let other = home.home.join("Downloads").join("grace.exe");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::copy(env!("CARGO_BIN_EXE_grace"), &other).unwrap();
    install_plan(&project, &plan, &other);
    let (ok, out, _) = self_test();
    assert!(!ok, "{out}");
    assert!(
        out.contains("A new session doesn't get the note on where you left off.")
            && out.contains("runs another program as Grace's hook, so Grace didn't run it"),
        "{out}"
    );
}

#[test]
fn hook_remove_previews_then_removes() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let path = claude_settings::settings_path(&project);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let theirs =
        "{\n  \"permissions\": {\n    \"allow\": [\n      \"Bash(pnpm test)\"\n    ]\n  }\n}\n";
    let plan = HookPlan {
        pre_tool_use: Some("Bash|PowerShell".into()),
        session_start_compact: true,
        session_start_brief: true,
    };
    let grace = Path::new(env!("CARGO_BIN_EXE_grace"));
    let with = claude_settings::with_grace_hooks(Some(theirs), grace, &plan)
        .unwrap()
        .unwrap();
    fs::write(&path, &with).unwrap();
    let remove = |yes: bool| {
        let mut command = home.grace();
        command.args(["hook", "remove", "--project"]).arg(&project);
        if yes {
            command.arg("--yes");
        }
        run(&mut command)
    };

    let (ok, out, err) = remove(false);
    assert!(ok, "{out}{err}");
    assert!(out.contains("Nothing was changed."), "{out}");
    assert_eq!(fs::read_to_string(&path).unwrap(), with);

    let (ok, out, err) = remove(true);
    assert!(ok, "{out}{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
    assert!(out.contains("grace undo"), "{out}");

    let (ok, out, err) = remove(true);
    assert!(ok, "{out}{err}");
    assert!(out.contains("Grace's hooks aren't in"), "{out}");
}

/// The brief can be on in a project without rules, inside one that has them.
#[test]
fn hook_commands_use_the_nested_projects_own_settings() {
    let home = fake_home();
    let outer = project_with_blocks(&home);
    let outer_hooks = install_hooks(&outer, "Bash|PowerShell");
    let web = outer.join("web");
    let below = web.join("src");
    fs::create_dir_all(&below).unwrap();
    let plan = HookPlan {
        session_start_brief: true,
        ..HookPlan::default()
    };
    install_plan(&web, &plan, Path::new(env!("CARGO_BIN_EXE_grace")));

    let (_, out, err) = run(home
        .grace()
        .args(["hook", "self-test", "--project"])
        .arg(&below));
    assert!(
        out.contains("A new session gets the note on where you left off."),
        "{out}{err}"
    );
    let (ok, out, err) = run(home
        .grace()
        .args(["hook", "remove", "--yes", "--project"])
        .arg(&below));
    assert!(ok, "{out}{err}");
    let settings =
        |project: &Path| fs::read_to_string(claude_settings::settings_path(project)).unwrap();
    assert_eq!(settings(&web), "{}\n");
    assert_eq!(
        settings(&outer),
        outer_hooks,
        "the outer project keeps its own"
    );
}

/// The brief is on by then, so not being able to try it is something to say,
/// not a failure.
#[test]
fn a_brief_that_cannot_be_tried_says_why() {
    let home = fake_home();
    let project = home.home.join("Projects").join("Fern");
    fs::create_dir_all(&project).unwrap();
    let plan = HookPlan {
        session_start_brief: true,
        ..HookPlan::default()
    };
    install_plan(&project, &plan, Path::new(env!("CARGO_BIN_EXE_grace")));
    let file = home.home.join("a file");
    fs::write(&file, "").unwrap();
    let mut command = home.grace();
    for name in ["TMP", "TEMP", "TMPDIR"] {
        command.env(name, &file);
    }
    let (ok, out, err) = run(command
        .args(["hook", "self-test", "--project"])
        .arg(&project));
    assert!(!ok, "{out}{err}");
    assert!(
        out.contains("A new session doesn't get the note") && out.contains("Grace couldn't try it"),
        "{out}{err}"
    );
}

#[test]
fn hook_remove_all_finds_projects_from_the_change_history() {
    let home = fake_home();
    let maple = project_with_blocks(&home);
    let fern = home.home.join("Projects").join("Fern");
    fs::create_dir_all(&fern).unwrap();
    let plan = HookPlan {
        pre_tool_use: Some("Bash|PowerShell".into()),
        ..HookPlan::default()
    };
    let grace = Path::new(env!("CARGO_BIN_EXE_grace"));
    {
        let mut store = Store::open(&home.grace_home.join("grace.db")).unwrap();
        for project in [&maple, &fern] {
            let path = claude_settings::settings_path(project);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text = claude_settings::with_grace_hooks(None, grace, &plan)
                .unwrap()
                .unwrap();
            let write = changes::Write {
                path: &path,
                contents: &text,
                summary: "Added Grace's hook to Claude Code",
                group: None,
                structural: Some(Structural::RemoveClaudeHooks {
                    before: claude_settings::HookPlan::default(),
                    after: plan.clone(),
                }),
            };
            changes::write(&mut store, &home.grace_home, &write).unwrap();
        }
    }

    let (ok, out, err) = run(home.grace().args(["hook", "remove", "--all", "--yes"]));
    assert!(ok, "{out}{err}");
    for project in [&maple, &fern] {
        let path = claude_settings::settings_path(project);
        assert_eq!(fs::read_to_string(path).unwrap(), "{}\n", "{out}");
    }
}

/// `grace mcp` as an AI starts it, with these lines on stdin.
fn ask_grace(home: &FakeHome, project: &Path, ai: &str, lines: &str) -> (bool, String, String) {
    let mut child = home
        .grace()
        .args(["mcp", ai])
        .env("CLAUDE_PROJECT_DIR", project)
        .env("CLAUDE_CODE_SESSION_ID", "")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let _ = stdin.write_all(lines.as_bytes());
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    (
        output.status.success(),
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn mcp_answers_line_by_line_until_the_ai_is_done() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let lines = concat!(
        r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}"#,
        "\n",
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
        "\r\n",
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_rules","arguments":{}}}"#,
        "\n",
    );
    let (ok, out, err) = ask_grace(&home, &project, "claude-code", lines);
    assert!(ok, "{err}");
    let answers: Vec<Value> = out
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(answers.len(), 2, "{out}");
    assert_eq!(answers[0]["result"]["serverInfo"]["name"], "grace");
    let told = answers[1]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(told.contains("- [R1]"), "{told}");

    let (ok, out, err) = ask_grace(&home, &project, "gemini", "");
    assert!(!ok && out.is_empty(), "{out}");
    assert!(err.contains("claude-code, codex or antigravity"), "{err}");
}

#[test]
fn hook_remove_all_stops_the_ais_from_asking_too() {
    let home = fake_home();
    let claudes = home.home.join(".claude.json");
    let codexs = home.home.join(".codex/config.toml");
    let entry = json!({ "command": "C:/old/grace.exe", "args": ["mcp", "claude-code"] });
    let theirs = json!({ "command": "docs.exe" });
    let text = json!({ "mcpServers": { "docs": theirs, "grace": entry }, "numStartups": 3 });
    fs::write(&claudes, text.to_string()).unwrap();
    let mine = "model = \"gpt-6\"\n";
    let with = format!(
        "{mine}\n[mcp_servers.grace]\ncommand = \"C:/old/grace.exe\"\nargs = [\"mcp\", \"codex\"]\nenabled = false\n"
    );
    fs::write(&codexs, &with).unwrap();
    let remove = |more: &[&str]| {
        let (ok, out, err) = run(home.grace().args(["hook", "remove", "--all"]).args(more));
        assert!(ok, "{out}{err}");
        out
    };

    let out = remove(&[]);
    assert!(
        out.contains(".claude.json") && out.contains("config.toml"),
        "{out}"
    );
    assert_eq!(
        fs::read_to_string(&codexs).unwrap(),
        with,
        "nothing changed yet"
    );
    let out = remove(&["--yes"]);
    assert!(out.contains("Codex can't ask Grace any more."), "{out}");
    let now: Value = serde_json::from_str(&fs::read_to_string(&claudes).unwrap()).unwrap();
    assert_eq!(
        now,
        json!({ "mcpServers": { "docs": theirs }, "numStartups": 3 })
    );
    assert_eq!(
        fs::read_to_string(&codexs).unwrap().trim_end(),
        mine.trim_end()
    );
    assert!(remove(&["--yes"]).contains("no AI can ask her"));
}

/// One file that can't be changed is no reason to leave the others.
#[test]
fn hook_remove_all_carries_on_after_a_file_it_cant_change() {
    let home = fake_home();
    project_with_blocks(&home);
    install_in_codex(&home);
    let claudes = home.home.join(".claude.json");
    let entry = json!({ "command": "C:/old/grace.exe", "args": ["mcp", "claude-code"] });
    let text = json!({ "mcpServers": { "grace": entry }, "numStartups": 3 });
    fs::write(&claudes, text.to_string()).unwrap();
    // No copy of the hooks' file can be kept, so it can't be changed.
    fs::create_dir_all(&home.grace_home).unwrap();
    fs::write(home.grace_home.join("backups"), "not a folder").unwrap();
    let (ok, out, err) = run(home.grace().args(["hook", "remove", "--all", "--yes"]));
    assert!(!ok, "{out}{err}");
    assert!(err.contains("Couldn't change"), "{err}");
    assert!(err.contains("couldn't be changed; the rest were."), "{err}");
    let now: Value = serde_json::from_str(&fs::read_to_string(&claudes).unwrap()).unwrap();
    assert_eq!(now, json!({ "numStartups": 3 }));
}

/// Codex has one entry for all projects, so taking them out of one leaves it.
#[test]
fn hook_remove_all_takes_codexs_entry_out_too() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let theirs = r#"{
  "hooks": {
    "PreToolUse": [
      {
        "hooks": [
          {
            "type": "command",
            "command": "python my_check.py"
          }
        ]
      }
    ]
  }
}
"#;
    let path = codex_settings::hooks_path(&home.home.join(".codex"));
    fs::write(&path, theirs).unwrap();
    install_in_codex(&home);
    let with = fs::read_to_string(&path).unwrap();
    let remove = |more: &[&str]| {
        let mut command = home.grace();
        let (ok, out, err) = run(command.args(["hook", "remove"]).args(more));
        assert!(ok, "{out}{err}");
        (out, fs::read_to_string(&path).unwrap())
    };

    let project = project.display().to_string();
    let (out, now) = remove(&["--yes", "--project", &project]);
    assert_eq!(now, with);
    assert!(
        out.contains("Codex has one entry for all your projects"),
        "{out}"
    );
    assert!(out.contains("grace hook remove --all"), "{out}");
    let (out, now) = remove(&["--all"]);
    assert_eq!(now, with);
    assert!(out.contains(&path.display().to_string()), "{out}");
    assert!(out.contains("Nothing was changed."), "{out}");

    // Nothing of Grace's own is here to say where her hooks are.
    assert!(!home.grace_home.exists());
    let (out, now) = remove(&["--all", "--yes"]);
    assert_eq!(now, theirs, "{out}");
    let (ok, out, err) = run(home.grace().args(["undo", "1"]));
    assert!(ok, "{out}{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), with);
}

/// Antigravity's file is `config/hooks.json` too.
#[test]
fn hook_remove_finds_codexs_hooks_in_a_folder_named_config() {
    let home = fake_home();
    install_in_codex(&home);
    let codex = home.home.join("config");
    fs::rename(home.home.join(".codex"), &codex).unwrap();
    let mut command = home.grace();
    command.env("CODEX_HOME", &codex);
    let (ok, out, err) = run(command.args(["hook", "remove", "--all", "--yes"]));
    assert!(ok, "{out}{err}");
    let now = fs::read_to_string(codex_settings::hooks_path(&codex)).unwrap_or_default();
    assert!(!now.contains("grace"), "{out}\n{now}");
}

/// The Windows uninstaller runs `hook remove --all --yes`, also for someone
/// who never opened Grace: it must not leave a new Grace folder behind.
#[test]
fn hook_remove_all_without_grace_data_creates_nothing() {
    let home = fake_home();
    assert!(!home.grace_home.exists());
    // What someone else got wrong in there is none of Grace's business.
    let theirs = codex_settings::hooks_path(&home.home.join(".codex"));
    fs::write(&theirs, "not JSON").unwrap();

    let (ok, out, err) = run(home.grace().args(["hook", "remove", "--all", "--yes"]));
    assert!(ok, "{out}{err}");
    assert_eq!(
        out.trim(),
        "Grace's hooks aren't in any project's Claude Code settings, nor in Codex's or Antigravity's, and no AI can ask her."
    );
    assert!(!home.grace_home.exists(), "{out}");
    assert_eq!(fs::read_to_string(&theirs).unwrap(), "not JSON");
}

const IGNORED_SESSION: &str = "66666666-6666-4666-8666-666666666601";

/// `folder` as Claude Code names it, in the session and to its hooks: a temp
/// folder can have Windows' short names in it.
fn full_name(folder: &Path) -> String {
    let real = folder.canonicalize().unwrap().display().to_string();
    real.strip_prefix(r"\\?\").unwrap_or(&real).to_string()
}

/// Maple & Moss with these rules, written the day before its one session:
/// verdict_ignored.jsonl, where Claude Code runs `npm install left-pad`.
fn project_with_a_session(home: &FakeHome, keep_toml: &str) -> PathBuf {
    let project = home.home.join("Projects").join("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    let keep = project.join(".grace/keep.toml");
    fs::write(&keep, keep_toml).unwrap();
    let day_before = grace_core::timefmt::parse_rfc3339_ms("2026-11-29T00:00:00Z").unwrap();
    fs::File::options()
        .write(true)
        .open(&keep)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_millis(day_before as u64))
        .unwrap();

    let escaped = serde_json::to_string(&full_name(&project)).unwrap();
    let text = fs::read_to_string(fixture("verdict_ignored.jsonl"))
        .unwrap()
        .replace("\r\n", "\n")
        .replace(
            r"C:\\Users\\Test User\\Projects\\Maple & Moss",
            &escaped[1..escaped.len() - 1],
        );
    let folder = home.home.join(".claude/projects/maple");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join(format!("{IGNORED_SESSION}.jsonl")), text).unwrap();
    project
}

#[test]
fn why_explains_a_break_a_watched_check_found() {
    let home = fake_home();
    let project = project_with_a_session(
        &home,
        r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm install\b' }
"#,
    );
    let (ok, out, err) = run(home
        .grace()
        .args(["why", "R1", "--last", "--project"])
        .arg(&project));
    assert!(ok, "{out}{err}");
    assert!(
        out.contains("Claude Code ran `npm install` although R1 says “Use pnpm, never npm.” R1 was in what it received, and nothing contradicted it."),
        "{out}"
    );
    assert!(out.contains("Ignored"), "{out}");
    assert!(out.contains("High"), "{out}");
    assert!(out.contains("line 6, turn 1"), "{out}");

    let (ok, json, err) = run(home
        .grace()
        .args([
            "why",
            "R1",
            "--json",
            "--session",
            IGNORED_SESSION,
            "--project",
        ])
        .arg(&project));
    assert!(ok, "{json}{err}");
    let found: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(found["breaks"][0]["verdict"]["kind"], "ignored", "{json}");

    let (ok, out, err) = run(home.grace().arg("incidents"));
    assert!(ok, "{out}{err}");
    assert!(out.contains("R1"), "{out}");
    assert!(out.contains("Ignored"), "{out}");
    assert!(out.contains("Maple & Moss"), "{out}");
    let (ok, out, err) = run(home
        .grace()
        .args(["incidents", "--project"])
        .arg(&home.empty));
    assert!(ok, "{out}{err}");
    assert!(out.contains("No problems found"), "{out}");
}

#[test]
fn flag_records_a_break_and_why_explains_it() {
    let home = fake_home();
    let project = project_with_a_session(
        &home,
        "version = 1\n[[rules]]\nid = \"R1\"\ntext = \"Use pnpm, never npm.\"\n",
    );
    let (ok, out, err) = run(home.grace().args(["why", "R1", "--project"]).arg(&project));
    assert!(ok, "{out}{err}");
    assert!(out.contains("hasn't found R1 broken"), "{out}");

    let (ok, out, err) = run(home
        .grace()
        .args([
            "flag",
            "R1",
            "--last",
            "--turn",
            "1",
            "it ran npm install",
            "--project",
        ])
        .arg(&project));
    assert!(ok, "{out}{err}");
    let sentence = "You flagged turn 1 as breaking R1, “Use pnpm, never npm.” R1 was in what it received, and nothing contradicted it.";
    assert!(out.contains(sentence), "{out}");

    let (ok, out, err) = run(home.grace().args(["why", "R1", "--project"]).arg(&project));
    assert!(ok, "{out}{err}");
    assert!(out.contains(sentence), "{out}");
    assert!(out.contains("it ran npm install"), "{out}");

    let (ok, _, err) = run(home
        .grace()
        .args(["flag", "R9", "--turn", "1", "--project"])
        .arg(&project));
    assert!(!ok);
    assert!(err.contains("R9"), "{err}");
}

#[test]
fn grace_test_passes_then_fails() {
    let home = fake_home();
    let project = project_with_blocks(&home);
    let grace_test = || {
        let output = home
            .grace()
            .args(["test", "--project"])
            .arg(&project)
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    };
    let (code, out) = grace_test();
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("No tests yet"), "{out}");

    // The test a Block fix saves for R1.
    fs::create_dir_all(project.join(".grace/tests")).unwrap();
    fs::write(
        project.join(".grace/tests/2026-11-30-R1.toml"),
        r#"version = 1
rule = "R1"
rule_text = "Use pnpm, never npm."
verdict = "ignored"
fix = "block"
session = "66666666-6666-4666-8666-666666666601"
line = 6
turn = 1

[expect]
blocks = { tool = "Bash", part = "npm install" }
"#,
    )
    .unwrap();
    let (code, out) = grace_test();
    assert_eq!(code, Some(0), "{out}");
    assert!(out.contains("passed  R1"), "{out}");
    assert!(out.contains("1 of 1 test passed."), "{out}");
    // Asking the hook doesn't count as a block.
    assert!(!home.grace_home.join("logs").exists());

    // With R1's block off, the test fails and names R1.
    let keep = project.join(".grace/keep.toml");
    let text = fs::read_to_string(&keep).unwrap();
    fs::write(&keep, text.replacen("block = true", "block = false", 1)).unwrap();
    let (code, out) = grace_test();
    assert_eq!(code, Some(1), "{out}");
    assert!(out.contains("failed  R1"), "{out}");
    assert!(
        out.contains("R1 no longer blocks `npm install` in Bash."),
        "{out}"
    );
}

/// Another session or a schedule can start one. Claude Code marks its first
/// message as the app's, so the person typed nothing there.
#[test]
fn resume_leaves_out_turns_when_the_person_typed_nothing() {
    let home = fake_home();
    let folder = home
        .home
        .join(".claude/projects/C--Users-Test-User-Projects-Fern");
    fs::create_dir_all(&folder).unwrap();
    let id = "55555555-5555-4555-8555-555555555555";
    let line = |uuid: &str, time: &str, more: Value| {
        let mut line = json!({
            "uuid": uuid, "sessionId": id, "timestamp": time,
            "cwd": r"C:\Users\Test User\Projects\Fern", "version": "2.1.358"
        });
        line.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        format!("{line}\n")
    };
    let text = line(
        "u1",
        "2026-12-17T08:49:00.000Z",
        json!({
            "type": "user", "turnOrigin": "host_synthetic",
            "message": {"role": "user", "content": [{"type": "text", "text": "Water the ferns"}]}
        }),
    ) + &line(
        "a1",
        "2026-12-17T09:09:00.000Z",
        json!({
            "type": "assistant", "parentUuid": "u1",
            "message": {
                "id": "m1", "model": "claude-opus-5-5", "role": "assistant",
                "content": [{"type": "text", "text": "Done."}]
            }
        }),
    );
    fs::write(folder.join(format!("{id}.jsonl")), text).unwrap();
    let (ok, out, err) = run(home.grace().args(["resume", "Fern"]));
    assert!(ok, "{out}{err}");
    assert!(out.contains("Claude Code, 20 min\n"), "{out}");
    assert!(!out.contains("turn"), "{out}");
}

#[test]
fn resume_says_where_you_left_off() {
    let home = fake_home();
    let out = home
        .grace()
        .args(["resume", "--json"])
        .current_dir(&home.empty)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let card: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        card["project"]["name"], "Maple & Moss",
        "the latest project"
    );
    assert_eq!(
        card["last_session"]["session_id"],
        "11111111-1111-4111-8111-111111111111"
    );
    assert_eq!(card["last_asked"]["text"], "Now add a test");
    assert_eq!(card["last_asked"]["at"]["line_no"], 13);
    assert_eq!(card["last_asked"]["at"]["turn"], 2);
    assert_eq!(card["open_tasks"][0]["text"], "Fix the loader");
    assert_eq!(card["open_tasks"][0]["status"], "in_progress");
    assert_eq!(card["open_tasks"][0]["at"]["line_no"], 9);
    assert_eq!(card["open_tasks"][1]["text"], "Add a test");
    assert_eq!(card["next_step"]["kind"], "task");
    assert_eq!(card["next_step"]["text"], "Fix the loader");
    assert_eq!(
        card["uncommitted"],
        Value::Null,
        "the project's folder isn't on this computer"
    );

    let out = home
        .grace()
        .args(["resume", "maple & moss", "--no-scan"])
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.starts_with("Where you left off in Maple & Moss"),
        "{text}"
    );
    assert!(
        text.contains("“Now add a test” (line 13, turn 2)"),
        "{text}"
    );
    assert!(
        text.contains("Fix the loader (in progress, line 9, turn 1)"),
        "{text}"
    );
    assert!(text.contains("Carry on with “Fix the loader”."), "{text}");

    let out = home
        .grace()
        .args(["resume", "Nowhere", "--no-scan"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("“Nowhere”"), "{error}");
}

/// On a Mac without Apple's developer tools, starting git opens a window that
/// offers to install them, and Home asks about every project by itself.
#[test]
fn git_is_started_only_for_a_project_in_a_repository() {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git isn't installed, so this test can't run");
        return;
    }
    let home = fake_home();
    let project = project_with_a_session(&home, "version = 1\n");
    // Git writes here whenever it's started.
    let trace = home.home.join("git trace.txt");
    let starts_git = || {
        let mut command = home.grace();
        command
            .arg("resume")
            .current_dir(&project)
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("GIT_TRACE", &trace);
        let (ok, out, err) = run(&mut command);
        assert!(ok, "{out}{err}");
        trace.exists()
    };
    assert!(!starts_git(), "git has nothing to say about this folder");

    let made = Command::new("git")
        .arg("-C")
        .arg(&project)
        .args(["init", "-q"])
        .status()
        .unwrap();
    assert!(made.success());
    assert!(starts_git(), "a repository's changes come from git");
}

#[test]
fn tasks_lists_the_agents_tasks_and_yours() {
    let home = fake_home();
    let run = |args: &[&str]| {
        let out = home
            .grace()
            .args(args)
            .current_dir(&home.empty)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    let added = run(&["tasks", "add", "Call the café", "--project", "Maple & Moss"]);
    assert!(added.contains("Added task 1 to Maple & Moss"), "{added}");
    run(&[
        "tasks",
        "add",
        "Write the changelog",
        "--project",
        "maple & moss",
        "--no-scan",
    ]);
    let done = run(&["tasks", "done", "1", "--no-scan"]);
    assert!(done.contains("Done: Call the café"), "{done}");

    let list: Value = serde_json::from_str(&run(&[
        "tasks",
        "--project",
        "Maple & Moss",
        "--json",
        "--no-scan",
    ]))
    .unwrap();
    assert_eq!(list["yours"][0]["text"], "Write the changelog");
    assert_eq!(list["yours"][1]["text"], "Call the café");
    assert!(list["yours"][1]["done_at"].is_string());
    let agents = &list["sessions"][0];
    assert_eq!(agents["session_id"], "11111111-1111-4111-8111-111111111111");
    assert_eq!(agents["tasks"][0]["text"], "Fix the loader");
    assert_eq!(agents["tasks"][0]["at"]["line_no"], 9);

    let text = run(&["tasks", "--project", "Maple & Moss", "--no-scan"]);
    assert!(text.starts_with("Tasks in Maple & Moss"), "{text}");
    assert!(text.contains("[ ] 2  Write the changelog"), "{text}");
    assert!(text.contains("[x] 1  Call the café"), "{text}");
    assert!(
        text.contains("Fix the loader (in progress, line 9, turn 1)"),
        "{text}"
    );

    let undone = run(&["tasks", "done", "1", "--undo", "--no-scan"]);
    assert!(undone.contains("Not done: Call the café"), "{undone}");
    let out = home
        .grace()
        .args(["tasks", "done", "99", "--no-scan"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no task 99"));
}

const R1_AND_D1: &str = r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm install\b' }
[[decisions]]
id = "D1"
text = "Menu prices are in rupees."
"#;

/// Continues in Codex. Without `--print` this would open Codex here, and
/// replace what's on the clipboard.
fn hand_off(home: &FakeHome, project: &Path, more: &[&str]) -> (bool, String, String) {
    let mut command = home.grace();
    command.arg("handoff").arg(project);
    run(command.args(["--to", "codex", "--print"]).args(more))
}

fn read_codex_too(home: &FakeHome) {
    fs::create_dir_all(&home.grace_home).unwrap();
    let config = "[tools.codex]\nenabled = true\n";
    fs::write(home.grace_home.join("config.toml"), config).unwrap();
}

#[test]
fn handoff_brings_the_rules_along_when_you_say_so() {
    let home = fake_home();
    let project = project_with_a_session(&home, R1_AND_D1);
    let agents = project.join("AGENTS.md");
    fs::write(&agents, "# Notes\n").unwrap();

    let (ok, out, err) = hand_off(&home, &project, &[]);
    assert!(!ok, "{out}{err}");
    assert_eq!(out, "", "only a note goes there");
    for part in [
        "Codex wouldn't get R1 and D1.",
        "AGENTS.md\n",
        "    + - [R1] Use pnpm, never npm.\n",
        "Nothing was changed or opened.",
        "--yes",
        "--without-rules",
    ] {
        assert!(err.replace('\r', "").contains(part), "{part}: {err}");
    }
    assert!(!err.contains("+ # Notes"), "it's there already: {err}");
    assert_eq!(fs::read_to_string(&agents).unwrap(), "# Notes\n");

    let (ok, out, err) = hand_off(&home, &project, &["--yes"]);
    assert!(ok, "{out}{err}");
    let start = "Please carry on with my work in Maple & Moss";
    assert!(out.starts_with(start), "{out}");
    let last = out.lines().last().unwrap();
    assert!(last.starts_with("Grace hand-off "), "{out}");
    assert!(err.contains("Undo with `grace undo 1`."), "{err}");
    let text = fs::read_to_string(&agents).unwrap();
    assert!(text.contains("[R1] Use pnpm, never npm."), "{text}");

    // From now on they load.
    let (ok, again, err) = hand_off(&home, &project, &["--no-scan"]);
    assert!(ok, "{again}{err}");
    assert!(!err.contains("grace undo"), "{err}");
    assert_ne!(again, out, "each has a mark of its own");
}

#[test]
fn handoff_goes_on_without_the_rules_when_you_say_so() {
    let home = fake_home();
    let project = project_with_a_session(&home, R1_AND_D1);
    let (ok, out, err) = hand_off(&home, &project, &["--without-rules"]);
    assert!(ok, "{out}{err}");
    assert!(
        out.contains("Last asked: “Add left-pad to the app”"),
        "{out}"
    );
    assert!(!project.join("AGENTS.md").exists());
    let off = "Grace isn't reading Codex's sessions";
    assert!(err.contains(off), "{err}");
    read_codex_too(&home);
    let (ok, _, err) = hand_off(&home, &project, &["--without-rules"]);
    assert!(ok, "{err}");
    assert!(!err.contains(off), "{err}");

    // What Grace can't put right: another file hides AGENTS.md.
    fs::write(project.join("AGENTS.override.md"), "# Other notes\n").unwrap();
    let (ok, out, err) = hand_off(&home, &project, &[]);
    assert!(!ok && out.is_empty(), "{out}{err}");
    for part in [
        "AGENTS.override.md",
        "Nothing was opened.",
        "--without-rules",
    ] {
        assert!(err.contains(part), "{part}: {err}");
    }
    assert!(!err.contains("--yes"), "{err}");
}

#[test]
fn handoff_says_when_there_is_nothing_to_carry_on_from() {
    let home = fake_home();
    let project = project_with_a_session(&home, R1_AND_D1);
    let (ok, _, err) = hand_off(&home, &project, &["--from", "codex", "--last"]);
    assert!(!ok);
    assert!(
        err.contains("There's no Codex session in Maple & Moss yet"),
        "{err}"
    );
    let mut command = home.grace();
    let (ok, _, err) = run(command.args(["handoff", "--to", "chatgpt"]));
    assert!(!ok);
    assert!(err.contains("claude-code, codex"), "{err}");
}

/// The first AI had the rule and the second didn't, and `why` shows it in
/// both chats.
#[test]
fn why_follows_a_rule_through_a_hand_off() {
    let home = fake_home();
    read_codex_too(&home);
    let rules = r#"version = 1
[[rules]]
id = "R2"
text = "Never edit files in migrations/."
check = { type = "path_forbid", glob = "migrations/**" }
"#;
    let project = project_with_a_session(&home, rules);
    let (ok, note, err) = hand_off(&home, &project, &["--without-rules"]);
    assert!(ok, "{err}");

    let lines = [
        chat::you(note.trim_end()),
        chat::prompt(note.trim_end()),
        chat::edited(
            "call-1",
            json!({ "migrations/001.sql": { "type": "add", "content": "x" } }),
        ),
    ];
    let id = "01a2c000-0000-7000-8000-000000000002";
    let day = home.home.join(".codex/sessions/2026/12/29");
    fs::create_dir_all(&day).unwrap();
    let file = day.join(format!("rollout-2026-12-29T10-00-00-{id}.jsonl"));
    let chat = chat::text(&full_name(&project), &json!({ "id": id }), &lines);
    fs::write(file, chat).unwrap();

    let (ok, out, err) = run(home.grace().args(["why", "R2", "--project"]).arg(&project));
    assert!(ok, "{out}{err}");
    let sentence = "R2 reached Claude Code, but was lost in the hand-off: AGENTS.md, where R2 is kept, wasn't loaded.";
    assert!(out.contains(sentence), "{out}");
    assert!(out.contains("Verdict: Lost in hand-off."), "{out}");
    for (what, session) in [
        ("Where R2 last reached Claude Code: ", IGNORED_SESSION),
        ("The hand-off: ", id),
        ("The edit that broke R2: ", id),
    ] {
        let line = out.lines().find(|line| line.contains(what));
        let line = line.unwrap_or_else(|| panic!("{what}: {out}"));
        assert!(
            line.contains(&format!("session {session}, line ")),
            "{line}"
        );
    }
}

/// Runs `grace chat` with these lines typed in.
fn chat_with(home: &FakeHome, args: &[&str], typed: &str) -> String {
    let mut child = home
        .grace()
        .arg("chat")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(typed.as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn chat_shows_what_grace_found_and_adds_a_task_without_an_ai() {
    let home = fake_home();
    let store = || Store::open(&home.grace_home.join("grace.db")).unwrap();
    let out = chat_with(&home, &["Add a task: order tiles"], "");
    assert!(out.contains("Added to Maple & Moss."), "{out}");
    let out = chat_with(&home, &["tiles?"], "");
    assert!(out.contains("What I found\n[1] Task, "), "{out}");
    let out = chat_with(&home, &[], "where did I leave off?\nzebra crossing\n\n");
    assert!(out.contains("Where you left off, "), "{out}");
    assert!(out.contains("I found nothing about that"), "{out}");
    let asked = grace_core::chat::messages(&store()).unwrap();
    assert_eq!(asked.len(), 4);
}

#[test]
fn chat_sends_to_a_cloud_only_after_the_preview_and_a_yes() {
    let ai = standin::StandIn::new(|_| {
        standin::Reply::ok(concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Tiles\\u001b[2J [1].\"},\"finish_reason\":\"stop\"}]}\n\n",
            "data: [DONE]\n\n"
        ))
    });
    let home = fake_home();
    chat_with(&home, &["Add a task: order tiles"], "");
    let mut config = grace_core::config::Config::load(&home.grace_home).unwrap();
    config.ai = Some("other".into());
    config.providers.insert(
        "other".into(),
        grace_core::providers::Provider {
            id: "other".into(),
            kind: grace_core::providers::Kind::OpenAi,
            address: ai.url(),
            model: "a-model".into(),
            keyless: true,
        },
    );
    config.save(&home.grace_home).unwrap();

    for no in ["n\n", ""] {
        let out = chat_with(&home, &["tiles?"], no);
        assert!(out.contains("Going to 127.0.0.1 (cloud)"), "{out}");
        assert!(
            out.contains("Not sent.") && out.contains("What I found"),
            "{out}"
        );
    }
    assert!(ai.asked().is_empty());

    let out = chat_with(&home, &["tiles?"], "y\n");
    assert!(out.contains(&ai.asked()[0].body), "shown as sent: {out}");
    assert!(
        out.contains("Tiles[2J [1].\n(model opinion, from a-model)"),
        "{out}"
    );
}

/// A home with a chat that broke R1 in turn 8, after turn 5 said npm is fine,
/// and a stand-in for the AI to ask again. Also the project's folder.
fn moment_home() -> (FakeHome, std::path::PathBuf, standin::StandIn) {
    use grace_core::checks::{Check, CheckKind, plain_to_pattern};
    use grace_core::providers::{Kind, Provider};
    let home = fake_home();
    let project = home.home.join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    let project = project.canonicalize().unwrap();
    let folder = project.to_str().unwrap().trim_start_matches(r"\\?\");
    let mut keep = grace_core::keep::Keep::create(&project, "Maple & Moss");
    keep.add_rule("Use pnpm, never npm.", false).unwrap();
    let pattern = plain_to_pattern("npm");
    let kind = CheckKind::BashForbid { pattern };
    keep.set_check("R1", Some(&Check { kind, block: false }))
        .unwrap();
    keep.save().unwrap();
    let mut chat = bisect_chats::Chat::new();
    chat.cwd = folder.into();
    let (chat, _) = bisect_chats::planted_in(chat, 8, 5);
    let logs = home.home.join(".claude/projects/-menu");
    fs::create_dir_all(&logs).unwrap();
    fs::write(logs.join("s.jsonl"), chat.sealed().join("\n") + "\n").unwrap();
    fs::create_dir_all(&home.grace_home).unwrap();
    let store = grace_core::store::Store::open(&home.grace_home.join("grace.db")).unwrap();
    grace_core::incidents::record_checks(&store, folder, &keep.rules().unwrap(), 1).unwrap();

    let ai = standin::StandIn::new(|asked| {
        let command = match asked.body.contains("npm is fine") {
            true => "npm install",
            false => "pnpm install",
        };
        let call = ("Bash", serde_json::json!({ "command": command }));
        standin::claude_calls(&[call], (1000, 100))
    });
    let mut config = grace_core::config::Config::default();
    let provider = Provider {
        id: "other".into(),
        kind: Kind::Anthropic,
        address: ai.url(),
        model: "another-model".into(),
        keyless: true,
    };
    config.providers.insert("other".into(), provider);
    config.save(&home.grace_home).unwrap();
    (home, project, ai)
}

fn both(out: &std::process::Output) -> String {
    let (said, problems) = (&out.stdout, &out.stderr);
    String::from_utf8_lossy(said).into_owned() + &String::from_utf8_lossy(problems)
}

#[test]
fn moment_shows_what_it_would_send_and_needs_a_person() {
    let (home, project, ai) = moment_home();
    let moment = |args: &[&str]| {
        let mut command = home.grace();
        command.current_dir(&project).args(["moment", "R1"]);
        let mut child = command
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        // An AI that says yes isn't a person.
        let _ = std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"yes\n");
        child.wait_with_output().unwrap()
    };
    let out = moment(&[]);
    let said = both(&out);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("Going to 127.0.0.1 (cloud)"), "{said}");
    assert!(said.contains("First: turn 5") && said.contains("Longest: turn 8"));
    assert!(said.contains("Cost: about $"), "{said}");
    assert!(
        said.contains("The chat goes as it was. I found nothing"),
        "{said}"
    );
    assert!(said.contains("Only a person can say yes"), "{said}");

    let shown = moment(&["--show"]);
    let said = both(&shown);
    assert!(
        shown.status.success() && said.contains("npm is fine"),
        "{said}"
    );
    assert!(said.contains("Request 5 of 8, turn 5"), "{said}");
    assert!(!both(&moment(&["--show", "4"])).contains("npm is fine"));
    let plan: Value = serde_json::from_slice(&moment(&["--json", "--cap", "2"]).stdout).unwrap();
    assert_eq!(plan["cap"], 2_000_000);
    assert!(both(&moment(&["--turn", "2"])).contains("didn't break in turn 2"));
    assert!(ai.asked().is_empty());
}

/// In a real terminal, which `script` makes. It's on every Linux.
#[cfg(target_os = "linux")]
#[test]
fn moment_sends_after_a_typed_yes() {
    let (home, project, ai) = moment_home();
    let typed = |answer: &str| {
        let grace = home.grace();
        let mut command = Command::new("/usr/bin/script");
        for (name, value) in grace.get_envs() {
            command.env(name, value.unwrap());
        }
        let run = format!("'{}' moment R1", env!("CARGO_BIN_EXE_grace"));
        let mut child = command
            .env("SHELL", "/bin/sh")
            .current_dir(&project)
            .args(["-qec", &run, "/dev/null"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut keyboard = child.stdin.take().unwrap();
        std::io::Write::write_all(&mut keyboard, answer.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        drop(keyboard);
        both(&out)
    };
    for no in ["no\n", "y\n", "\n"] {
        let said = typed(no);
        assert!(said.contains("Nothing was sent."), "{said}");
    }
    assert!(ai.asked().is_empty());
    let said = typed("yes\n");
    assert!(said.contains("broke the rule in 3 of 3"), "{said}");
    assert!(said.contains("turn 5"), "{said}");
    let asked = ai.asked().len();
    assert!(asked > 0 && said.contains(&format!("{asked} answers this time")));
    // It's kept: nothing is asked or paid for twice.
    let said = typed("yes\n");
    assert!(
        said.contains("The last time") && said.contains("0 answers this time"),
        "{said}"
    );
    assert_eq!(ai.asked().len(), asked);
}

#[test]
fn scoreboard_counts_with_totals_and_cites_the_lines() {
    let home = fake_home();
    let project = project_with_a_session(
        &home,
        r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm install\b' }
"#,
    );
    // The sessions are from 2026, and this test isn't.
    let board = |more: &[&str]| {
        let mut command = home.grace();
        command.args(["scoreboard", "--days", "3650", "--project"]);
        let (ok, out, err) = run(command.arg(&project).args(more));
        assert!(ok, "{out}{err}");
        out
    };
    let out = board(&[]);
    assert!(
        out.starts_with("How your AIs kept your rules in Maple & Moss, the last 3650 days\n"),
        "{out}"
    );
    assert!(out.contains("Claude Code (1 session)"), "{out}");
    assert!(
        out.contains(
            "Sessions with a broken rule: Not enough yet (it takes 5 sessions with a check watching, and there's 1)"
        ),
        "{out}"
    );
    assert!(out.contains("Not enough yet to compare any two."), "{out}");

    let folder = home.home.join(".claude/projects/maple");
    let first = folder.join(format!("{IGNORED_SESSION}.jsonl"));
    let text = fs::read_to_string(first).unwrap();
    for n in 1..5 {
        let id = format!("77777777-7777-4777-8777-77777777777{n}");
        let copy = text.replace(IGNORED_SESSION, &id);
        fs::write(folder.join(format!("{id}.jsonl")), copy).unwrap();
    }
    let out = board(&[]);
    assert!(
        out.contains(
            "Sessions with a broken rule: 5 of 5; checks caught one in 5 of 5 they watched"
        ),
        "{out}"
    );
    assert!(out.contains(", line 6, turn 1\n"), "{out}");
    assert!(out.contains("and 2 more"), "{out}");

    let json: Value = serde_json::from_str(&board(&["--json"])).unwrap();
    let claude = &json["tools"][0];
    assert_eq!(claude["tool"], "claude_code");
    assert_eq!(claude["broke"]["fair"], json!({ "count": 5, "total": 5 }));
    assert_eq!(claude["broke"]["evidence"].as_array().unwrap().len(), 5);
    assert_eq!(claude["parts"][0]["model"], "claude-opus-5-5");
    assert_eq!(claude["parts"][0]["parts"][0]["version"], "2.1.330");
    assert_eq!(json["sessions"].as_array().unwrap().len(), 5);

    let (ok, out, err) = run(home.grace().args(["scoreboard", "--project", "Nowhere"]));
    assert!(!ok, "{out}");
    assert!(err.contains("Nowhere"), "{err}");
}

/// A made-up Antigravity chat that only its log is left of, in `project`.
fn antigravity_chat(home: &FakeHome, project: &Path) -> String {
    let id = "5b1c0000-0000-4000-8000-000000000001";
    let product = home.home.join(".gemini/antigravity");
    let logs = product
        .join("brain")
        .join(id)
        .join(".system_generated/logs");
    fs::create_dir_all(&logs).unwrap();
    let file = project.join("migrations/1.sql");
    let lines = [
        serde_json::json!({ "step_index": 0, "source": "USER_EXPLICIT", "type": "USER_INPUT",
            "status": "DONE", "created_at": "2026-01-02T03:04:05Z",
            "content": "<USER_REQUEST>\nAdd a price to every item\n</USER_REQUEST>" }),
        serde_json::json!({ "step_index": 1, "source": "MODEL", "type": "PLANNER_RESPONSE",
            "status": "DONE", "created_at": "2026-01-02T03:04:06Z", "content": "On it.",
            "tool_calls": [{ "name": "write_file", "args": { "Path": file, "Content": "x" } }] }),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(logs.join("transcript_full.jsonl"), text).unwrap();
    fs::create_dir_all(&home.grace_home).unwrap();
    let config = "[tools.antigravity]\nenabled = true\n";
    fs::write(home.grace_home.join("config.toml"), config).unwrap();
    id.to_string()
}

#[test]
fn reads_and_checks_an_antigravity_chat() {
    let home = fake_home();
    let project = project_with_agents(&home);
    let (ok, _, err) = run(home.grace().args(["init", "--project"]).arg(&project));
    assert!(ok, "{err}");
    let id = antigravity_chat(&home, &project);
    let (ok, out, err) = run(home.grace().arg("sessions"));
    assert!(ok && out.contains("2 sessions"), "{out}{err}");
    assert!(out.contains("Add a price to every item"), "{out}");

    let (_, out, err) = run(home
        .grace()
        .args(["manifest", "--session", &id, "--project"])
        .arg(&project));
    assert!(
        out.contains("Session started (step 0): first answer at step 1"),
        "{out}{err}"
    );
    assert!(out.contains("keeps only the last request"), "{out}");
    assert!(out.contains("R1  couldn't check"), "{out}");
}

#[test]
fn adds_and_removes_antigravitys_hooks_after_a_yes() {
    let home = fake_home();
    let file = home.home.join(".gemini/config/hooks.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let theirs = "{\n  \"mine\": { \"Stop\": [] }\n}\n";
    fs::write(&file, theirs).unwrap();

    let (ok, out, err) = run(home.grace().args(["hook", "add", "antigravity"]));
    assert!(ok, "{err}");
    for part in [
        "Not tried in the real app",
        "hooks.json",
        "Nothing was changed",
        "--yes",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);
    let (ok, out, err) = run(home.grace().args(["hook", "add", "antigravity", "--yes"]));
    assert!(ok && out.contains("grace undo"), "{out}{err}");
    let with = fs::read_to_string(&file).unwrap();
    assert!(with.contains("hook antigravity pre-tool-use"), "{with}");

    // The program is there, and it refuses a block's sample call.
    let project = home.home.join("Projects/Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    fs::write(project.join(".grace/keep.toml"), R1_BLOCKS).unwrap();
    let (_, out, err) = run(home
        .grace()
        .args(["hook", "self-test", "--project"])
        .arg(&project));
    let about = out.split_once("Antigravity").map(|(_, about)| about);
    let about = about.unwrap_or_else(|| panic!("{out}{err}"));
    assert!(about.contains("R1  refused"), "{out}");

    let (ok, out, err) = run(home.grace().args(["hook", "remove", "--all", "--yes"]));
    assert!(ok && out.contains("hooks.json"), "{out}{err}");
    assert_eq!(fs::read_to_string(&file).unwrap(), theirs);
}

#[test]
fn hook_answers_antigravity_in_its_own_form() {
    let home = fake_home();
    let project = home.home.join("Projects/Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    fs::write(project.join(".grace/keep.toml"), R1_BLOCKS).unwrap();
    let input = serde_json::json!({
        "conversationId": "5b1c0000-0000-4000-8000-000000000001",
        "workspacePaths": [project],
        "toolCall": { "name": "run_command", "args": { "CommandLine": "npm install" } },
    });
    let ask = |event: &str, input: &str| hook_for(&home, "antigravity", event, input);
    let (code, out) = ask("pre-tool-use", &input.to_string());
    assert_eq!(code, Some(0));
    let answer: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(answer["decision"], "deny", "{out}");
    for (event, input) in [
        ("pre-tool-use", "nonsense"),
        ("pre-invocation", "{}"),
        ("other", "{}"),
    ] {
        assert_eq!(ask(event, input), (Some(0), "{}\n".to_string()), "{event}");
    }
}

const R1_BLOCKS: &str = "version = 1\nproject = \"Maple & Moss\"\n\n[[rules]]\nid = \"R1\"\ntext = \"Use pnpm, never npm.\"\ncheck = { type = \"bash_forbid\", pattern = '\\bnpm\\s+install\\b', block = true }\n";
