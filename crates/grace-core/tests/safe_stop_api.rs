//! Safe stop through the API (M7): the switch with Undo, the checkpoints, and
//! going back only after a yes. On throwaway repositories only.
#![cfg(feature = "server")]

mod common;

use common::{Fixture, Spec};
use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

struct Server {
    _f: Fixture,
    port: u16,
    folder: PathBuf,
    /// "/api/projects/1"
    at: String,
}

fn start(repository: bool) -> Server {
    let mut f = Fixture::new();
    let folder = f.project("Maple & Moss");
    if repository {
        let git = Command::new("git")
            .arg("-C")
            .arg(&folder)
            .args(["init", "-q"])
            .output();
        assert!(git.unwrap().status.success());
    }
    fs::write(folder.join("menu.txt"), "tea\n").unwrap();
    f.session(
        &folder,
        Spec {
            id: "m1",
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            prompts: &[("Make the tea menu printable", 2)],
            ..Spec::default()
        },
    );
    let id = f.store.list_projects().unwrap()[0].id;
    let root = f.dir.path();
    let cli = root.join("grace-cli");
    fs::write(&cli, "#!/no/such/program\n").unwrap();
    let home = root.join("home");
    let discovery = DiscoveryEnv {
        grace_home: root.join("grace home"),
        path_dirs: vec![],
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
        token: "test-token".into(),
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
        _f: f,
        port,
        folder,
        at: format!("/api/projects/{id}"),
    }
}

impl Server {
    fn send(&self, token: &str, method: &str, path: &str, body: &Value) -> (u16, Value) {
        self.send_to(token, method, &format!("{}{path}", self.at), body)
    }

    fn send_to(&self, token: &str, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let body = body.to_string();
        let (port, length) = (self.port, body.len());
        // In one piece: Grace can refuse it and hang up before the rest of it came.
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}",
        );
        stream.write_all(request.as_bytes()).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let status = response[9..12].parse().unwrap();
        let text = response.split("\r\n\r\n").nth(1).unwrap_or_default();
        (status, serde_json::from_str(text).unwrap_or_default())
    }

    fn get(&self, path: &str) -> Value {
        let (status, value) = self.send("test-token", "GET", path, &Value::Null);
        assert_eq!(status, 200, "{path}: {value}");
        value
    }

    fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.send("test-token", "POST", path, &body)
    }

    fn done(&self, path: &str, body: Value) -> Value {
        let (status, value) = self.post(path, body);
        assert_eq!(status, 200, "{path}: {value}");
        value
    }

    fn menu(&self) -> String {
        fs::read_to_string(self.folder.join("menu.txt")).unwrap()
    }
}

#[test]
fn a_project_goes_from_off_to_back_and_undone() {
    let server = start(true);
    let state = server.get("/safe-stop");
    assert_eq!(
        (&state["on"], &state["checkpoints"]),
        (&json!(false), &json!([]))
    );
    assert_eq!(state["cut_off"], Value::Null);

    let plan = server.get("/safe-stop/preview?on=true");
    assert!(plan["changes"].as_array().unwrap().len() >= 2, "{plan}");
    let on = server.done("/safe-stop", json!({ "on": true }));
    assert!(on["group_id"].is_i64() && on["problem"].is_null(), "{on}");
    let first = on["checkpoint"]["id"].as_str().unwrap().to_string();

    fs::write(server.folder.join("menu.txt"), "broken\n").unwrap();
    let at = format!("/checkpoints/{first}");
    let preview = server.get(&at);
    assert_eq!(
        preview["files"][0],
        json!({ "path": "menu.txt", "what": "changes" })
    );
    let back = format!("{at}/restore");

    let (status, refused) = server.post(&back, json!({ "seen": preview["seen"] }));
    assert_eq!(
        (status, &refused["stop"]["kind"]),
        (409, &json!("needs_yes"))
    );
    fs::write(server.folder.join("menu.txt"), "edited since\n").unwrap();
    let yes = json!({ "seen": preview["seen"], "yes": true });
    let (status, refused) = server.post(&back, yes);
    assert_eq!((status, &refused["stop"]["kind"]), (409, &json!("changed")));
    assert!(refused["error"].as_str().unwrap().contains("changed since"));
    assert_eq!(server.menu(), "edited since\n");

    let seen = &server.get(&at)["seen"];
    let went = server.done(&back, json!({ "seen": seen, "yes": true }));
    assert_eq!(server.menu(), "tea\n");
    assert_eq!(
        (&went["kept"], &went["problem"]),
        (&Value::Null, &Value::Null)
    );
    let undo = went["undo"]["id"].as_str().unwrap();
    let seen = &server.get(&format!("/checkpoints/{undo}"))["seen"];
    let undo = format!("/checkpoints/{undo}/restore");
    server.done(&undo, json!({ "seen": seen, "yes": true }));
    assert_eq!(server.menu(), "edited since\n");

    let (status, gone) = server.send("test-token", "GET", "/checkpoints/1-nope", &Value::Null);
    assert_eq!((status, &gone["stop"]["kind"]), (404, &json!("gone")));
    let made = server.done("/checkpoints", Value::Null);
    assert_eq!(made["reason"], "asked");
    for path in ["/safe-stop/dismiss", "/safe-stop/settle"] {
        assert_eq!(server.done(path, Value::Null)["on"], true);
    }
}

/// The way from the notification to the checkpoints goes over Home.
#[test]
fn home_names_an_ais_request_until_someone_looks() {
    let server = start(true);
    server.done("/safe-stop", json!({ "on": true }));
    let home = || {
        let (status, home) = server.send_to("test-token", "GET", "/api/home", &Value::Null);
        assert_eq!(status, 200, "{home}");
        home["needs_a_look"].clone()
    };
    assert_eq!(home(), json!([]));
    let (ai, now) = (grace_core::ToolId::Codex, grace_core::timefmt::now_ms());
    let grace_home = server._f.dir.path().join("grace home");
    grace_core::safe_stop::ask(&grace_home, ai, &server.folder, None, None, "Stuck.", now);
    let id: i64 = server.at.rsplit('/').next().unwrap().parse().unwrap();
    let asked = json!([{
        "kind": "safe_stop", "project_id": id, "project": "Maple & Moss", "tool": "codex"
    }]);
    assert_eq!(home(), asked);
    server.done("/safe-stop/dismiss", Value::Null);
    assert_eq!(home(), json!([]));
}

#[test]
fn nothing_works_without_the_token() {
    let server = start(true);
    for (method, path) in [
        ("GET", "/safe-stop"),
        ("POST", "/safe-stop"),
        ("POST", "/checkpoints"),
        ("POST", "/checkpoints/1-a/restore"),
    ] {
        let (status, _) = server.send("wrong", method, path, &Value::Null);
        assert_eq!(status, 401, "{method} {path}");
    }
}

#[test]
fn a_folder_without_git_says_so_instead_of_failing() {
    let server = start(false);
    let state = server.get("/safe-stop");
    assert!(
        state["unavailable"]
            .as_str()
            .unwrap()
            .contains("git repository")
    );
    let (status, refused) = server.post("/safe-stop", json!({ "on": true }));
    assert_eq!(status, 400, "{refused}");
    let (status, refused) = server.post("/checkpoints", Value::Null);
    assert_eq!(
        (status, &refused["stop"]["kind"]),
        (409, &json!("not_a_repository"))
    );
}
