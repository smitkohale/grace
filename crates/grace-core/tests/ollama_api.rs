//! The Ollama proxy through the API (spec §8.7): off at first, switched on
//! and off, asked about cloud models, and what it keeps.
#![cfg(feature = "server")]

mod common;
mod served;

use grace_core::api::{self, Beside};
use grace_core::config::Config;
use grace_core::ollama_chats::Notice;
use serde_json::{Value, json};
use served::{Server, soon};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, Mutex};

struct Grace {
    server: Server,
    proxy: SocketAddr,
    asked: Arc<Mutex<Vec<String>>>,
    told: Arc<Mutex<Vec<Notice>>>,
}

fn start() -> Grace {
    start_with("")
}

fn start_with(settings: &str) -> Grace {
    let (fixture, project) = served::shop();
    let (ollama, asked) = served::ollama();
    let options = served::options(&fixture, ollama);
    let home = options.grace_home.clone();
    std::fs::write(Config::path(&home), settings).unwrap();
    let proxy = served::free();
    let told: Arc<Mutex<Vec<Notice>>> = Arc::default();
    let tells = told.clone();
    let beside = Beside {
        proxy,
        extension: served::free(),
        tell: Arc::new(move |notice| tells.lock().unwrap().push(notice)),
        ..Beside::default()
    };
    let port = served::serve(move || api::router_with(options, beside));
    let server = Server {
        fixture,
        home,
        port,
        project,
    };
    Grace {
        server,
        proxy,
        asked,
        told,
    }
}

impl Grace {
    fn state(&self) -> Value {
        self.server.ok("GET", "/api/ollama", None)
    }

    fn switch(&self, on: bool) -> Value {
        self.server
            .ok("PUT", "/api/ollama", Some(json!({ "on": on })))
    }

    fn listens(&self) -> bool {
        TcpStream::connect(self.proxy).is_ok()
    }
}

/// Asks a model something, as an app would. Waits for the answer.
fn ask(proxy: SocketAddr, model: &str, text: &str) -> (u16, Value) {
    let body = json!({ "model": model, "messages": [
        { "role": "user", "content": text },
        { "role": "user", "content": "Go on." },
    ] })
    .to_string();
    let request = format!(
        "POST /api/chat HTTP/1.1\r\nHost: {proxy}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    served::send(proxy.port(), request.as_bytes())
}

#[test]
fn the_proxy_is_off_until_its_switched_on() {
    let grace = start();
    let state = grace.state();
    assert_eq!(state["on"], false);
    assert_eq!(state["running"], false);
    assert_eq!(state["address"], format!("http://{}", grace.proxy));
    assert!(!grace.listens());

    assert_eq!(grace.switch(true)["running"], true);
    assert!(grace.listens());
    assert!(Config::load(&grace.server.home).unwrap().ollama_proxy.on);
    assert_eq!(grace.switch(false)["running"], false);
    assert!(!grace.listens());
}

#[test]
fn a_proxy_that_was_on_starts_with_grace() {
    let grace = start_with("[ollama_proxy]\non = true\n");
    soon(|| grace.listens().then_some(()));
    assert_eq!(grace.state()["running"], true);
}

#[test]
fn a_taken_address_is_said_and_the_switch_stays_off() {
    let grace = start();
    let other = TcpListener::bind(grace.proxy).unwrap();
    let on = Some(json!({ "on": true }));
    let (status, why) = grace.server.call("PUT", "/api/ollama", on);
    assert_eq!(status, 409);
    assert!(why["error"].as_str().unwrap().contains("Another program"));
    assert_eq!(grace.state()["on"], false);
    drop(other);

    // It was on, and something else had the address when Grace started. Once
    // it's free, looking is enough.
    let grace = start();
    let other = TcpListener::bind(grace.proxy).unwrap();
    std::fs::write(
        Config::path(&grace.server.home),
        "[ollama_proxy]\non = true\n",
    )
    .unwrap();
    let state = grace.state();
    assert_eq!(
        (&state["on"], &state["running"]),
        (&json!(true), &json!(false))
    );
    assert!(
        state["trouble"]
            .as_str()
            .unwrap()
            .contains("Another program")
    );
    drop(other);
    let state = grace.state();
    assert_eq!(
        (&state["running"], &state["trouble"]),
        (&json!(true), &Value::Null)
    );
}

#[test]
fn a_chat_shows_up_with_what_was_cut_and_can_be_deleted() {
    let grace = start();
    grace.switch(true);
    let long = format!("- [R1] Be brief.\n{}", "leaf ".repeat(5000));
    assert_eq!(ask(grace.proxy, "small:2b", &long).0, 200);
    let session = soon(|| {
        let all = grace.server.ok("GET", "/api/sessions?tool=ollama", None);
        let mut all = all.as_array().unwrap().clone().into_iter();
        all.find(|session| session["tool"] == "ollama")
    });
    let base = format!("/api/sessions/{}", session["id"]);
    let requests = soon(|| {
        let requests = grace.server.ok("GET", &format!("{base}/requests"), None);
        (requests[0] != Value::Null).then_some(requests)
    });
    assert_eq!(requests[0]["fit"], "too_long");
    assert_eq!(requests[0]["window"]["tokens"], 2048);
    assert_eq!(requests[0]["rules_at_risk"][0]["id"], "R1");
    let told = soon(|| grace.told.lock().unwrap().pop());
    assert_eq!(told.title, "R1 doesn't reach small:2b");
    // Every page about a session can open this one.
    grace.server.ok("GET", &base, None);
    let (status, _) = grace.server.call("GET", &format!("{base}/manifest"), None);
    assert!(status < 500, "{status}");

    let (status, _) = grace.server.call("DELETE", &base, None);
    assert_eq!(status, 204);
    assert_eq!(grace.server.call("DELETE", &base, None).0, 404);
    // Claude Code's own are not Grace's to delete.
    let store = grace.server.store();
    let other = store.list_sessions(&Default::default()).unwrap()[0].id;
    let (status, _) = grace
        .server
        .call("DELETE", &format!("/api/sessions/{other}"), None);
    assert_eq!(status, 404);
    assert!(store.session(other).unwrap().is_some());
}

#[test]
fn a_held_request_goes_on_when_the_person_says_yes() {
    let grace = start();
    grace.switch(true);
    let proxy = grace.proxy;
    let app = std::thread::spawn(move || ask(proxy, "big:cloud", "my plans"));
    soon(|| (grace.state()["waiting"] == json!(["big:cloud"])).then_some(()));
    assert!(grace.asked.lock().unwrap().is_empty());
    assert!(grace.told.lock().unwrap()[0].title.contains("big:cloud"));
    let answer = |allow: Value| {
        let body = json!({ "model": "big:cloud", "allow": allow });
        grace.server.ok("PUT", "/api/ollama/cloud", Some(body))
    };
    let state = answer(json!(true));
    assert_eq!(state["cloud"], json!({ "big:cloud": true }));
    assert_eq!(app.join().unwrap().0, 200);
    assert!(grace.asked.lock().unwrap()[0].contains("my plans"));

    answer(json!(false));
    assert_eq!(ask(proxy, "big:cloud", "more plans").0, 403);
    let asked = grace.asked.lock().unwrap().join("\n");
    assert!(!asked.contains("more plans"), "{asked}");
    assert_eq!(answer(Value::Null)["cloud"], json!({}));
}

#[test]
fn only_whole_addresses_of_pages_are_taken() {
    let grace = start();
    grace.switch(true);
    let put = |pages: Value| {
        let body = json!({ "pages": pages });
        grace.server.call("PUT", "/api/ollama", Some(body))
    };
    for page in [
        "*",
        "null",
        "localhost:3000",
        "http://",
        "http://a/b",
        "http://a b",
        "file://a",
    ] {
        assert_eq!(put(json!([page])).0, 400, "{page}");
    }
    let (status, state) = put(json!(["http://localhost:3000/"]));
    assert_eq!(status, 200);
    assert_eq!(state["pages"], json!(["http://localhost:3000"]));
    assert_eq!(state["on"], true);
    // It counts at once.
    let from = |page: &str| {
        let proxy = grace.proxy;
        let request = format!("GET /api/tags HTTP/1.1\r\nHost: {proxy}\r\nOrigin: {page}\r\n\r\n");
        served::send(proxy.port(), request.as_bytes()).0
    };
    assert_eq!(from("http://localhost:3000"), 200);
    assert_eq!(from("http://localhost:3001"), 403);
}

#[test]
fn off_stays_off_while_a_page_is_looking() {
    let grace = start();
    let port = grace.server.port;
    let (done, stop) = std::sync::mpsc::channel::<()>();
    let stop = Arc::new(Mutex::new(stop));
    let looking: Vec<_> = (0..4)
        .map(|_| {
            let stop = stop.clone();
            std::thread::spawn(move || {
                let request = format!(
                    "GET /api/ollama HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n",
                    served::TOKEN
                );
                let open = || stop.lock().unwrap().try_recv() == Err(TryRecvError::Empty);
                while open() {
                    served::send(port, request.as_bytes());
                }
            })
        })
        .collect();
    let mut wrong = 0;
    for _ in 0..40 {
        grace.switch(true);
        grace.switch(false);
        wrong += usize::from(grace.listens());
    }
    drop(done);
    for thread in looking {
        thread.join().unwrap();
    }
    assert_eq!(wrong, 0, "times it ran after it was switched off");
}
