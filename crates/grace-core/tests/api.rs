//! The M1 API end to end, against a real local server: projects, rules, the
//! delivery check, and changes with undo.
#![cfg(feature = "server")]

use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const TOKEN: &str = "test-token";

struct Server {
    _dir: tempfile::TempDir,
    port: u16,
    project: PathBuf,
}

/// A home folder with the delivery fixture, its `cwd` pointed at a temp project.
fn start() -> Server {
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
        fixture.replace(&original_cwd, &new_cwd),
    )
    .unwrap();

    let discovery = DiscoveryEnv {
        grace_home: root.join("grace"),
        path_dirs: vec![root.join("empty")],
        local_app_data: Some(root.join("local")),
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr: SocketAddr::from(([127, 0, 0, 1], 9)),
        home,
    };
    let options = ApiOptions {
        grace_home: discovery.grace_home.clone(),
        token: TOKEN.into(),
        allowed_origins: vec![],
        discovery,
        ui: None,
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
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.port,
            body.len()
        )
        .unwrap();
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

    fn scanned(&self) {
        self.call("POST", "/api/scan", None);
        let started = Instant::now();
        while self.ok("GET", "/api/scan", None)["running"] == true {
            assert!(
                started.elapsed() < Duration::from_secs(30),
                "scan never finished"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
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
    let check = server.ok("GET", &format!("{base}/manifest"), None);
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
