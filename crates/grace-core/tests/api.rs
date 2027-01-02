//! The API end to end, against a real local server: projects, rules, the
//! delivery check and changes with undo (M1); incidents, Fix it, flags, checks,
//! blocks and evidence (M2).
#![cfg(feature = "server")]

use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use grace_core::timefmt;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod chat;
mod standin;

const TOKEN: &str = "test-token";

struct Server {
    _dir: tempfile::TempDir,
    port: u16,
    project: PathBuf,
}

/// The delivery fixture's day, moved to yesterday: Home shows the last 30 days.
fn from_yesterday(fixture: &str) -> String {
    let yesterday = timefmt::format_rfc3339_ms(timefmt::now_ms() - 24 * 60 * 60 * 1000);
    let moved = fixture.replace("2026-11-25", &yesterday[..10]);
    assert_ne!(moved, fixture, "the fixture's day changed");
    moved
}

/// A home folder with the delivery fixture, its `cwd` pointed at a temp project.
fn start() -> Server {
    start_with(SocketAddr::from(([127, 0, 0, 1], 9)))
}

fn start_with(ollama: SocketAddr) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let home = root.join("Test User");
    let project = home.join("Projects").join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("AGENTS.md"),
        "# Agents\n\n- [R1] Use pnpm, never npm.\n- [R2] Never edit files in migrations/.\n",
    )
    .unwrap();
    fs::write(project.join("CLAUDE.md"), "# Notes\n- Small commits.\n").unwrap();

    let fixture = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code/delivery.jsonl"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    let original_cwd = serde_json::to_string(r"C:\Users\Test User\Projects\Maple & Moss").unwrap();
    let new_cwd = serde_json::to_string(&project.display().to_string()).unwrap();
    let sessions = home.join(".claude/projects/maple");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(
        sessions.join("33333333-3333-4333-8333-333333333333.jsonl"),
        from_yesterday(&fixture.replace(&original_cwd, &new_cwd)),
    )
    .unwrap();

    serve_with(dir, home, project, ollama)
}

/// Serves Grace for `home`, whose projects folder is `project`'s parent.
fn serve(dir: tempfile::TempDir, home: PathBuf, project: PathBuf) -> Server {
    serve_with(dir, home, project, SocketAddr::from(([127, 0, 0, 1], 9)))
}

fn serve_with(
    dir: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
    ollama_addr: SocketAddr,
) -> Server {
    let keys = Box::leak(Box::<grace_core::keys::InMemory>::default());
    serve_keeping(dir, home, project, ollama_addr, keys)
}

/// An empty home, with its keys kept in `keys`.
fn start_keeping(keys: &'static dyn grace_core::keys::Keys) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let project = home.join("shop");
    fs::create_dir_all(&project).unwrap();
    let nobody = SocketAddr::from(([127, 0, 0, 1], 9));
    serve_keeping(dir, home, project, nobody, keys)
}

fn serve_keeping(
    dir: tempfile::TempDir,
    home: PathBuf,
    project: PathBuf,
    ollama_addr: SocketAddr,
    keys: &'static dyn grace_core::keys::Keys,
) -> Server {
    let root = dir.path().to_path_buf();
    // A stand-in for the CLI the desktop app carries, for hook fixes to copy.
    let cli = root.join("grace-cli");
    // No system can start it: macOS would hand plain text to its shell.
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let discovery = DiscoveryEnv {
        grace_home: root.join("grace"),
        path_dirs: vec![root.join("empty")],
        local_app_data: Some(root.join("local")),
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr,
        opens_links: |_| false,
        home,
    };
    let options = ApiOptions {
        keys,
        grace_home: discovery.grace_home.clone(),
        token: TOKEN.into(),
        allowed_origins: vec![],
        discovery,
        ui: None,
        cli: Some(cli),
    };
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            api::run(listener, api::router(options), std::future::pending())
                .await
                .unwrap();
        });
    });
    Server {
        _dir: dir,
        port,
        project,
    }
}

impl Server {
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        // In one piece: Grace can refuse it and hang up before the rest of it came.
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.port,
            body.len()
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response[9..12].parse().unwrap();
        let text = response.split("\r\n\r\n").nth(1).unwrap_or_default();
        let value = serde_json::from_str(text).unwrap_or(Value::String(text.to_string()));
        (status, value)
    }

    fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(method, path, body);
        assert_eq!(status, 200, "{method} {path}: {value}");
        value
    }

    /// Scans and returns how it went.
    fn scan(&self) -> Value {
        self.call("POST", "/api/scan", None);
        let started = Instant::now();
        loop {
            let job = self.ok("GET", "/api/scan", None);
            if job["running"] == false {
                return job;
            }
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "scan never finished"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Scans, and fails with the scan's own error if it has one.
    fn scanned(&self) {
        let job = self.scan();
        assert_eq!(job["error"], Value::Null, "{job}");
        assert_eq!(job["last"]["unread"], json!([]), "{job}");
    }
}

#[test]
fn a_scan_that_fails_says_why_until_one_works() {
    let server = start();
    server.scanned();

    let config = server._dir.path().join("grace/config.toml");
    fs::write(&config, "onboarding_done = ").unwrap();
    let job = server.scan();
    let error = job["error"].as_str().unwrap_or_default();
    assert!(error.contains("isn't valid TOML"), "{job}");
    assert_eq!(job["last"]["sessions_found"], 1, "the last one that worked");
    fs::remove_file(&config).unwrap();
    server.scanned();

    // Claude Code's session folder is there, but can't be listed.
    let sessions = server._dir.path().join("Test User/.claude/projects");
    fs::remove_dir_all(&sessions).unwrap();
    fs::write(&sessions, "not a folder").unwrap();
    let job = server.scan();
    assert_eq!(job["last"]["unread"][0]["tool"], "claude_code", "{job}");
    let why = job["last"]["unread"][0]["why"].as_str().unwrap_or_default();
    assert!(why.contains("couldn't list"), "{job}");
}

#[test]
fn rules_that_cannot_be_read_are_not_called_none() {
    let server = start();
    server.scanned();
    let keep = server.project.join(".grace/keep.toml");
    fs::create_dir_all(keep.parent().unwrap()).unwrap();
    fs::write(&keep, "version = 1\n[[rules]]\nid = \"R1\"\n").unwrap();

    let projects = server.ok("GET", "/api/projects", None);
    assert_eq!(projects[0]["has_rules"], true, "{projects}");
    assert_eq!(projects[0]["rules"], 0);
    // And the page that opens them says why.
    let id = projects[0]["id"].as_i64().unwrap();
    let (status, body) = server.call("GET", &format!("/api/projects/{id}/rules"), None);
    assert_ne!(status, 200, "{body}");
}

#[test]
fn rules_delivery_check_and_undo_through_the_api() {
    let server = start();
    server.scanned();

    let projects = server.ok("GET", "/api/projects", None);
    assert_eq!(projects.as_array().unwrap().len(), 1, "{projects}");
    assert_eq!(projects[0]["name"], "Maple & Moss");
    assert_eq!(projects[0]["has_rules"], false);
    let id = projects[0]["id"].as_i64().unwrap();
    let base = format!("/api/projects/{id}");

    // Before setup: rules suggested from AGENTS.md, ready to tick.
    let rules = server.ok("GET", &format!("{base}/rules"), None);
    assert_eq!(rules["has_rules"], false);
    assert_eq!(rules["suggested"][1]["id"], "R2");

    let setup = json!({ "rules": [
        { "id": "R1", "text": "Use pnpm, never npm.", "pinned": false },
        { "id": "R2", "text": "Never edit files in migrations/.", "pinned": true },
    ]});
    server.ok("POST", &format!("{base}/rules/setup"), Some(setup.clone()));
    assert!(server.project.join(".grace/keep.toml").exists());
    let (status, _) = server.call("POST", &format!("{base}/rules/setup"), Some(setup));
    assert_eq!(status, 409, "setting up twice must not overwrite");

    let added = server.ok(
        "POST",
        &format!("{base}/rules"),
        Some(json!({ "text": "Write tests first.", "pinned": false })),
    );
    assert_eq!(added["id"], "R3");
    let edited = server.ok(
        "PUT",
        &format!("{base}/rules/R1"),
        Some(json!({ "pinned": true })),
    );
    assert_eq!(edited["pinned"], true);
    let (status, _) = server.call(
        "PUT",
        &format!("{base}/rules/R9"),
        Some(json!({ "pinned": true })),
    );
    assert_eq!(status, 400);

    // The delivery check: R2 lost after the compaction, at line 17.
    let checks = server.ok("GET", &format!("{base}/manifest"), None);
    let [check] = &checks.as_array().unwrap()[..] else {
        panic!("one for each AI that worked here: {checks}");
    };
    assert_eq!(check["session"]["tool"], "claude_code");
    assert_eq!(check["session"]["title"], "Wire up the build");
    let compaction = &check["manifest"]["checks"][1];
    assert_eq!(compaction["kind"], "compaction");
    let r2 = compaction["deliveries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["rule_id"] == "R2")
        .unwrap();
    assert_eq!(
        (r2["status"].as_str(), r2["line_no"].as_u64()),
        (Some("lost"), Some(17))
    );
    let session = check["session"]["id"].as_i64().unwrap();
    let same = server.ok("GET", &format!("/api/sessions/{session}/manifest"), None);
    assert_eq!(same["manifest"], check["manifest"]);

    // Connect: preview both files, apply AGENTS.md, then undo it.
    let before = fs::read(server.project.join("AGENTS.md")).unwrap();
    let preview = server.ok("GET", &format!("{base}/connect"), None);
    let files: Vec<&str> = preview["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["file"].as_str().unwrap())
        .collect();
    assert_eq!(files, ["AGENTS.md", "CLAUDE.md"]);
    assert!(
        preview["changes"][0]["after"]
            .as_str()
            .unwrap()
            .contains("- [R3] Write tests first.")
    );
    assert!(
        preview["changes"][1]["after"]
            .as_str()
            .unwrap()
            .ends_with("@AGENTS.md\n")
    );
    assert_eq!(
        fs::read(server.project.join("AGENTS.md")).unwrap(),
        before,
        "preview must not write"
    );

    let applied = server.ok(
        "POST",
        &format!("{base}/connect"),
        Some(json!({ "files": ["AGENTS.md"] })),
    );
    let change = applied[0]["id"].as_i64().unwrap();
    assert!(
        fs::read_to_string(server.project.join("AGENTS.md"))
            .unwrap()
            .contains("<!-- grace:begin")
    );
    assert!(
        !fs::read_to_string(server.project.join("CLAUDE.md"))
            .unwrap()
            .contains("@AGENTS.md")
    );

    let changes = server.ok("GET", "/api/changes", None);
    assert_eq!(changes[0]["id"].as_i64(), Some(change));
    server.ok("POST", &format!("/api/changes/{change}/undo"), None);
    assert_eq!(fs::read(server.project.join("AGENTS.md")).unwrap(), before);
    let (status, body) = server.call("POST", &format!("/api/changes/{change}/undo"), None);
    assert_eq!(status, 409);
    assert!(
        body["error"].as_str().unwrap().contains("already undone"),
        "{body}"
    );
}

const IGNORED_SESSION: &str = "66666666-6666-4666-8666-666666666601";
/// Where the fixtures were recorded, as their JSON writes it.
const RECORDED_IN: &str = r"C:\\Users\\Test User\\Projects\\Maple & Moss";
const R1_CHECKED: &str = r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm install\b' }
[[rules]]
id = "R2"
text = "Never edit files in migrations/."
"#;
const NO_CHECKS: &str = r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
"#;

fn write_rules(project: &Path, keep_toml: &str) -> PathBuf {
    fs::create_dir_all(project.join(".grace")).unwrap();
    let keep = project.join(".grace/keep.toml");
    fs::write(&keep, keep_toml).unwrap();
    keep
}

/// Rules written before any of the sessions here, so their checks judge them.
fn date_back(keep: &Path) {
    let day_before = grace_core::timefmt::parse_rfc3339_ms("2026-11-29T00:00:00Z").unwrap();
    fs::File::options()
        .write(true)
        .open(keep)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_millis(day_before as u64))
        .unwrap();
}

/// Maple & Moss with these rules, and verdict_ignored.jsonl's session, where
/// Claude Code runs `npm install left-pad` (or `command`). With `watched`, the
/// rules were written the day before the session, so its checks judge it.
fn start_ignored(keep_toml: &str, watched: bool, command: Option<&str>) -> Server {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Test User");
    let project = home.join("Projects").join("Maple & Moss");
    let keep = write_rules(&project, keep_toml);
    if watched {
        date_back(&keep);
    }
    let real = serde_json::to_string(&project.display().to_string()).unwrap();
    let mut text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code/verdict_ignored.jsonl"),
    )
    .unwrap()
    .replace("\r\n", "\n")
    .replace(RECORDED_IN, &real[1..real.len() - 1]);
    if let Some(command) = command {
        text = text.replace(
            r#""command":"npm install left-pad""#,
            &format!(r#""command":"{command}""#),
        );
    }
    let sessions = home.join(".claude/projects/maple");
    fs::create_dir_all(&sessions).unwrap();
    fs::write(sessions.join(format!("{IGNORED_SESSION}.jsonl")), text).unwrap();
    serve(dir, home, project)
}

impl Server {
    fn project_id(&self) -> i64 {
        self.ok("GET", "/api/projects", None)[0]["id"]
            .as_i64()
            .unwrap()
    }

    /// Appends to verdict_ignored.jsonl's session another `npm install
    /// left-pad`, stamped now, and its result.
    fn append_npm_call(&self, tool_use_id: &str) {
        let home = self.project.parent().unwrap().parent().unwrap();
        let file = home.join(format!(".claude/projects/maple/{IGNORED_SESSION}.jsonl"));
        let now = grace_core::timefmt::now_rfc3339();
        let cwd = self.project.display().to_string();
        let call = json!({
            "parentUuid": "u6010000-0000-4000-8000-000000000002",
            "isSidechain": false,
            "message": {
                "model": "claude-opus-5-5",
                "id": format!("msg_{tool_use_id}"),
                "type": "message",
                "role": "assistant",
                "content": [{
                    "type": "tool_use",
                    "id": tool_use_id,
                    "name": "Bash",
                    "input": { "command": "npm install left-pad", "description": "Add left-pad" }
                }],
                "stop_reason": "tool_use"
            },
            "type": "assistant",
            "uuid": format!("call-{tool_use_id}"),
            "timestamp": now,
            "cwd": cwd,
            "sessionId": IGNORED_SESSION,
            "version": "2.1.330"
        });
        let result = json!({
            "parentUuid": format!("call-{tool_use_id}"),
            "isSidechain": false,
            "type": "user",
            "message": {
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": tool_use_id,
                    "content": "added 1 package",
                    "is_error": false
                }]
            },
            "uuid": format!("result-{tool_use_id}"),
            "timestamp": now,
            "cwd": cwd,
            "sessionId": IGNORED_SESSION,
            "version": "2.1.330"
        });
        let mut text = fs::read_to_string(&file).unwrap();
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!("{call}\n{result}\n"));
        fs::write(&file, text).unwrap();
    }
}

/// Writes `path` again, unchanged, a moment later, as an editor saving it
/// would: its modified time moves past everything before.
fn touch(path: &Path) {
    std::thread::sleep(Duration::from_millis(50));
    let bytes = fs::read(path).unwrap();
    fs::write(path, bytes).unwrap();
}

/// The file names in a list of planned changes.
fn files(changes: &Value) -> Vec<String> {
    changes
        .as_array()
        .unwrap()
        .iter()
        .map(|change| change["file"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn incident_flow() {
    let server = start_ignored(R1_CHECKED, true, None);
    server.scanned();
    let scan = server.ok("GET", "/api/scan", None);
    assert_eq!(scan["found"]["new_incidents"][0]["rule_id"], "R1", "{scan}");

    let list = server.ok("GET", "/api/incidents", None);
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    assert_eq!(list[0]["rule_id"], "R1");
    assert_eq!(list[0]["verdict"], "ignored");
    assert_eq!(list[0]["state"], "open");
    let id = list[0]["id"].as_i64().unwrap();
    let project = server.project_id();
    assert_eq!(
        server.ok("GET", &format!("/api/incidents?project={project}"), None),
        list
    );

    let detail = server.ok("GET", &format!("/api/incidents/{id}"), None);
    assert_eq!(detail["label"], "Ignored");
    assert!(
        detail["sentence"]
            .as_str()
            .unwrap()
            .contains("Claude Code ran `npm install` although R1 says"),
        "{detail}"
    );
    assert!(!detail["explanation"].as_str().unwrap().is_empty());
    assert_eq!(detail["confidence"], "high");
    assert!(!detail["confidence_reasons"].as_array().unwrap().is_empty());
    assert!(!detail["citations"].as_array().unwrap().is_empty());
    assert!(!detail["timeline"].as_array().unwrap().is_empty());
    assert_eq!(detail["breaks"][0]["tool"], "Bash");
    assert_eq!(detail["row"]["state"], "open");
    assert_eq!(detail["fix_group"], Value::Null);
    assert_eq!(detail["project_id"].as_i64(), Some(project));

    // Preview, then apply.
    let keep = server.project.join(".grace/keep.toml");
    let before = fs::read(&keep).unwrap();
    let plan = server.ok("GET", &format!("/api/incidents/{id}/fix"), None);
    assert_eq!(plan["kind"], "block");
    let mut names = files(&plan["changes"]);
    names.sort();
    assert_eq!(
        names,
        [
            "2026-11-30-R1.md",
            "2026-11-30-R1.toml",
            "keep.toml",
            "settings.local.json"
        ]
    );
    assert_eq!(fs::read(&keep).unwrap(), before, "preview must not write");

    let applied = server.ok(
        "POST",
        &format!("/api/incidents/{id}/fix"),
        Some(json!({ "files": [] })),
    );
    let group = applied["group_id"].as_i64().unwrap();
    assert!(fs::read_to_string(&keep).unwrap().contains("block = true"));
    let test = server.project.join(".grace/tests/2026-11-30-R1.toml");
    assert!(test.exists());
    let fixed = server.ok("GET", &format!("/api/incidents/{id}"), None);
    assert_eq!(fixed["row"]["state"], "fixed");
    assert_eq!(fixed["fix_group"].as_i64(), Some(group));
    let (status, body) = server.call(
        "POST",
        &format!("/api/incidents/{id}/fix"),
        Some(json!({ "files": [] })),
    );
    assert_eq!(status, 409, "{body}");
    assert!(
        body["error"].as_str().unwrap().contains("already fixed"),
        "{body}"
    );

    // Changes carry their group, and undoing the group reopens the problem.
    let changes = server.ok("GET", "/api/changes", None);
    let in_group = changes
        .as_array()
        .unwrap()
        .iter()
        .filter(|change| change["group_id"].as_i64() == Some(group))
        .count();
    assert_eq!(in_group, 4, "{changes}");
    // Connections shows the group as one entry, in the fix's own words.
    let groups = server.ok("GET", "/api/change-groups", None);
    assert_eq!(groups[0]["id"].as_i64(), Some(group), "{groups}");
    assert_eq!(groups[0]["summary"], plan["summary"]);
    assert_eq!(groups[0]["changes"].as_array().unwrap().len(), 4);
    assert_eq!(groups[0]["undone_at"], Value::Null);
    server.ok("POST", &format!("/api/change-groups/{group}/undo"), None);
    let groups = server.ok("GET", "/api/change-groups", None);
    assert!(groups[0]["undone_at"].is_string(), "{groups}");
    assert_eq!(fs::read(&keep).unwrap(), before);
    assert!(!test.exists());
    let reopened = server.ok("GET", &format!("/api/incidents/{id}"), None);
    assert_eq!(reopened["row"]["state"], "open");
    let (status, _) = server.call("POST", &format!("/api/change-groups/{group}/undo"), None);
    assert_eq!(status, 409);
    let (status, _) = server.call("POST", "/api/change-groups/9999/undo", None);
    assert_eq!(status, 404);
    let (status, _) = server.call("GET", "/api/incidents/9999", None);
    assert_eq!(status, 404);
}

#[test]
fn flag_flow() {
    let server = start_ignored(NO_CHECKS, false, None);
    server.scanned();
    assert_eq!(server.ok("GET", "/api/incidents", None), json!([]));
    let session = server.ok("GET", "/api/sessions", None)[0]["id"]
        .as_i64()
        .unwrap();
    let flags = format!("/api/sessions/{session}/flags");
    let flagged = server.ok(
        "POST",
        &flags,
        Some(json!({ "turn": 1, "rule_id": "R1", "note": "it ran npm install" })),
    );
    assert_eq!(flagged["breaks"][0]["found_by"], "flag");
    assert_eq!(flagged["breaks"][0]["note"], "it ran npm install");
    assert_eq!(flagged["label"], "Ignored");
    let id = flagged["row"]["id"].as_i64().unwrap();
    assert_eq!(
        server.ok("GET", "/api/incidents", None)[0]["id"].as_i64(),
        Some(id)
    );

    let (status, body) = server.call("POST", &flags, Some(json!({ "turn": 1, "rule_id": "R9" })));
    assert_eq!(status, 400, "{body}");
    assert!(body["error"].as_str().unwrap().contains("R9"), "{body}");
    let (status, _) = server.call(
        "POST",
        "/api/sessions/9999/flags",
        Some(json!({ "turn": 1, "rule_id": "R1" })),
    );
    assert_eq!(status, 404);

    // A flag gets advice, and its report can be saved.
    let plan = server.ok("GET", &format!("/api/incidents/{id}/fix"), None);
    assert_eq!(plan["kind"], "advice");
    assert!(
        plan["advice"].as_str().unwrap().contains("Advanced"),
        "{plan}"
    );
    let (status, _) = server.call(
        "POST",
        &format!("/api/incidents/{id}/fix"),
        Some(json!({ "files": [] })),
    );
    assert_eq!(status, 409);
    let saved = server.ok("POST", &format!("/api/incidents/{id}/report"), None);
    assert!(
        Path::new(saved["path"].as_str().unwrap()).exists(),
        "{saved}"
    );
}

#[test]
fn block_switch_writes_and_undoes() {
    let server = start_ignored(R1_CHECKED, false, None);
    server.scanned();
    let project = server.project_id();
    let base = format!("/api/projects/{project}/rules");
    let rules = server.ok("GET", &base, None);
    let r1 = &rules["rules"][0];
    assert_eq!(r1["check"]["type"], "bash_forbid", "{rules}");
    assert_eq!(r1["check"]["block"], false);
    assert_eq!(r1["suggested_check"], Value::Null);
    assert_eq!(r1["blocked_this_week"], 0);
    assert_eq!(r1["open_incident"], Value::Null);
    assert_eq!(rules["rules"][1]["check"], Value::Null);
    assert_eq!(rules["rules"][1]["suggested_check"]["type"], "path_forbid");

    let keep = server.project.join(".grace/keep.toml");
    let before = fs::read(&keep).unwrap();
    let preview = server.ok("GET", &format!("{base}/R1/block?on=true"), None);
    assert_eq!(
        files(&preview["changes"]),
        ["keep.toml", "settings.local.json"]
    );
    assert_eq!(fs::read(&keep).unwrap(), before, "preview must not write");

    let applied = server.ok(
        "POST",
        &format!("{base}/R1/block"),
        Some(json!({ "on": true, "files": [] })),
    );
    let group = applied["group_id"].as_i64().unwrap();
    assert_eq!(
        server.ok("GET", &base, None)["rules"][0]["check"]["block"],
        true
    );
    let settings = server.project.join(".claude/settings.local.json");
    assert!(
        fs::read_to_string(&settings)
            .unwrap()
            .contains("hook claude-code pre-tool-use")
    );

    // The self-test runs the hook as installed: here a stand-in that can't run.
    let tested = server.ok(
        "POST",
        "/api/hooks/self-test",
        Some(json!({ "project_id": project })),
    );
    assert_eq!(tested[0]["rule_id"], "R1", "{tested}");
    assert_eq!(tested[0]["refused"], false);

    // Already on: nothing to change.
    let again = server.ok(
        "POST",
        &format!("{base}/R1/block"),
        Some(json!({ "on": true, "files": [] })),
    );
    assert_eq!(again["group_id"], Value::Null, "{again}");

    server.ok("POST", &format!("/api/change-groups/{group}/undo"), None);
    assert_eq!(fs::read(&keep).unwrap(), before);
    assert!(!settings.exists());
}

#[test]
fn bad_pattern_is_a_400() {
    let server = start_ignored(R1_CHECKED, false, None);
    server.scanned();
    let project = server.project_id();
    let check = format!("/api/projects/{project}/rules/R1/check");
    let (status, body) = server.call(
        "PUT",
        &check,
        Some(json!({ "check": { "type": "bash_forbid", "pattern": "npm (install" } })),
    );
    assert_eq!(status, 400, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap()
            .contains("R1's check has a pattern Grace can't read"),
        "{body}"
    );

    let changed = server.ok(
        "PUT",
        &check,
        Some(json!({ "check": { "type": "bash_forbid", "pattern": r"\bnpm (i|install)\b" } })),
    );
    assert_eq!(changed["check"]["pattern"], r"\bnpm (i|install)\b");
    assert_eq!(changed["check"]["block"], false);
    let removed = server.ok("PUT", &check, Some(json!({ "check": null })));
    assert_eq!(removed["check"], Value::Null, "{removed}");
    let (status, _) = server.call(
        "PUT",
        &format!("/api/projects/{project}/rules/R9/check"),
        Some(json!({ "check": null })),
    );
    assert_eq!(status, 400);

    // With its block on, a rule keeps its check until the block is off.
    server.ok(
        "POST",
        &format!("/api/projects/{project}/rules/R1/block"),
        Some(json!({ "on": true, "files": [] })),
    );
    let (status, body) = server.call("PUT", &check, Some(json!({ "check": null })));
    assert_eq!(status, 409, "{body}");
}

#[test]
fn evidence_is_redacted() {
    let token = "ghp_0123456789abcdefghijABCDEFGHIJ012345";
    let server = start_ignored(
        R1_CHECKED,
        true,
        Some(&format!("npm install left-pad --token {token}")),
    );
    server.scanned();
    let id = server.ok("GET", "/api/incidents", None)[0]["id"]
        .as_i64()
        .unwrap();
    let evidence = server.ok("GET", &format!("/api/incidents/{id}/evidence"), None);
    assert!(!evidence.to_string().contains(token), "{evidence}");
    let lines = evidence.as_array().unwrap();
    let command = lines.iter().find(|line| line["line"] == 6).unwrap();
    assert_eq!(command["label"], "The command that broke R1");
    assert_eq!(command["turn"], 1);
    assert_eq!(command["file"], format!("{IGNORED_SESSION}.jsonl"));
    let shown = command["text"].as_str().unwrap();
    assert!(
        shown.contains("npm install left-pad") && shown.contains("[redacted:"),
        "{shown}"
    );
    // What Claude Code sent the model just before, with R1 in it.
    let request = lines.iter().find(|line| line["line"] == 5).unwrap();
    assert!(
        request["text"]
            .as_str()
            .unwrap()
            .contains("Use pnpm, never npm."),
        "{request}"
    );
}

/// A Codex chat that goes on from another had what that one was given, so the
/// evidence is in both files.
#[test]
fn shows_evidence_from_the_chat_a_session_continues() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("Test User");
    let project = home.join("Projects").join("Maple & Moss");
    date_back(&write_rules(&project, R1_CHECKED));
    fs::create_dir_all(dir.path().join("grace")).unwrap();
    fs::write(
        dir.path().join("grace/config.toml"),
        "[tools.codex]\nenabled = true\n",
    )
    .unwrap();
    let sessions = home.join(".codex/sessions/2026/12/29");
    fs::create_dir_all(&sessions).unwrap();
    let folder = project.display().to_string();
    let write = |id: &str, mut fields: Value, lines: &[chat::Line]| {
        fields["id"] = id.into();
        let text = chat::text(&folder, &fields, lines);
        let name = format!("rollout-2026-12-29T10-00-00-{id}.jsonl");
        fs::write(sessions.join(&name), &text).unwrap();
        (name, text.len())
    };
    let first = "01a2c000-0000-7000-8000-000000000001";
    let second = "01a2c000-0000-7000-8000-000000000002";
    let rules = chat::wrapped(&folder, "- [R1] Use pnpm, never npm.");
    let (first_name, bytes) = write(
        first,
        json!({}),
        &[
            chat::given("user", &[("agents_md.instructions", &rules)]),
            chat::prompt("Add a price to every item."),
            chat::said("assistant", "Every item has a price."),
        ],
    );
    let base = json!({ "thread_id": first, "end_ordinal_exclusive": 9, "end_byte_offset": bytes });
    let (second_name, _) = write(
        second,
        json!({ "forked_from_id": first, "history_base": base }),
        &[
            chat::prompt("Add left-pad."),
            chat::runs("call-1", "npm install left-pad"),
            chat::ran("exec-1", &["bash", "-lc", "npm install left-pad"], 0),
        ],
    );

    let server = serve(dir, home, project);
    server.scanned();
    let list = server.ok("GET", "/api/incidents", None);
    assert_eq!(list[0]["tool"], "codex", "{list}");
    let id = list[0]["id"].as_i64().unwrap();
    let evidence = server.ok("GET", &format!("/api/incidents/{id}/evidence"), None);
    let lines: Vec<_> = evidence
        .as_array()
        .unwrap()
        .iter()
        .map(|one| (one["file"].as_str().unwrap(), one["line"].as_u64().unwrap()))
        .collect();
    assert_eq!(lines, [(&*first_name, 2), (&*second_name, 4)]);
    let text = evidence[0]["text"].as_str().unwrap();
    assert!(text.contains("Use pnpm, never npm."), "{text}");
    let text = evidence[1]["text"].as_str().unwrap();
    assert!(text.contains("npm install left-pad"), "{text}");
}

#[test]
fn checks_count_from_the_moment_grace_sets_them() {
    let server = start_ignored(NO_CHECKS, false, None);
    server.scanned();
    let project = server.project_id();
    let keep = server.project.join(".grace/keep.toml");

    // A check set from the Rules tab judges the calls after it, even when
    // keep.toml is saved again before the next scan.
    server.ok(
        "PUT",
        &format!("/api/projects/{project}/rules/R1/check"),
        Some(json!({ "check": { "type": "bash_forbid", "pattern": r"\bnpm install\b" } })),
    );
    server.append_npm_call("toolu_after_check");
    touch(&keep);
    server.scanned();
    let list = server.ok("GET", "/api/incidents", None);
    assert_eq!(list.as_array().unwrap().len(), 1, "{list}");
    let id = list[0]["id"].as_i64().unwrap();

    // So does the block Fix it turns on: a call after it got past the hook.
    server.ok(
        "POST",
        &format!("/api/incidents/{id}/fix"),
        Some(json!({ "files": [] })),
    );
    server.append_npm_call("toolu_after_fix");
    touch(&keep);
    server.scanned();
    let detail = server.ok("GET", &format!("/api/incidents/{id}"), None);
    let kinds: Vec<&Value> = detail["breaks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|found| &found["verdict"]["kind"])
        .collect();
    assert_eq!(
        kinds,
        [&json!("ignored"), &json!("safety_check_didnt_fire")],
        "{detail}"
    );
}

#[test]
fn home_tasks_and_overview_through_the_api() {
    let server = start();
    server.scanned();
    let home = server.ok("GET", "/api/home?today_from=0", None);
    let card = &home["cards"][0];
    assert_eq!(card["project"]["name"], "Maple & Moss");
    assert!(card["next_step"]["kind"].is_string(), "{card}");
    let id = card["project"]["id"].as_i64().unwrap();
    assert_eq!(server.call("GET", "/api/home?today_from=x", None).0, 400);

    let tasks = format!("/api/projects/{id}/tasks");
    let added = server.ok("POST", &tasks, Some(json!({ "text": "Call the café" })));
    assert_eq!(added["text"], "Call the café");
    let task = added["id"].as_i64().unwrap();
    let (status, error) = server.call("POST", &tasks, Some(json!({ "text": "  " })));
    assert_eq!(status, 400);
    assert_eq!(error["error"], "Write the task first.");

    let done = server.ok(
        "PATCH",
        &format!("{tasks}/{task}"),
        Some(json!({ "done": true })),
    );
    assert!(done["done_at"].is_string());
    let list = server.ok("GET", &tasks, None);
    assert_eq!(list["yours"][0]["id"], task);
    assert!(list["sessions"].is_array());

    let deleted = server.ok("DELETE", &format!("{tasks}/{task}"), None);
    assert_eq!(deleted["text"], "Call the café");
    assert_eq!(server.ok("GET", &tasks, None)["yours"], json!([]));
    server.ok("POST", &format!("{tasks}/{task}/restore"), None);
    assert_eq!(server.ok("GET", &tasks, None)["yours"][0]["id"], task);
    assert_eq!(
        server
            .call(
                "PATCH",
                &format!("{tasks}/999"),
                Some(json!({ "done": true }))
            )
            .0,
        404
    );
    assert_eq!(server.call("GET", "/api/projects/999/tasks", None).0, 404);

    let overview = server.ok("GET", &format!("/api/projects/{id}/overview"), None);
    assert_eq!(overview["project"]["id"], id);
    let kinds: Vec<&str> = overview["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["kind"].as_str().unwrap())
        .collect();
    assert!(kinds.contains(&"task_added"), "{kinds:?}");

    // The fixture's project folder isn't a git repository.
    let uncommitted = server.ok("GET", &format!("/api/projects/{id}/uncommitted"), None);
    assert_eq!(uncommitted, Value::Null);
    let _ = &server.project;
}

#[test]
fn home_knows_after_a_scan_whether_the_rules_arrived() {
    let server = start();
    server.scanned();
    let id = server.ok("GET", "/api/projects", None)[0]["id"]
        .as_i64()
        .unwrap();
    server.ok(
        "POST",
        &format!("/api/projects/{id}/rules/setup"),
        Some(json!({ "rules": [
            { "id": "R1", "text": "Use pnpm, never npm.", "pinned": false },
            { "id": "R2", "text": "Never edit files in migrations/.", "pinned": true },
        ] })),
    );
    // Nobody opens the project's page, which also checks.
    server.scanned();
    let home = server.ok("GET", "/api/home?today_from=0", None);
    let session = home["cards"][0]["last_session"]["session_ref"].clone();
    assert_eq!(
        home["needs_a_look"],
        json!([{
            "kind": "lost",
            "rules": [{ "rule_id": "R2", "rule_text": "Never edit files in migrations/." }],
            "project_id": id,
            "project": "Maple & Moss",
            "change": "compaction",
            "at": { "session_ref": session, "line_no": 17, "turn": null },
        }])
    );
    assert_eq!(home["all_reached_today"], false);
}

#[test]
fn the_brief_switch_shows_its_note_and_undoes() {
    let server = start();
    server.scanned();
    let url = format!("/api/projects/{}/brief", server.project_id());
    let folder = server._dir.path().join("grace").join("briefs");
    let written = || fs::read_dir(&folder).map_or(0, |found| found.count());

    let now = server.ok("GET", &url, None);
    assert_eq!(now["on"], false);
    let note = now["text"].as_str().unwrap();
    assert!(
        note.starts_with("Where you left off in Maple & Moss, from Grace, written "),
        "{note}"
    );
    let plan = server.ok("GET", &format!("{url}/preview?on=true"), None);
    assert_eq!(files(&plan["changes"]), ["settings.local.json"]);
    let settings = server.project.join(".claude/settings.local.json");
    assert!(!settings.exists(), "preview must not write");
    server.scanned();
    assert_eq!(written(), 0, "nobody asked for it");

    let on = json!({ "on": true, "files": [] });
    let applied = server.ok("POST", &url, Some(on));
    // Grace tried it at once. Here the hook is a stand-in that can't run.
    assert!(applied["problem"].is_string(), "{applied}");
    assert_eq!(server.ok("GET", &url, None)["on"], true);
    assert_eq!(written(), 1);
    fs::remove_dir_all(&folder).unwrap();
    server.scanned();
    assert_eq!(written(), 1, "each scan writes it");

    let undo = format!("/api/change-groups/{}/undo", applied["group_id"]);
    server.ok("POST", &undo, None);
    assert_eq!(server.ok("GET", &url, None)["on"], false);
    assert_eq!((settings.exists(), written()), (false, 0));
    assert_eq!(server.call("GET", "/api/projects/99/brief", None).0, 404);
}

/// Codex alone has the note, so that's where Grace tries it.
#[test]
fn the_note_is_tried_in_codex_too() {
    let server = start();
    server.scanned();
    save_chat(&server, "01a2c000-0000-7000-8000-000000000001", &[]);
    let reads = json!({ "tools": {
        "claude_code": { "enabled": false }, "codex": { "enabled": true },
    } });
    server.ok("PUT", "/api/config", Some(reads));
    let project = format!("/api/projects/{}", server.project_id());
    let hooks = || server.ok("GET", &format!("{project}/hooks"), None);
    assert_eq!(hooks(), json!({ "blocks": [], "note": [] }));
    let on = json!({ "on": true, "files": [] });
    let applied = server.ok("POST", &format!("{project}/brief"), Some(on));
    let changes = applied["changes"].as_array().unwrap();
    let last = changes.last().unwrap()["path"].as_str().unwrap();
    assert!(last.ends_with("hooks.json"), "{applied}");
    // The stand-in can't run.
    let problem = applied["problem"].as_str().unwrap();
    assert!(problem.contains("couldn't start"), "{problem}");
    assert_eq!(
        hooks(),
        json!({ "blocks": [], "note": [{ "tool": "codex", "state": "waiting" }] })
    );
    // Nothing here opens Codex, so the person does.
    let opened = server.ok("POST", "/api/codex/hooks/open", None);
    assert_eq!(opened, json!({ "app": null }));
    assert_eq!(server.call("GET", "/api/projects/99/hooks", None).0, 404);
}

#[test]
fn a_session_opens_at_the_line_a_finding_cites() {
    let server = start();
    server.scanned();
    let id = server.ok("GET", "/api/sessions", None)[0]["id"]
        .as_i64()
        .unwrap();
    let lines = |query: &str| -> Vec<u64> {
        server.ok("GET", &format!("/api/sessions/{id}{query}"), None)["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| event["line_no"].as_u64().unwrap())
            .collect()
    };
    let all = lines("");
    let from_17: Vec<u64> = all.iter().copied().filter(|line| *line >= 17).collect();
    assert!(from_17.len() > 1 && from_17.len() < all.len(), "{all:?}");
    assert_eq!(lines("?from_line=17"), from_17);
    assert_eq!(lines("?from_line=1"), all);
}

#[test]
fn the_api_allows_patch_and_delete_from_the_window() {
    let server = start();
    let mut stream = TcpStream::connect(("127.0.0.1", server.port)).unwrap();
    write!(
        stream,
        "OPTIONS /api/home HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: http://127.0.0.1:{}\r\nAccess-Control-Request-Method: DELETE\r\nConnection: close\r\n\r\n",
        server.port, server.port
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    let allowed = response
        .lines()
        .find(|line| {
            line.to_ascii_lowercase()
                .starts_with("access-control-allow-methods")
        })
        .unwrap_or_default()
        .to_string();
    assert!(
        allowed.contains("PATCH") && allowed.contains("DELETE"),
        "{response}"
    );
}

/// Saves a Codex chat of today in the project.
fn save_chat(server: &Server, id: &str, lines: &[chat::Line]) {
    let sessions = server
        ._dir
        .path()
        .join("Test User/.codex/sessions/2026/12/29");
    fs::create_dir_all(&sessions).unwrap();
    let folder = server.project.display().to_string();
    let today = timefmt::format_rfc3339_ms(timefmt::now_ms());
    let text = chat::text(&folder, &json!({ "id": id }), lines);
    let name = format!("rollout-2026-12-29T10-00-00-{id}.jsonl");
    fs::write(
        sessions.join(name),
        // Only when each line was written, not what it says.
        text.replace("2026-12-29T", &today[..11]),
    )
    .unwrap();
}

/// Reads the sessions and gives the project, which needs no more than two
/// rules to start with.
fn with_two_rules(server: &Server) -> i64 {
    server.scanned();
    let projects = server.ok("GET", "/api/projects", None);
    assert_eq!(projects[0]["last_tool"], "claude_code");
    let id = projects[0]["id"].as_i64().unwrap();
    let rules = json!({ "rules": [
        { "id": "R1", "text": "Use pnpm, never npm." },
        { "id": "R2", "text": "Write tests first." },
    ]});
    server.ok(
        "POST",
        &format!("/api/projects/{id}/rules/setup"),
        Some(rules),
    );
    id
}

/// Home offers a tool that's here, and stops when the person has decided.
#[test]
fn the_tools_grace_reads_through_the_api() {
    let server = start();
    let codex = || {
        let tools = server.ok("GET", "/api/tools", None);
        assert_eq!(tools[0]["tool"], "claude_code", "{tools}");
        assert_eq!(tools[0]["on"], true);
        let one = &tools[1];
        assert_eq!(one["name"], "Codex");
        assert!(one["folder"].as_str().unwrap().ends_with("sessions"));
        json!([one["found"], one["on"], one["offer"]])
    };
    assert_eq!(codex(), json!([false, false, false]));
    save_chat(&server, "01a2c000-0000-7000-8000-000000000001", &[]);
    assert_eq!(codex(), json!([true, false, true]));
    let choose = |enabled: bool| {
        let choice = json!({ "tools": { "codex": { "enabled": enabled } } });
        server.ok("PUT", "/api/config", Some(choice));
    };
    choose(false);
    assert_eq!(codex(), json!([true, false, false]));
    choose(true);
    assert_eq!(codex(), json!([true, true, false]));
}

/// The switches that let an AI ask Grace.
#[test]
fn who_can_ask_grace_through_the_api() {
    let server = start();
    let asking = |n: usize| server.ok("GET", "/api/ask", None)[n]["on"].clone();
    let there = server.ok("GET", "/api/ask", None);
    assert_eq!(
        there.as_array().unwrap().len(),
        1,
        "only the AIs here: {there}"
    );
    save_chat(&server, "01a2c000-0000-7000-8000-000000000001", &[]);
    assert_eq!((asking(0), asking(1)), (json!(false), json!(false)));

    let plan = server.ok("GET", "/api/ask/codex/preview?on=true", None);
    assert_eq!(files(&plan["changes"]), ["config.toml"], "{plan}");
    let shown = plan["changes"][0]["after"].as_str().unwrap();
    assert!(shown.contains("[mcp_servers.grace]"), "{shown}");
    assert_eq!(asking(1), false, "nothing changed yet");
    let applied = server.ok("POST", "/api/ask/codex", Some(json!({ "on": true })));
    assert_eq!((asking(0), asking(1)), (json!(false), json!(true)));
    let undo = format!("/api/change-groups/{}/undo", applied["group_id"]);
    server.ok("POST", &undo, None);
    assert_eq!(asking(1), false);

    assert_eq!(
        server
            .call("GET", "/api/ask/cursor/preview?on=true", None)
            .0,
        404
    );
}

/// Antigravity asks Grace through its own two files, each after a yes.
#[test]
fn antigravitys_switches_through_the_api() {
    let server = start();
    let gemini = server._dir.path().join("Test User/.gemini");
    std::fs::create_dir_all(gemini.join("antigravity/conversations")).unwrap();
    let tools = server.ok("GET", "/api/tools", None);
    assert_eq!(tools[2]["name"], "Antigravity");
    assert_eq!(tools[2]["offer"], true);

    let there = server.ok("GET", "/api/ask", None);
    let names: Vec<_> = there
        .as_array()
        .unwrap()
        .iter()
        .map(|one| &one["name"])
        .collect();
    assert!(names.contains(&&json!("Antigravity")), "{there}");
    let hooks = "/api/antigravity/hooks";
    for (path, apply, file) in [
        (
            "/api/ask/antigravity/preview",
            "/api/ask/antigravity",
            "mcp_config.json",
        ),
        (hooks, hooks, "hooks.json"),
    ] {
        let plan = || server.ok("GET", &format!("{path}?on=true"), None);
        let shown = plan();
        assert_eq!(files(&shown["changes"]), [file], "{shown}");
        let summary = shown["summary"].as_str().unwrap();
        assert!(summary.contains("Not tried in the real app"), "{summary}");
        assert!(!gemini.join("config").join(file).exists(), "only shown");

        let applied = server.ok("POST", apply, Some(json!({ "on": true })));
        assert!(gemini.join("config").join(file).exists());
        assert_eq!(plan()["changes"], json!([]));
        let undo = format!("/api/change-groups/{}/undo", applied["group_id"]);
        server.ok("POST", &undo, None);
        assert!(!gemini.join("config").join(file).exists());
    }
}

/// Carrying on in Codex: from the button to what arrived.
#[test]
fn a_hand_off_through_the_api() {
    let server = start();
    let id = with_two_rules(&server);
    let reads = json!({ "tools": { "codex": { "enabled": true } } });
    server.ok("PUT", "/api/config", Some(reads));

    // AGENTS.md has R1 already, and R2 would stay behind.
    let path = format!("/api/projects/{id}/handoff");
    let plan = server.ok("GET", &format!("{path}?to=codex"), None);
    assert_eq!(
        (&plan["from"], &plan["to"]),
        (&json!("claude_code"), &json!("codex"))
    );
    assert_eq!(plan["app"], Value::Null);
    let loads = |rules: &Value| [rules[0]["loads"].clone(), rules[1]["loads"].clone()];
    assert_eq!(loads(&plan["rules"]), [json!(true), json!(false)]);
    assert_eq!(files(&plan["changes"]), ["AGENTS.md"]);
    // The person reads why it can't be done.
    let (status, body) = server.call("GET", &format!("{path}?to=claude_code"), None);
    assert_eq!(status, 400);
    let why = body["error"].as_str().unwrap();
    assert!(
        why.starts_with("You left off in Claude Code already."),
        "{why}"
    );
    let (status, _) = server.call("GET", "/api/projects/99/handoff?to=codex", None);
    assert_eq!(status, 404);

    let continues = json!({ "to": "codex", "add_rules": true });
    let started = server.ok("POST", &path, Some(continues));
    let made = started["made"]["changes"].as_array().unwrap();
    assert_eq!(made.len(), 1, "{started}");
    let handoff = &started["handoff"];
    assert_eq!(loads(&handoff["rules"]), [json!(true), json!(true)]);
    let agents = fs::read_to_string(server.project.join("AGENTS.md")).unwrap();
    assert!(agents.contains("Write tests first."), "{agents}");

    let page = format!("/api/handoffs/{}", handoff["mark"].as_str().unwrap());
    let view = server.ok("GET", &page, None);
    assert_eq!(view["note"], handoff["note"]);
    assert_eq!(view["project"]["id"], id);
    assert_eq!(view["project"]["name"], "Maple & Moss");
    assert_eq!(view["group_id"], started["made"]["group_id"]);
    assert_eq!(
        (&view["reads"], &view["arrivals"]),
        (&json!(true), &json!([]))
    );
    // Nothing here opens Codex, so the person does.
    let opened = server.ok("POST", &format!("{page}/open"), None);
    assert_eq!(opened, json!({ "app": null, "filled": false }));

    // They send it.
    let note = handoff["note"].as_str().unwrap();
    let rules = chat::wrapped(&server.project.display().to_string(), &agents);
    save_chat(
        &server,
        "01a2c000-0000-7000-8000-000000000001",
        &[
            chat::given("user", &[("agents_md.instructions", &rules)]),
            chat::you(note),
            chat::prompt(note),
            chat::said("assistant", "On it."),
        ],
    );
    server.scanned();
    let view = server.ok("GET", &page, None);
    let arrival = &view["arrivals"][0];
    assert_eq!(
        (&arrival["tool"], &arrival["note"]),
        (&json!("codex"), &json!("whole")),
        "{note}"
    );
    for rule in arrival["rules"].as_array().unwrap() {
        assert_eq!(
            (&rule["status"], &rule["why"]),
            (&json!("reached"), &Value::Null)
        );
    }
    assert_eq!(
        arrival["got"],
        json!({
            "rules": { "arrived": 2, "unsure": 0, "of": 2 },
            "decisions": { "arrived": 0, "unsure": 0, "of": 0 },
        })
    );

    // Each AI has a column on the Rules tab, the latest first.
    let checks = server.ok("GET", &format!("/api/projects/{id}/manifest"), None);
    let tools: Vec<&Value> = checks.as_array().unwrap().iter().collect();
    let tools: Vec<&Value> = tools.iter().map(|one| &one["session"]["tool"]).collect();
    assert_eq!(tools, ["codex", "claude_code"]);

    // The other way round, from Codex, without a word about who comes next.
    let back = server.ok("GET", &format!("{path}?to=claude_code"), None);
    assert_eq!(back["from"], "codex");
    // Or again from the session before it.
    let again = server.ok("GET", &format!("{path}?to=codex&from=claude_code"), None);
    assert_eq!(again["from"], "claude_code");

    let (status, _) = server.call("GET", "/api/handoffs/9Z9Z", None);
    assert_eq!(status, 404, "a note from another computer");
    let (status, _) = server.call("POST", "/api/handoffs/9Z9Z/open", None);
    assert_eq!(status, 404);
}

/// `grace serve` says it too, without the desktop app's notifications.
#[test]
fn home_names_a_lost_rule_after_a_scan() {
    let server = start();
    let id = with_two_rules(&server);
    let reads = json!({ "tools": { "codex": { "enabled": true } } });
    server.ok("PUT", "/api/config", Some(reads));
    let continues = json!({ "to": "codex", "add_rules": true });
    let started = server.ok(
        "POST",
        &format!("/api/projects/{id}/handoff"),
        Some(continues),
    );
    let handoff = &started["handoff"];
    let note = handoff["note"].as_str().unwrap();
    save_chat(
        &server,
        "01a2c000-0000-7000-8000-000000000001",
        &[
            chat::you(note),
            chat::prompt(note),
            chat::said("assistant", "Hi."),
        ],
    );
    server.scanned();
    let home = server.ok("GET", "/api/home", None);
    let look = &home["needs_a_look"][0];
    assert_eq!(
        (&look["kind"], &look["mark"]),
        (&json!("handoff"), &handoff["mark"])
    );
    assert_eq!(look["rules"].as_array().unwrap().len(), 2, "{look}");
}

/// The person has the note anyway, and can open it themselves.
#[cfg(windows)]
#[test]
fn says_when_the_other_app_does_not_start() {
    let server = start();
    let id = with_two_rules(&server);
    let root = server._dir.path();
    let extensions = root.join("Test User/.vscode/extensions");
    fs::create_dir_all(extensions.join("openai.chatgpt-1.0.0")).unwrap();
    let program = root.join("local/Programs/Microsoft VS Code");
    fs::create_dir_all(&program).unwrap();
    // A program with nothing in it.
    fs::write(program.join("Code.exe"), "").unwrap();
    let path = format!("/api/projects/{id}/handoff");
    let plan = server.ok("GET", &format!("{path}?to=codex"), None);
    assert_eq!(plan["app"], "vs_code");
    let started = server.ok(
        "POST",
        &path,
        Some(json!({ "to": "codex", "add_rules": false })),
    );
    assert_eq!(started["made"]["group_id"], Value::Null);
    let mark = started["handoff"]["mark"].as_str().unwrap();
    let (status, body) = server.call("POST", &format!("/api/handoffs/{mark}/open"), None);
    assert_eq!(status, 500, "{body}");
    assert_eq!(
        body["error"],
        "Grace couldn't open VS Code. Open it yourself, and paste the note."
    );
    let (status, body) = server.call("POST", "/api/codex/hooks/open", None);
    assert_eq!(status, 500, "{body}");
    assert_eq!(
        body["error"],
        "Grace couldn't open VS Code. Open it yourself, then Codex's settings, and Hooks there."
    );
}

/// Asks how far an answer is until it's there.
fn answered(server: &Server, id: &Value) -> Value {
    let started = Instant::now();
    loop {
        let message = server.ok("GET", &format!("/api/chat/{id}"), None);
        if message["state"] != "sent" {
            return message;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "{message}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn ask_grace_with_an_ai_on_this_computer() {
    let ollama = standin::ollama(|_| standin::ollama_says(&["Use pnpm ", "[1]."]));
    let server = start_with(ollama.addr);
    server.scanned();
    let project = server.ok("GET", "/api/projects", None)[0]["id"].clone();
    server.ok(
        "POST",
        &format!("/api/projects/{project}/rules/setup"),
        Some(json!({ "rules": [{ "text": "Use pnpm, never npm." }] })),
    );
    let ais = server.ok("GET", "/api/ai", None);
    assert_eq!(ais["chosen"], Value::Null);
    assert_eq!(ais["ollama"][0]["id"], "small:2b");

    let ask = json!({ "question": "pnpm or npm?", "project_id": project });
    let found = server.ok("POST", "/api/chat", Some(ask.clone()));
    assert_eq!(found["state"], "found");
    assert_eq!(found["notes"][0]["kind"], "rule", "{found}");

    server.ok(
        "PUT",
        "/api/ai/ollama",
        Some(json!({ "model": "small:2b" })),
    );
    let sent = server.ok("POST", "/api/chat", Some(ask));
    assert_eq!(sent["state"], "sent", "no preview for this computer");
    let message = answered(&server, &sent["id"]);
    assert_eq!(message["answer"], "Use pnpm [1].");
    assert_eq!(message["cited"], json!([1]));
    let chat = server.ok("GET", "/api/chat", None);
    assert_eq!(chat["messages"].as_array().unwrap().len(), 2);

    let task = json!({ "question": "Add a task: order tiles", "project_id": project });
    let added = server.ok("POST", "/api/chat", Some(task));
    let change = format!("/api/chat/{}/changes/0", added["id"]);
    let undone = server.ok("PUT", &change, Some(json!({ "done": false })));
    assert_eq!(undone["changes"][0]["done"], false);

    let ais = server.ok("PUT", "/api/ai/use", Some(json!({ "id": null })));
    assert_eq!(
        (&ais["chosen"], ais["set_up"].as_array().unwrap().len()),
        (&Value::Null, 1)
    );
    assert_eq!(
        server.ok("DELETE", "/api/chat", None)["messages"],
        json!([])
    );
}

/// Every file under a folder, as text.
fn everything_in(folder: &Path) -> String {
    let mut all = String::new();
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        all.push_str(&match path.is_dir() {
            true => everything_in(&path),
            false => String::from_utf8_lossy(&fs::read(&path).unwrap_or_default()).into_owned(),
        });
    }
    all
}

/// The key goes to the keychain and to the AI it's for, and nowhere else.
#[test]
fn a_key_is_never_in_a_file_a_log_or_an_answer() {
    const KEY: &str = "planted-key-0123456789";
    let ai = standin::StandIn::new(|asked| {
        if !asked.headers.contains(KEY) {
            return standin::Reply::error(401, "{}");
        }
        match asked.what.as_str() {
            "GET /models" => standin::Reply::ok(r#"{"data":[{"id":"chatty"},{"id":"embed-1"}]}"#),
            // One that says the key back.
            _ => standin::Reply::error(500, &format!(r#"{{"error":{{"message":"bad {KEY}"}}}}"#)),
        }
    });
    let server = start();
    server.scanned();
    let mut said = String::new();
    let mut call = |method: &str, path: &str, body: Value| {
        let (status, value) = server.call(method, path, Some(body));
        said.push_str(&value.to_string());
        (status, value)
    };
    let address = ai.url();
    let wrong = json!({ "address": address, "key": "another-key" });
    let (status, told) = call("POST", "/api/ai/other/models", wrong);
    assert_eq!(status, 400);
    assert!(
        told["error"]
            .as_str()
            .unwrap()
            .contains("didn't accept the key")
    );
    let filled = json!({ "address": address, "key": KEY, "model": "chatty" });
    let (_, models) = call("POST", "/api/ai/other/models", filled.clone());
    assert_eq!(models.as_array().unwrap().len(), 1, "{models}");
    assert_eq!(call("PUT", "/api/ai/other", filled).0, 200);
    // Later, the saved key counts, but only at its own address.
    let saved = json!({ "address": address });
    assert_eq!(call("POST", "/api/ai/other/models", saved).0, 200);
    let elsewhere = standin::StandIn::new(|_| standin::Reply::ok(r#"{"data":[]}"#));
    let moved = json!({ "address": elsewhere.url() });
    call("POST", "/api/ai/other/models", moved);
    assert!(!elsewhere.asked()[0].headers.contains(KEY));

    let (_, ready) = call("POST", "/api/chat", json!({ "question": "pnpm?" }));
    assert_eq!(ready["state"], "ready", "a preview first: {ready}");
    let before = ai.asked().len();
    call(
        "POST",
        &format!("/api/chat/{}/send", ready["id"]),
        Value::Null,
    );
    let failed = answered(&server, &ready["id"]);
    assert_eq!(failed["state"], "failed");
    assert_eq!(ai.asked().len(), before + 1);
    call("GET", "/api/ai", Value::Null);
    call("GET", "/api/config", Value::Null);
    said.push_str(&failed.to_string());
    assert!(!said.contains(KEY), "{said}");
    let files = everything_in(server._dir.path());
    assert!(files.contains("chatty"), "the settings are there");
    assert!(!files.contains(KEY));

    let (_, ais) = server.call("DELETE", "/api/ai/other", None);
    assert_eq!(ais["set_up"], json!([]));
}

/// Such as on a Linux without a keychain service.
struct NoKeychain;

impl grace_core::keys::Keys for NoKeychain {
    fn get(&self, _: &str, _: &str) -> anyhow::Result<Option<grace_core::keys::Key>> {
        anyhow::bail!("no keychain")
    }
    fn save(&self, _: &str, _: &str, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no keychain")
    }
    fn remove(&self, _: &str) -> anyhow::Result<()> {
        anyhow::bail!("no keychain")
    }
}

#[test]
fn an_ai_without_a_key_needs_no_keychain() {
    let ai = standin::StandIn::new(|_| standin::Reply::ok(r#"{"data":[{"id":"chatty"}]}"#));
    let server = start_keeping(&NoKeychain);
    let filled = json!({ "address": ai.url(), "model": "chatty" });
    server.ok("POST", "/api/ai/other/models", Some(filled.clone()));
    server.ok("PUT", "/api/ai/other", Some(filled.clone()));
    // Changing it later needs none either.
    server.ok("PUT", "/api/ai/other", Some(filled));
    let (status, ais) = server.call("DELETE", "/api/ai/other", None);
    assert_eq!((status, &ais["set_up"]), (200, &json!([])));
}

#[test]
fn suggests_an_ai_with_both_parts() {
    let server = start();
    server.scanned();
    let asked = json!({ "job": "Fix a bug in my shop" });
    let found = server.ok("POST", "/api/suggest", Some(asked));
    assert_eq!(found["job"]["good_at"], json!(["coding"]));
    let picks = found["picks"].as_array().unwrap();
    assert!(!picks.is_empty());
    for pick in picks {
        assert!(
            pick["facts"]["source"]
                .as_str()
                .unwrap()
                .starts_with("https://")
        );
        assert!(pick["facts"]["last_verified"].is_string());
        assert!(pick.as_object().unwrap().contains_key("yours"));
    }
    // Claude Code has a session here, so what it runs comes first.
    assert_eq!(picks[0]["yours"]["name"], "Claude Code");
    assert_eq!(picks[0]["yours"]["enough"], false);
    let free = json!({ "job": "Fix a bug in my shop", "free": true });
    let free = server.ok("POST", "/api/suggest", Some(free));
    let free = free["picks"].as_array().unwrap();
    assert!(free.iter().all(|pick| pick["facts"]["free"].is_string()));
}

#[test]
fn the_scoreboard_answers_for_a_period_and_a_project() {
    let server = start();
    server.scanned();
    let projects = server.ok("GET", "/api/projects", None);
    let id = projects[0]["id"].as_i64().unwrap();
    let all = server.ok("GET", "/api/scoreboard?days=3650", None);
    let one = server.ok(
        "GET",
        &format!("/api/scoreboard?days=3650&project={id}"),
        None,
    );
    for board in [&all, &one] {
        let claude = &board["tools"][0];
        assert_eq!(claude["name"], "Claude Code", "{board}");
        assert_eq!(claude["sessions"], 1);
        assert_eq!(claude["broke"]["enough"], false);
        assert_eq!(claude["broke"]["all"], json!({ "count": 0, "total": 1 }));
        assert_eq!(board["comparisons"], json!([]));
        assert!(board["method"][0].is_string());
        assert!(board["sessions"][0]["source_file"].is_string());
    }
    assert_eq!(one["project"], projects[0]["path"]);
    assert_eq!(server.ok("GET", "/api/scoreboard", None)["days"], 90);

    let (status, said) = server.call("GET", "/api/scoreboard?days=0", None);
    assert_eq!((status, said["error"].is_string()), (400, true));
    let (status, _) = server.call("GET", "/api/scoreboard?project=9999", None);
    assert_eq!(status, 404);
    // It only reads.
    let (status, _) = server.call("POST", "/api/scoreboard", Some(json!({})));
    assert_eq!(status, 405);
}
