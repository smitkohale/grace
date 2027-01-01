//! The Memory check and the Quick check through the API, against a real local
//! server. The memories are made up, and the AI is a stand-in.
#![cfg(feature = "server")]

use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use grace_core::keep::Keep;
use programs::{Programs, claude_says};
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod programs;

const TOKEN: &str = "test-token";

struct Server {
    _dir: tempfile::TempDir,
    port: u16,
    memory: PathBuf,
    programs: Programs,
    /// Such as `/api/projects/1`.
    base: String,
}

/// A project that asks for pnpm, where Claude Code wrote down to use npm.
fn start() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let home = PathBuf::from(home.to_str().unwrap().trim_start_matches(r"\\?\"));
    let project = home.join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    let mut keep = Keep::create(&project, "Maple & Moss");
    keep.add_rule("Use pnpm, never npm.", false).unwrap();
    keep.save().unwrap();
    let name: String = project
        .to_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let folder = home.join(".claude/projects").join(name);
    let memory = folder.join("memory/MEMORY.md");
    fs::create_dir_all(memory.parent().unwrap()).unwrap();
    fs::write(&memory, "# Memory\n\n- Use npm for installs.\n- Tabs.\n").unwrap();
    let chat = json!({
        "type": "user", "uuid": "u1", "sessionId": "s1", "cwd": project,
        "timestamp": "2027-01-01T09:00:00.000Z", "version": "2.1.330",
        "message": { "role": "user", "content": "Add a login page." },
    });
    fs::write(folder.join("s1.jsonl"), format!("{chat}\n")).unwrap();

    let programs = Programs::new(home.join("bin"));
    let discovery = DiscoveryEnv {
        grace_home: home.join("grace"),
        path_dirs: vec![programs.0.clone()],
        local_app_data: None,
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr: ([127, 0, 0, 1], 9).into(),
        opens_links: |_| false,
        home,
    };
    let options = ApiOptions {
        keys: Box::leak(Box::<grace_core::keys::InMemory>::default()),
        grace_home: discovery.grace_home.clone(),
        token: TOKEN.into(),
        allowed_origins: vec![],
        discovery,
        ui: None,
        cli: None,
    };
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            let never = std::future::pending();
            api::run(listener, api::router(options), never)
                .await
                .unwrap();
        });
    });
    let mut server = Server {
        _dir: dir,
        port,
        memory,
        programs,
        base: String::new(),
    };
    server.scan();
    let projects = server.all("GET", "/api/projects", None).1;
    server.base = format!("/api/projects/{}", projects[0]["id"]);
    server
}

impl Server {
    fn all(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let limit = Some(Duration::from_secs(20));
        stream.set_read_timeout(limit).unwrap();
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
        let text = response.split("\r\n\r\n").nth(1).unwrap_or_default();
        let value = serde_json::from_str(text).unwrap_or(Value::String(text.to_string()));
        (response[9..12].parse().unwrap(), value)
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        self.all(method, &format!("{}{path}", self.base), body)
    }

    fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(method, path, body);
        assert_eq!(status, 200, "{method} {path}: {value}");
        value
    }

    fn scan(&self) {
        self.all("POST", "/api/scan", None);
        let started = Instant::now();
        while self.all("GET", "/api/scan", None).1["running"] != false {
            assert!(started.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn shows_a_finding_takes_it_out_and_brings_it_back() {
    let server = start();
    let look = server.ok("GET", "/memory", None);
    assert_eq!(look["unread"], json!([]));
    let found = &look["findings"][0];
    assert_eq!(found["rule_id"], "R1", "{look}");
    assert_eq!(found["source"], "claude_code");
    assert_eq!(found["sureness"], "likely");
    assert_eq!(found["can_take_out"], true);
    assert_eq!(found["dismissed"], false);
    assert_eq!(found["memory"]["line"], 3);
    let removal = format!("/memory/{}/removal", found["key"].as_str().unwrap());

    let before = fs::read_to_string(&server.memory).unwrap();
    let plan = server.ok("GET", &removal, None);
    assert_eq!(plan["parts"][0]["text"], "- Use npm for installs.");
    let (status, why) = server.call("POST", &removal, Some(json!({ "token": "old" })));
    assert_eq!(status, 409, "{why}");
    assert_eq!(fs::read_to_string(&server.memory).unwrap(), before);

    let agreed = json!({ "token": plan["token"] });
    let removed = server.ok("POST", &removal, Some(agreed));
    let after = fs::read_to_string(&server.memory).unwrap();
    assert!(!after.contains("npm") && after.contains("Tabs"), "{after}");
    assert_eq!(server.ok("GET", "/memory", None)["findings"], json!([]));
    assert_eq!(server.call("GET", &removal, None).0, 400);

    let undo = format!("/api/change-groups/{}/undo", removed["group_id"]);
    assert_eq!(server.all("POST", &undo, None).0, 200);
    assert_eq!(fs::read_to_string(&server.memory).unwrap(), before);
    let look = server.ok("GET", "/memory", None);
    assert_eq!(look["findings"][0]["came_back"], false, "{look}");
}

#[test]
fn a_finding_can_be_fine() {
    let server = start();
    let key = server.ok("GET", "/memory", None)["findings"][0]["key"].clone();
    let path = format!("/memory/{}/dismissed", key.as_str().unwrap());
    for dismissed in [true, false] {
        let wanted = json!({ "rule_id": "R1", "dismissed": dismissed });
        let look = server.ok("PUT", &path, Some(wanted));
        assert_eq!(look["findings"][0]["dismissed"], dismissed, "{look}");
    }
    let other = json!({ "rule_id": "R7", "dismissed": true });
    assert_eq!(server.call("PUT", &path, Some(other)).0, 404);
}

#[test]
fn a_project_that_isnt_there_has_none() {
    let server = start();
    for path in ["memory", "quick-check"] {
        let path = format!("/api/projects/999/{path}");
        assert_eq!(server.all("GET", &path, None).0, 404);
    }
}

#[test]
fn shows_the_cost_then_asks() {
    let server = start();
    let wanted = json!({ "ai": "claude_code" });
    let (status, why) = server.call("POST", "/quick-check/plan", Some(wanted.clone()));
    assert_eq!(status, 400);
    assert!(why["error"].as_str().unwrap().contains("`claude`"), "{why}");

    server.programs.answers("claude", &claude_says("1. R1"));
    let plan = server.ok("POST", "/quick-check/plan", Some(wanted));
    assert_eq!(plan["ai"], "claude_code");
    assert_eq!(plan["session"]["session_id"], "s1");
    assert_eq!(plan["cost"]["chat"], Value::Null);
    assert!(
        plan["cost"]["sentence"]
            .as_str()
            .unwrap()
            .contains("tokens")
    );
    assert!(plan["prompt"].as_str().unwrap().contains("npm"), "{plan}");

    let agreed = json!({ "ai": "claude_code", "token": "another" });
    let (status, why) = server.call("POST", "/quick-check", Some(agreed));
    assert_eq!(status, 409, "{why}");
    // Another chat than the one on show needs a yes of its own.
    let agreed = json!({ "ai": "claude_code", "new_chat": true, "token": plan["token"] });
    assert_eq!(server.call("POST", "/quick-check", Some(agreed)).0, 409);
    assert!(server.programs.saw("claude", "asked").is_none());
    assert_eq!(server.ok("GET", "/quick-check", None), json!([]));

    let agreed = json!({ "ai": "claude_code", "token": plan["token"] });
    let done = server.ok("POST", "/quick-check", Some(agreed));
    assert_eq!(done["right"], 1, "{done}");
    assert_eq!(done["answers"][0]["mark"], "right");
    assert!(done["summary"].as_str().unwrap().contains("Claude Code"));
    let earlier = server.ok("GET", "/quick-check", None);
    assert_eq!(earlier[0]["knew"], 1, "{earlier}");
    assert_eq!(earlier[0]["session_id"], "s1");

    server.programs.set("claude", "answer", "");
    let plan = server.ok("POST", "/quick-check/plan", Some(json!({})));
    let agreed = json!({ "token": plan["token"] });
    let (status, why) = server.call("POST", "/quick-check", Some(agreed));
    assert_eq!(status, 500);
    assert!(why["error"].as_str().unwrap().contains("didn't answer"));
}
