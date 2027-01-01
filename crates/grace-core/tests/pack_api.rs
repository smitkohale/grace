//! Packs and the profile through the API (spec §8.7).
#![cfg(feature = "server")]

mod common;
mod served;

use serde_json::{Value, json};

#[test]
fn a_pack_through_the_api_has_the_profile_and_fits() {
    let server = served::start();
    assert_eq!(server.ok("GET", "/api/profile", None), Value::Null);
    let put = |text: &str| server.ok("PUT", "/api/profile", Some(json!({ "text": text })));
    let kept = put("I run a plant shop.");
    assert_eq!(kept["before"], Value::Null);
    assert_eq!(kept["profile"]["text"], "I run a plant shop.");
    // What was there comes back, for Undo.
    let kept = put("I teach.");
    assert_eq!(kept["before"]["text"], "I run a plant shop.");
    assert_eq!(server.ok("GET", "/api/profile", None)["text"], "I teach.");

    let base = format!("/api/projects/{}/pack", server.project);
    let pack = server.ok("GET", &format!("{base}?for=chatgpt"), None);
    assert_eq!(pack["target"], "chatgpt");
    assert_eq!(pack["budget"], 2000);
    let text = pack["text"].as_str().unwrap();
    assert!(text.contains("I teach."), "{text}");
    assert!(text.ends_with("Make the checkout faster"), "{text}");
    let small = server.ok("GET", &format!("{base}?for=generic&budget=500"), None);
    assert_eq!(small["budget"], 500);
    assert!(small["tokens"].as_u64().unwrap() <= 500);
}

#[test]
fn a_pack_that_cant_be_made_says_why() {
    let server = served::start();
    let base = format!("/api/projects/{}/pack", server.project);
    let (status, _) = server.call("GET", &format!("{base}?for=bard"), None);
    assert_eq!(status, 400);
    let (status, why) = server.call("GET", &format!("{base}?for=claude&budget=3"), None);
    assert_eq!(status, 400);
    assert!(why["error"].as_str().unwrap().contains("isn't enough"));
    let (status, _) = server.call("GET", "/api/projects/999/pack?for=claude", None);
    assert_eq!(status, 404);
    let long = json!({ "text": "a".repeat(3000) });
    let (status, _) = server.call("PUT", "/api/profile", Some(long));
    assert_eq!(status, 400);
}
