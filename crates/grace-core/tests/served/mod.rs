//! Grace's API on a made-up home with one project, for the tests of packs,
//! the Ollama proxy and the browser extension.

#![allow(dead_code)]

use crate::common::{Fixture, Spec};
use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use grace_core::store::Store;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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

/// A stand-in Ollama: `small:2b` runs here and has a window of 2,048 tokens,
/// and every other model runs elsewhere. Returns where it is, and what it was
/// asked besides what it says about models.
pub fn ollama() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(&stream);
                let (mut head, mut length) = (String::new(), 0);
                while !head.ends_with("\r\n\r\n") {
                    let from = head.len();
                    if reader.read_line(&mut head).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = head[from..].to_lowercase();
                    if let Some(value) = line.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let answer = match head.contains(" /api/show ") {
                    true if body.contains("small:2b") => r#"{"parameters":"num_ctx 2048"}"#,
                    true => r#"{"remote_host":"https://ollama.com:443"}"#,
                    false => {
                        log.lock().unwrap().push(body);
                        "{}"
                    }
                };
                let _ = write!(
                    &stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{answer}",
                    answer.len()
                );
            });
        }
    });
    (addr, asked)
}

/// A port of this computer that's free right now, and that a test can go back
/// to. The system gives the ones it picks itself to outgoing connections too,
/// and a test makes hundreds of those.
pub fn free() -> SocketAddr {
    static NEXT: AtomicU16 = AtomicU16::new(0);
    let own = (std::process::id() % 200) as u16 * 20;
    loop {
        let port = 20_000 + (own + NEXT.fetch_add(1, Ordering::Relaxed)) % 4_000;
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        if std::net::TcpListener::bind(addr).is_ok() {
            return addr;
        }
    }
}

/// Looks again until `found` has something.
pub fn soon<T>(mut found: impl FnMut() -> Option<T>) -> T {
    let started = Instant::now();
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(started.elapsed() < Duration::from_secs(20), "never came");
        std::thread::sleep(Duration::from_millis(20));
    }
}
