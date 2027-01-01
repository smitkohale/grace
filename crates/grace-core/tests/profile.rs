//! What the person lets Grace say about them (spec §8.7), and packs with it.

mod common;

use common::{Fixture, NOW, SECRET, Spec, ms};
use grace_core::pack::{self, Target};
use grace_core::profile;

#[test]
fn a_profile_is_kept_replaced_and_taken_away() {
    let fixture = Fixture::new();
    let store = &fixture.store;
    assert_eq!(profile::get(store).unwrap(), None);
    let kept = profile::set(store, "  I run a plant shop.\nShort answers.\n\n").unwrap();
    let kept = kept.unwrap();
    assert_eq!(kept.text, "I run a plant shop.\nShort answers.");
    assert_eq!(profile::get(store).unwrap(), Some(kept));
    profile::set(store, "I teach.").unwrap();
    assert_eq!(profile::get(store).unwrap().unwrap().text, "I teach.");
    assert_eq!(profile::set(store, " \n ").unwrap(), None);
    assert_eq!(profile::get(store).unwrap(), None);
}

#[test]
fn secrets_never_reach_the_database() {
    let fixture = Fixture::new();
    let text = format!("My key is {SECRET}.\nWrite to sam@example.com.");
    let kept = profile::set(&fixture.store, &text).unwrap().unwrap();
    assert!(!kept.text.contains(SECRET), "{}", kept.text);
    assert!(!kept.text.contains("sam@example.com"), "{}", kept.text);
}

#[test]
fn one_that_is_too_long_is_refused_and_the_old_one_stays() {
    let fixture = Fixture::new();
    profile::set(&fixture.store, "I teach.").unwrap();
    let long = "é".repeat(profile::MOST_CHARS + 1);
    let err = profile::set(&fixture.store, &long).unwrap_err().to_string();
    assert!(err.contains("2,000 characters"), "{err}");
    let most = "é".repeat(profile::MOST_CHARS);
    assert_eq!(
        profile::get(&fixture.store).unwrap().unwrap().text,
        "I teach."
    );
    profile::set(&fixture.store, &most).unwrap();
}

#[test]
fn a_projects_pack_has_the_approved_profile() {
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
    let store = &fixture.store;
    let project = store.list_projects().unwrap().remove(0);
    let build =
        |budget| pack::for_project(store, &project, Target::Claude, budget, ms(NOW)).unwrap();
    assert!(!build(None).text.contains("About me"));
    profile::set(store, "I run a plant shop.").unwrap();
    let pack = build(Some(3_000));
    assert!(pack.text.contains("## About me\nI run a plant shop.\n"));
    assert_eq!((pack.target, pack.budget), (Target::Claude, 3_000));
}
