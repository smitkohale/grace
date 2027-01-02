//! Find the moment through the API, against a real local server. The chat is
//! made up, and the AI is a stand-in.
#![cfg(feature = "server")]

use common::Fixture;
use grace_core::api::{self, ApiOptions, Beside};
use grace_core::keys::{InMemory, Keys};
use problem::{KEY, Setup, setup, swayed};
use serde_json::{Value, json};
use served::{Server, options, serve, soon};
use standin::{Asked, Reply};
use std::sync::{Arc, Barrier, Mutex};

mod bisect_chats;
mod common;
mod problem;
mod served;
mod standin;

fn start(answer: impl Fn(&Asked) -> Reply + Send + 'static) -> (Setup, Server) {
    start_beside(answer, |_| {})
}

fn start_beside(
    answer: impl Fn(&Asked) -> Reply + Send + 'static,
    change: impl Fn(&mut Beside),
) -> (Setup, Server) {
    let s = setup(answer);
    let home = s.dir.path().to_path_buf();
    s.config.save(&home).unwrap();
    let keys = InMemory::default();
    keys.save("other", &s.server.url(), KEY).unwrap();
    let fixture = Fixture::new();
    let mut made = options(&fixture, ([127, 0, 0, 1], 9).into());
    made.discovery.grace_home = home.clone();
    let made = ApiOptions {
        grace_home: home.clone(),
        keys: Box::leak(Box::new(keys)),
        ..made
    };
    let mut beside = Beside {
        proxy: served::free(),
        extension: served::free(),
        ..Beside::default()
    };
    change(&mut beside);
    let port = serve(move || api::router_with(made, beside));
    let server = Server {
        fixture,
        home,
        port,
        project: 1,
    };
    (s, server)
}

fn at(s: &Setup, rest: &str) -> String {
    format!("/api/incidents/{}/moment{rest}", s.incident)
}

fn done(s: &Setup, server: &Server) -> Value {
    soon(|| {
        let now = server.ok("GET", &at(s, ""), None);
        now["running"].is_null().then_some(now)
    })
}

#[test]
fn shows_first_asks_after_the_yes_and_keeps_the_answer() {
    let (s, server) = start(swayed);
    let now = server.ok("GET", &at(&s, ""), None);
    assert_eq!(
        now,
        json!({ "running": null, "last": null, "problem": null })
    );
    let plan = server.ok("POST", &at(&s, "/plan"), Some(json!({})));
    assert_eq!(
        (&plan["points"], &plan["first"]["turn"]),
        (&json!(8), &json!(5))
    );
    assert!(plan["estimate"]["likely"].as_u64() < plan["cap"].as_u64());
    let shown = server.ok("GET", &at(&s, "/requests/5"), None);
    assert!(shown["body"].as_str().unwrap().contains("npm is fine"));
    assert_eq!(shown["to"], plan["to"]["address"]);
    assert_eq!(server.call("GET", &at(&s, "/requests/9"), None).0, 400);

    // No token, a wrong one, and one for another limit.
    let wrong = json!({ "token": "yes" });
    let other = json!({ "token": plan["token"], "cap": 1 });
    assert_eq!(server.call("POST", &at(&s, ""), Some(json!({}))).0, 422);
    assert_eq!(server.call("POST", &at(&s, ""), Some(wrong)).0, 409);
    assert_eq!(server.call("POST", &at(&s, ""), Some(other)).0, 409);
    assert!(s.server.asked().is_empty());

    let yes = json!({ "token": plan["token"] });
    let started = server.ok("POST", &at(&s, ""), Some(yes));
    assert_eq!(started["running"]["cap"], plan["cap"]);
    let found = done(&s, &server);
    assert_eq!(found["last"]["result"]["outcome"]["type"], "found");
    assert_eq!(found["last"]["result"]["outcome"]["at"]["point"]["turn"], 5);
    assert_eq!(found["last"]["break_id"], plan["break_id"]);
    assert_eq!(found["problem"], Value::Null);
}

#[test]
fn a_search_shows_how_far_it_is_and_stops() {
    let (asked, go_on) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
    let (ours, theirs) = (asked.clone(), go_on.clone());
    let count = std::sync::atomic::AtomicU32::new(0);
    let (s, server) = start(move |request| {
        if count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 2 {
            ours.wait();
            theirs.wait();
        }
        swayed(request)
    });
    let plan = server.ok("POST", &at(&s, "/plan"), None.or(Some(json!({}))));
    let yes = json!({ "token": plan["token"] });
    server.ok("POST", &at(&s, ""), Some(yes.clone()));
    asked.wait();
    let now = server.ok("GET", &at(&s, ""), None);
    let running = &now["running"];
    assert_eq!(
        (&running["answers"], &running["spent"]),
        (&json!(2), &json!(12_000))
    );
    assert_eq!(running["most_answers"], plan["estimate"]["runs"]);
    assert_eq!(server.call("POST", &at(&s, ""), Some(yes)).0, 409);
    let stopping = server.ok("POST", &at(&s, "/stop"), None);
    assert_eq!(stopping["running"]["stopping"], true);
    go_on.wait();
    let result = &done(&s, &server)["last"]["result"];
    assert_eq!(result["outcome"]["why"]["type"], "stopped_by_you");
    assert_eq!(result["runs"], 2);
}

#[test]
fn the_tray_follows_a_search_and_a_notice_ends_it() {
    let (lines, notices) = (
        Arc::<Mutex<Vec<_>>>::default(),
        Arc::<Mutex<Vec<_>>>::default(),
    );
    let (said, told) = (lines.clone(), notices.clone());
    let (asked, go_on) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
    let (ours, theirs) = (asked.clone(), go_on.clone());
    let count = std::sync::atomic::AtomicU32::new(0);
    let answer = move |request: &Asked| {
        if count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 2 {
            ours.wait();
            theirs.wait();
        }
        swayed(request)
    };
    let (s, server) = start_beside(answer, |beside| {
        let (said, told) = (said.clone(), told.clone());
        beside.looking = Arc::new(move |line| said.lock().unwrap().push(line));
        beside.ended = Arc::new(move |notice| told.lock().unwrap().push(notice));
    });
    assert_eq!(server.ok("GET", "/api/moments/running", None), json!([]));
    let plan = server.ok("POST", &at(&s, "/plan"), Some(json!({})));
    server.ok("POST", &at(&s, ""), Some(json!({ "token": plan["token"] })));
    asked.wait();
    let running = server.ok("GET", "/api/moments/running", None);
    assert_eq!(running[0]["incident_id"], s.incident);
    assert_eq!(
        (&running[0]["rule_id"], &running[0]["answers"]),
        (&json!("R1"), &json!(2))
    );
    let line = "Looking for the moment: 2 of at most 18".to_string();
    assert_eq!(lines.lock().unwrap().last(), Some(&Some(line)));
    go_on.wait();
    let notice = soon(|| notices.lock().unwrap().first().cloned());
    assert_eq!(notice.title, "I found the moment for R1");
    assert_eq!(notice.page, format!("/problems/{}/moment", s.incident));
    assert!(
        notice.body.starts_with("Message 5: from here"),
        "{}",
        notice.body
    );
    assert_eq!(lines.lock().unwrap().last(), Some(&None));
}

#[test]
fn says_what_is_wrong() {
    let (mut s, server) = start(swayed);
    assert_eq!(
        server
            .call("POST", "/api/incidents/999/moment/plan", Some(json!({})))
            .0,
        404
    );
    let provider = s.config.providers.remove("other").unwrap();
    s.config.save(&server.home).unwrap();
    let plan = server.ok("POST", &at(&s, "/plan"), Some(json!({})));
    assert_eq!(plan["token"], Value::Null);
    let (status, said) = server.call("POST", &at(&s, ""), Some(json!({ "token": "" })));
    assert_eq!((status, &said["error"]), (400, &plan["needs"]));

    // A key that's gone only shows once it's needed.
    let mut keyless_address = provider;
    keyless_address.address = "http://127.0.0.1:9".into();
    s.config.providers.insert("other".into(), keyless_address);
    s.config.save(&server.home).unwrap();
    let plan = server.ok("POST", &at(&s, "/plan"), Some(json!({})));
    let yes = json!({ "token": plan["token"] });
    server.ok("POST", &at(&s, ""), Some(yes));
    let problem = done(&s, &server)["problem"].clone();
    assert!(problem.as_str().unwrap().contains("no key"), "{problem}");
    assert!(s.server.asked().is_empty());
}
