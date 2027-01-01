//! The local API answers only Grace (spec §12). A page on another website is
//! refused even when it has the token, and so is a request sent to another
//! host name, as DNS rebinding would send it. Grace's own page and window get
//! CORS headers, and a program on this computer needs only the token.
#![cfg(feature = "server")]

use grace_core::api::{self, ApiOptions};
use grace_core::discover::DiscoveryEnv;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const TOKEN: &str = "test-token";
/// The desktop window's origin, one of those the app allows.
const WINDOW: &str = "http://tauri.localhost";

struct Server {
    _dir: tempfile::TempDir,
    port: u16,
}

/// A reply's status and headers, with header names in lower case.
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

fn start() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let home = root.join("home");
    let discovery = DiscoveryEnv {
        grace_home: root.join("grace"),
        path_dirs: vec![root.join("empty")],
        local_app_data: Some(root.join("local")),
        claude_home: home.join(".claude"),
        codex_home: home.join(".codex"),
        gemini_home: home.join(".gemini"),
        ollama_addr: SocketAddr::from(([127, 0, 0, 1], 9)),
        opens_links: |_| false,
        home,
    };
    let options = ApiOptions {
        keys: Box::leak(Box::<grace_core::keys::InMemory>::default()),
        grace_home: discovery.grace_home.clone(),
        token: TOKEN.into(),
        allowed_origins: vec![WINDOW.into()],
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
            api::run(listener, api::router(options), std::future::pending())
                .await
                .unwrap();
        });
    });
    Server { _dir: dir, port }
}

impl Server {
    /// This server's address, as a Host header names it.
    fn own(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    /// Sends a request with this Host and these headers, and reads the
    /// reply's status and headers.
    fn send(&self, method: &str, path: &str, host: &str, headers: &[(&str, &str)]) -> Reply {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let mut request =
            format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        request.push_str("\r\n");
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8_lossy(&raw);
        let head = text.split("\r\n\r\n").next().unwrap_or_default();
        let mut lines = head.lines();
        let status = lines
            .next()
            .and_then(|line| line.split(' ').nth(1))
            .and_then(|code| code.parse().ok())
            .unwrap_or_else(|| panic!("not an HTTP reply: {text}"));
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_string()))
            .collect();
        Reply { status, headers }
    }
}

fn bearer() -> String {
    format!("Bearer {TOKEN}")
}

#[test]
fn another_website_is_refused_even_with_the_token() {
    let server = start();
    let auth = bearer();
    let own = server.own();
    let others = [
        "https://example.com".to_string(),
        // What sandboxed frames and local files send.
        "null".to_string(),
        format!("https://{own}"),
        format!("http://{own}.example.com"),
        format!("{WINDOW}.example.com"),
        "http://localhost".to_string(),
    ];
    for origin in &others {
        let reply = server.send(
            "GET",
            "/api/health",
            &own,
            &[
                ("Authorization", auth.as_str()),
                ("Origin", origin.as_str()),
            ],
        );
        assert_eq!(reply.status, 403, "{origin}");
        assert_eq!(
            reply.header("access-control-allow-origin"),
            None,
            "{origin}"
        );
    }
}

#[test]
fn another_websites_preflight_is_refused() {
    let server = start();
    let reply = server.send(
        "OPTIONS",
        "/api/config",
        &server.own(),
        &[
            ("Origin", "https://example.com"),
            ("Access-Control-Request-Method", "PUT"),
            (
                "Access-Control-Request-Headers",
                "authorization, content-type",
            ),
        ],
    );
    assert_eq!(reply.status, 403);
    assert_eq!(reply.header("access-control-allow-origin"), None);
}

/// DNS rebinding: a website points its own name at 127.0.0.1, so its page
/// counts as the same origin as whatever answers there.
#[test]
fn a_request_for_another_host_name_is_refused() {
    let server = start();
    let auth = bearer();
    let host = format!("example.com:{}", server.port);
    let origin = format!("http://{host}");
    let with_origin = server.send(
        "GET",
        "/api/health",
        &host,
        &[
            ("Authorization", auth.as_str()),
            ("Origin", origin.as_str()),
        ],
    );
    assert_eq!(with_origin.status, 403);
    let without = server.send(
        "GET",
        "/api/health",
        &host,
        &[("Authorization", auth.as_str())],
    );
    assert_eq!(without.status, 403);
}

#[test]
fn grace_s_own_page_and_window_are_answered() {
    let server = start();
    let auth = bearer();
    let own = server.own();
    let page = format!("http://{own}");
    for origin in [page.as_str(), WINDOW] {
        let reply = server.send(
            "GET",
            "/api/health",
            &own,
            &[("Authorization", auth.as_str()), ("Origin", origin)],
        );
        assert_eq!(reply.status, 200, "{origin}");
        assert_eq!(reply.header("access-control-allow-origin"), Some(origin));
        let preflight = server.send(
            "OPTIONS",
            "/api/config",
            &own,
            &[("Origin", origin), ("Access-Control-Request-Method", "PUT")],
        );
        assert_eq!(preflight.status, 204, "{origin}");
        assert_eq!(
            preflight.header("access-control-allow-origin"),
            Some(origin)
        );
    }
    // A program on this computer sends no Origin, and needs only the token.
    let reply = server.send(
        "GET",
        "/api/health",
        &own,
        &[("Authorization", auth.as_str())],
    );
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("access-control-allow-origin"), None);
}

#[test]
fn nothing_is_answered_without_the_token() {
    let server = start();
    let own = server.own();
    for auth in [None, Some("Bearer wrong-token"), Some(TOKEN)] {
        let mut headers = vec![("Origin", WINDOW)];
        headers.extend(auth.map(|auth| ("Authorization", auth)));
        let reply = server.send("GET", "/api/health", &own, &headers);
        assert_eq!(reply.status, 401, "{auth:?}");
    }
}
