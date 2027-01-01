//! Context packs (spec §8.7): a brief to paste into any chat.

mod common;

use common::{Fixture, NOW, SECRET, Spec, ms};
use grace_core::TaskStatus;
use grace_core::keep::Keep;
use grace_core::pack::{self, Ask, LeftOut, Pack, Target};
use grace_core::resume::estimate_tokens;
use grace_core::store::ProjectRow;
use std::path::Path;

const NAME: &str = "Maple & Moss";
const PROFILE: &str = "I run a small plant shop.\nI like short answers.";

/// A project with three rules (the last one pinned), two decisions and a
/// session.
fn shop() -> (Fixture, ProjectRow) {
    let mut fixture = Fixture::new();
    let folder = fixture.project(NAME);
    let mut keep = Keep::create(&folder, NAME);
    keep.add_rule("Use pnpm, never npm.", false).unwrap();
    keep.add_rule("Never edit files in migrations/.", false)
        .unwrap();
    keep.add_rule("Prices are in euros.", true).unwrap();
    keep.add_decision("Use PostgreSQL, not MySQL.", "2026-11-26")
        .unwrap();
    keep.add_decision("Ship on Fridays.", "2026-12-01").unwrap();
    keep.save().unwrap();
    session(&mut fixture, &folder);
    let project = row(&fixture);
    (fixture, project)
}

fn session(fixture: &mut Fixture, folder: &Path) {
    fixture.session(
        folder,
        Spec {
            id: "s1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[("Make the checkout faster", 4)],
            tasks: &[
                ("Write the tests", TaskStatus::Pending, 8),
                ("Cache the basket", TaskStatus::InProgress, 9),
            ],
            edits: &[("src/basket.ts", 12)],
            ..Spec::default()
        },
    );
}

fn row(fixture: &Fixture) -> ProjectRow {
    fixture.store.list_projects().unwrap().remove(0)
}

fn change(fixture: &Fixture, change: impl FnOnce(&mut Keep)) {
    let mut keep = Keep::load(&fixture.project(NAME)).unwrap().unwrap();
    change(&mut keep);
    keep.save().unwrap();
}

fn build(fixture: &Fixture, project: &ProjectRow, budget: Option<usize>) -> Pack {
    try_build(fixture, project, budget).unwrap()
}

fn try_build(
    fixture: &Fixture,
    project: &ProjectRow,
    budget: Option<usize>,
) -> anyhow::Result<Pack> {
    let ask = Ask {
        target: Target::ChatGpt,
        budget,
        profile: Some(PROFILE.into()),
    };
    pack::build(&fixture.store, project, &ask, ms(NOW))
}

#[test]
fn a_pack_has_every_part() {
    let (fixture, project) = shop();
    let pack = build(&fixture, &project, None);
    assert_eq!(
        pack.text,
        "Please help me with my project Maple & Moss. This is what you need to know. Grace, an app on my computer, put it together on 2026-12-17 12:00 UTC.

## About me
I run a small plant shop.
I like short answers.

## Rules to follow
- [R1] Use pnpm, never npm.
- [R2] Never edit files in migrations/.
- [R3] Prices are in euros.

## Decisions already made
- [D1] Use PostgreSQL, not MySQL. (2026-11-26)
- [D2] Ship on Fridays. (2026-12-01)

## Where I left off
Last session: Claude Code, 2026-12-17 08:49 to 10:09 UTC (1 h 20 min), 1 turn.
Last asked: “Make the checkout faster”
In progress: “Cache the basket”. To do: “Write the tests”.
Files changed: src/basket.ts.

## Current task
Cache the basket"
    );
    assert_eq!(pack.left_out, LeftOut::default());
    assert_eq!(pack.tokens, estimate_tokens(&pack.text));
    assert_eq!(pack.budget, Target::ChatGpt.budget());
}

#[test]
fn every_budget_is_kept_and_everything_left_out_is_named() {
    let (fixture, project) = shop();
    let mut smaller = 0;
    for budget in 1..500 {
        let Ok(pack) = try_build(&fixture, &project, Some(budget)) else {
            continue;
        };
        smaller += 1;
        assert!(pack.tokens <= budget, "{budget}: {}", pack.text);
        assert!(pack.text.ends_with("## Current task\nCache the basket"));
        for (id, text) in [
            ("R1", "Use pnpm, never npm."),
            ("R2", "Never edit files in migrations/."),
            ("R3", "Prices are in euros."),
        ] {
            let whole = pack.text.contains(&format!("- [{id}] {text}\n"));
            let named = pack.left_out.rules.iter().any(|rule| rule.id == id);
            assert!(whole != named, "{budget}, {id}: {}", pack.text);
            assert!(pack.text.contains(id), "{budget}, {id}: {}", pack.text);
        }
    }
    assert!(smaller > 200, "{smaller}");
}

#[test]
fn the_least_important_parts_go_first() {
    let (fixture, project) = shop();
    // What is gone at each budget, from a full pack down.
    let mut order: Vec<&str> = Vec::new();
    for budget in (1..500).rev() {
        let Ok(pack) = try_build(&fixture, &project, Some(budget)) else {
            break;
        };
        for part in [
            "Files changed",
            "short answers",
            "plant shop",
            "[D1]",
            "[D2]",
            "Last session",
            "never npm",
            "migrations/",
            "in euros",
        ] {
            if !pack.text.contains(part) && !order.contains(&part) {
                order.push(part);
            }
        }
    }
    let at = |part: &str| order.iter().position(|one| *one == part);
    let strictly = |first: &str, then: &str| {
        assert!(at(first).is_some(), "{first} never went: {order:?}");
        assert!(
            at(then).is_none_or(|then| at(first) < Some(then)),
            "{order:?}"
        );
    };
    strictly("Files changed", "short answers");
    strictly("short answers", "plant shop");
    strictly("plant shop", "[D1]");
    strictly("[D1]", "[D2]");
    strictly("[D2]", "Last session");
    strictly("Last session", "migrations/");
    strictly("never npm", "in euros");
}

#[test]
fn a_rule_too_long_for_the_budget_is_left_out_whole() {
    let (fixture, project) = shop();
    let long = format!("Always {}.", "check the stock twice ".repeat(100).trim());
    change(&fixture, |keep| {
        keep.update_rule("R1", Some(&long), None).unwrap();
    });
    let pack = build(&fixture, &project, Some(400));
    assert!(!pack.text.contains("check the stock"), "{}", pack.text);
    assert!(pack.text.contains("- [R2]"), "{}", pack.text);
    // Nothing less important takes its place.
    assert!(!pack.text.contains("[D2]"), "{}", pack.text);
    assert_eq!(pack.left_out.rules.len(), 1);
    assert_eq!(pack.left_out.rules[0].text, long);
    assert!(
        pack.text
            .contains("There wasn't room for rule R1, 2 decisions, my profile"),
        "{}",
        pack.text
    );
    assert!(pack.text.contains("Ask me for"), "{}", pack.text);
}

#[test]
fn a_budget_too_small_says_what_is_needed() {
    let (fixture, project) = shop();
    let error = try_build(&fixture, &project, Some(20))
        .unwrap_err()
        .to_string();
    let needed: usize = error
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|n| n.parse().ok())
        .max()
        .unwrap();
    assert!(error.contains("at least"), "{error}");
    assert!(try_build(&fixture, &project, Some(needed)).is_ok());
    assert!(try_build(&fixture, &project, Some(needed - 1)).is_err());
}

#[test]
fn secrets_never_reach_a_pack() {
    let mut fixture = Fixture::new();
    let folder = fixture.project(NAME);
    let mut keep = Keep::create(&folder, NAME);
    keep.add_rule(&format!("Call the API with {SECRET}."), true)
        .unwrap();
    keep.add_decision("Mail sam@example.com on Fridays.", "2026-12-01")
        .unwrap();
    keep.save().unwrap();
    fixture.session(
        &folder,
        Spec {
            id: "s1",
            started: "2026-12-17T08:49:00.000Z",
            ended: "2026-12-17T10:09:00.000Z",
            prompts: &[("Log in with password=hunter2", 4)],
            ..Spec::default()
        },
    );
    let ask = Ask {
        target: Target::Generic,
        budget: None,
        profile: Some(format!("My key is {SECRET}\npassword: hunter2")),
    };
    let pack = pack::build(&fixture.store, &row(&fixture), &ask, ms(NOW)).unwrap();
    for secret in ["sk-ant", "hunter2", "sam@example.com"] {
        assert!(!pack.text.contains(secret), "{}", pack.text);
    }
    assert!(pack.text.contains("- [R1] Call the API with [redacted:"));
    // What was left out is shown to the person too.
    let ask = Ask {
        budget: Some(130),
        ..ask
    };
    let pack = pack::build(&fixture.store, &row(&fixture), &ask, ms(NOW)).unwrap();
    assert!(!format!("{pack:?}").contains("sk-ant"), "{pack:?}");
}

#[test]
fn a_pack_gives_away_no_folder_and_no_hand_off_mark() {
    let (fixture, project) = shop();
    let text = build(&fixture, &project, None).text;
    assert!(!text.contains(&project.path), "{text}");
    assert!(!text.contains("Grace hand-off"), "{text}");
}

#[test]
fn a_project_without_rules_or_profile_has_no_empty_parts() {
    let mut fixture = Fixture::new();
    let folder = fixture.project(NAME);
    session(&mut fixture, &folder);
    let ask = Ask {
        target: Target::Claude,
        budget: None,
        profile: Some("  \n".into()),
    };
    let text = pack::build(&fixture.store, &row(&fixture), &ask, ms(NOW))
        .unwrap()
        .text;
    for heading in ["About me", "Rules", "Decisions"] {
        assert!(!text.contains(heading), "{text}");
    }
}

#[test]
fn the_current_task_falls_back_to_what_was_last_asked() {
    let mut fixture = Fixture::new();
    let folder = fixture.project(NAME);
    let spec = Spec {
        id: "s1",
        started: "2026-12-17T08:49:00.000Z",
        ended: "2026-12-17T10:09:00.000Z",
        prompts: &[("Make the checkout faster", 4)],
        ..Spec::default()
    };
    fixture.session(&folder, spec);
    let text = |fixture: &Fixture| {
        let project = row(fixture);
        build(fixture, &project, None).text
    };
    let now = text(&fixture);
    assert!(
        now.ends_with("## Current task\nMake the checkout faster"),
        "{now}"
    );
    assert!(!now.contains("Last asked"), "said twice: {now}");

    grace_core::tasks::add(&fixture.store, &row(&fixture).path, "Call the supplier").unwrap();
    let now = text(&fixture);
    assert!(now.ends_with("## Current task\nCall the supplier"), "{now}");
}

#[test]
fn a_missing_folder_is_said_not_packed_without_rules() {
    let (fixture, project) = shop();
    std::fs::remove_dir_all(&project.path).unwrap();
    let error = try_build(&fixture, &project, None).unwrap_err().to_string();
    assert!(error.contains("folder isn't at"), "{error}");
}

#[test]
fn targets_are_known_by_name() {
    for target in Target::ALL {
        assert_eq!(Target::parse(target.as_str()), Some(target));
        assert!(target.budget() >= 1000);
    }
    assert_eq!(Target::parse("bard"), None);
    assert_eq!(Target::ChatGpt.as_str(), "chatgpt");
    assert_eq!(Target::ChatGpt.display_name(), "ChatGPT");
}
