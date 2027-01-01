//! Grace's API on a made-up home with one project, for the tests of packs,
//! the Ollama proxy and the browser extension.

#![allow(dead_code)]

use crate::common::{Fixture, Spec};
use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use grace_core::store::Store;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

pub const TOKEN: &str = "test-token";

pub struct Server {
    pub fixture: Fixture,
    pub home: PathBuf,
    pub port: u16,
    /// The project's number.
    pub project: i64,
}

pub fn options(fixture: &Fixture, ollama_addr: SocketAddr) -> ApiOptions {
    let root = fixture.dir.path().to_path_buf();
    let home = root.join("home");
    let discovery = DiscoveryEnv {
        grace_home: root.join("grace home"),
        path_dirs: vec![root.join("empty")],
        local_app_data: Some(root.join("local")),
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr,
        opens_links: |_| false,
        home,
    };
    ApiOptions {
        keys: Box::leak(Box::<grace_core::keys::InMemory>::default()),
        grace_home: discovery.grace_home.clone(),
        token: TOKEN.into(),
        allowed_origins: vec![],
        discovery,
        ui: None,
        cli: None,
    }
}

/// A home with the project Maple & Moss, which has one session.
pub fn shop() -> (Fixture, i64) {
    let mut fixture = Fixture::new();
    let folder = fixture.project("Maple & Moss");
    let spec = Spec {
        id: "s1",
        started: "2026-12-17T08:49:00.000Z",
        ended: "2026-12-17T10:09:00.000Z",
        prompts: &[("Make the checkout faster", 4)],
        ..Spec::default()
    };
    fixture.session(&folder, spec);
    let project = fixture.store.list_projects().unwrap().remove(0).id;
    (fixture, project)
}

/// Serves `router` on a port of its own, which it's given.
pub fn serve(router: impl FnOnce() -> axum::Router + Send + 'static) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).unwrap();
            api::run(listener, router(), std::future::pending())
                .await
                .unwrap();
        });
    });
    port
}

pub fn start() -> Server {
    let (fixture, project) = shop();
    let options = options(&fixture, SocketAddr::from(([127, 0, 0, 1], 9)));
    let home = options.grace_home.clone();
    let port = serve(move || api::router(options));
    Server {
        fixture,
        home,
        port,
        project,
    }
}

/// Sends these bytes and returns the status and the body, as JSON if it is.
pub fn send(port: u16, request: &[u8]) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let wait = Some(Duration::from_secs(20));
    stream.set_read_timeout(wait).unwrap();
    stream.write_all(request).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let response = String::from_utf8_lossy(&response);
    let status = response[9..12].parse().unwrap();
    let text = response.split_once("\r\n\r\n").unwrap().1;
    let value = serde_json::from_str(text).unwrap_or(Value::String(text.to_string()));
    (status, value)
}

impl Server {
    pub fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let body = body.map(|body| body.to_string()).unwrap_or_default();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {TOKEN}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.port,
            body.len()
        );
        send(self.port, request.as_bytes())
    }

    pub fn ok(&self, method: &str, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(method, path, body);
        assert_eq!(status, 200, "{method} {path}: {value}");
        value
    }

    pub fn store(&self) -> Store {
        Store::open(&self.home.join("grace.db")).unwrap()
    }
}
