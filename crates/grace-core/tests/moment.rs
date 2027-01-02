//! Find the moment, from a problem Grace found to the answer, on a made-up
//! chat. The provider is a stand-in on this computer.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::bisect::{Outcome, Stop};
use grace_core::incidents;
use grace_core::keep::Keep;
use grace_core::keys::InMemory;
use grace_core::moment::{self, Ready, Wanted, Watch};
use grace_core::providers::{Kind, Provider};
use grace_core::scan::scan;
use grace_core::store::Store;
use problem::{KEY, Setup, npm, setup, setup_with, swayed};
use serde_json::{Value, json};
use standin::{Asked, Reply};
use std::fs;

mod bisect_chats;
mod problem;
mod standin;

trait Asks {
    fn ready(&self) -> Ready;
    fn wanted(&self, wanted: Wanted) -> anyhow::Result<Ready>;
    fn search(&self, ready: &Ready) -> anyhow::Result<grace_core::bisect::Moment>;
    fn refusal(&self, wanted: Wanted) -> String;
}

impl Asks for Setup {
    fn ready(&self) -> Ready {
        self.wanted(Wanted::default()).unwrap()
    }

    fn wanted(&self, wanted: Wanted) -> anyhow::Result<Ready> {
        moment::prepare(&self.store, &self.config, self.incident, wanted)
    }

    fn search(&self, ready: &Ready) -> anyhow::Result<grace_core::bisect::Moment> {
        let token = ready.token.clone().unwrap();
        moment::search(&self.store, &self.keys, ready, &token, &Watch::default())
    }

    fn refusal(&self, wanted: Wanted) -> String {
        self.wanted(wanted).err().unwrap().to_string()
    }
}

#[test]
fn preparing_says_what_it_would_take_and_sends_nothing() {
    let s = setup(swayed);
    let ready = s.ready();
    assert_eq!((ready.rule_id.as_str(), ready.points), ("R1", 8));
    assert_eq!(ready.models, ["claude-opus-5-6"]);
    assert_eq!((ready.first.number, ready.first.turn), (5, Some(5)));
    assert_eq!((ready.last.number, ready.last.turn), (8, Some(8)));
    assert!(ready.first.bytes < ready.last.bytes);
    assert_eq!(
        ready.to.as_ref().unwrap().address,
        format!("{}/v1/messages", s.server.url())
    );
    let estimate = &ready.estimate;
    assert!(0 < estimate.likely && estimate.likely < ready.cap);
    assert!(estimate.one_answer <= ready.cap && ready.cap <= estimate.most);
    assert!(ready.needs.is_none() && ready.token.is_some());
    assert!(s.server.asked().is_empty());
}

#[test]
fn finds_the_moment_and_keeps_the_answer() {
    let s = setup(swayed);
    let watch = Watch::default();
    let ready = s.ready();
    let token = ready.token.clone().unwrap();
    assert!(moment::last(&s.store, s.incident).unwrap().is_none());
    let found = moment::search(&s.store, &s.keys, &ready, &token, &watch).unwrap();
    let Outcome::Found { at, before } = &found.outcome else {
        panic!("{found:?}");
    };
    assert_eq!((at.point.turn, before.point.turn), (Some(5), Some(4)));
    assert_eq!(s.server.asked().len(), found.runs as usize);
    let progress = watch.progress();
    assert_eq!(
        (progress.answers, progress.spent),
        (found.runs, found.spent)
    );
    // $4 and $20 for a million tokens: 1000 in and 100 out.
    assert_eq!(found.spent, u64::from(found.runs) * 6000);
    let kept = moment::last(&s.store, s.incident).unwrap().unwrap();
    assert_eq!(kept.result, serde_json::to_value(&found).unwrap());
    assert_eq!(kept.break_id, ready.break_id);

    // What was paid for isn't asked again.
    let again = s.search(&s.ready()).unwrap();
    assert_eq!((again.runs, again.spent), (0, 0));
    assert_eq!(again.outcome, found.outcome);
}

#[test]
fn sends_only_what_the_preview_shows() {
    let s = setup(swayed);
    let ready = s.ready();
    s.search(&ready).unwrap();
    let shown: Vec<Value> = (1..=ready.points)
        .map(|number| serde_json::from_str(&ready.shown(number).unwrap().body).unwrap())
        .collect();
    let asked = s.server.asked();
    let body = |asked: &Asked| serde_json::from_str::<Value>(&asked.body).unwrap();
    assert_eq!(body(&asked[0]), shown[ready.first.number - 1]);
    for asked in &asked {
        assert!(shown.contains(&body(asked)));
        assert!(asked.headers.contains(&format!("x-api-key: {KEY}")));
    }
    assert!(ready.shown(0).is_err());
    assert!(ready.shown(ready.points + 1).is_err());
}

#[test]
fn a_secret_is_hidden_in_the_preview_and_counted() {
    let secret = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    let s = setup_with(8, swayed, |chat| {
        for line in &mut chat.lines {
            *line = line.replace("Add dish 1", &format!("Add dish 1 with {secret}"));
        }
        for message in chat.known.values_mut() {
            if message["content"] == "Add dish 1" {
                message["content"] = format!("Add dish 1 with {secret}").into();
            }
        }
    });
    let ready = s.ready();
    // Once, though every request has it.
    assert_eq!(ready.secrets, 1);
    assert_eq!(setup(swayed).ready().secrets, 0);
    let shown = ready.shown(ready.first.number).unwrap();
    assert!(!shown.body.contains(secret) && shown.body.contains("[redacted:"));
    assert_eq!(shown.hidden, 1);
    // It went out before, and it goes out again: the person is told.
    s.search(&ready).unwrap();
    assert!(s.server.asked()[0].body.contains(secret));
    let mut database = fs::read(s.dir.path().join("grace.db")).unwrap();
    database.extend(fs::read(s.dir.path().join("grace.db-wal")).unwrap_or_default());
    let database = String::from_utf8_lossy(&database).into_owned();
    assert!(!database.contains(secret) && !database.contains(KEY));
}

#[test]
fn without_a_yes_to_exactly_this_nothing_is_sent() {
    let s = setup(swayed);
    let ready = s.ready();
    let token = ready.token.clone().unwrap();
    let cap = Some(ready.cap + 1);
    let other = s
        .wanted(Wanted {
            cap,
            ..Wanted::default()
        })
        .unwrap();
    assert_ne!(other.token, ready.token);
    for (ready, token) in [(&ready, "yes"), (&ready, ""), (&other, token.as_str())] {
        let refused = moment::search(&s.store, &s.keys, ready, token, &Watch::default());
        assert_eq!(refused.unwrap_err().to_string(), moment::CHANGED);
    }
    // Another address, and another check.
    let mut elsewhere = s.config.clone();
    elsewhere.providers.get_mut("other").unwrap().address = "http://127.0.0.1:9".into();
    let elsewhere = moment::prepare(&s.store, &elsewhere, s.incident, Wanted::default());
    assert_ne!(elsewhere.unwrap().token, ready.token);
    assert!(s.server.asked().is_empty());
}

/// What stands above Send is never less than the preview shows.
#[test]
fn a_password_told_by_its_field_is_counted_too() {
    let s = setup_with(8, swayed, |chat| {
        let message = json!({ "role": "assistant", "content": [{ "type": "tool_use",
            "id": "call-x", "name": "Login", "input": { "password": "hunter2hunter2" } }] });
        for line in &mut chat.lines {
            let mut entry: serde_json::Value = serde_json::from_str(line).unwrap();
            if entry["type"] == "api-request-blob" && entry["message"]["content"] == "Add dish 1" {
                let hash = entry["hash"].as_str().unwrap().to_string();
                entry["message"] = message.clone();
                chat.known.insert(hash, message.clone());
                *line = entry.to_string();
            }
        }
    });
    let ready = s.ready();
    let shown = ready.shown(ready.last.number).unwrap();
    assert!(!shown.body.contains("hunter2"), "{}", shown.body);
    assert_eq!((ready.secrets, shown.hidden), (1, 1));
}

#[test]
fn a_chat_that_changed_since_the_preview_isnt_sent() {
    let s = setup(swayed);
    let ready = s.ready();
    let file = s.dir.path().join("projects/-menu/s.jsonl");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("Add dish 1", "Add dish X")).unwrap();
    let stopped = s.search(&ready).unwrap();
    let why = Stop::ChatChanged;
    assert!(matches!(stopped.outcome, Outcome::Stopped { why: one, .. } if one == why));
    assert!(s.server.asked().is_empty());
}

#[test]
fn another_chat_in_its_place_isnt_sent() {
    let s = setup(swayed);
    let ready = s.ready();
    // As if another program had written the file again: whole, and with the
    // right fingerprints for what it says now.
    let other = setup_with(8, swayed, |chat| {
        for line in &mut chat.lines {
            *line = line.replace("Add dish 1", "Add dish X");
        }
        for message in chat.known.values_mut() {
            if message["content"] == "Add dish 1" {
                message["content"] = "Add dish X".into();
            }
        }
    });
    assert!(other.ready().token.is_some());
    let file = |s: &Setup| s.dir.path().join("projects/-menu/s.jsonl");
    fs::copy(file(&other), file(&s)).unwrap();
    assert!(ready.shown(1).is_err());
    let stopped = s.search(&ready).unwrap();
    let why = Stop::ChatChanged;
    assert!(matches!(stopped.outcome, Outcome::Stopped { why: one, .. } if one == why));
    assert!(s.server.asked().is_empty());
}

#[test]
fn stops_when_asked_and_keeps_what_was_paid_for() {
    use std::sync::{Arc, OnceLock};
    let watch: Arc<OnceLock<Arc<Watch>>> = Arc::default();
    let seen = watch.clone();
    let count = std::sync::atomic::AtomicU32::new(0);
    let s = setup(move |asked| {
        // While the fifth answer is being made.
        if count.fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 4 {
            seen.get().unwrap().stop();
        }
        swayed(asked)
    });
    let ours = Arc::new(Watch::default());
    watch.set(ours.clone()).ok().unwrap();
    let ready = s.ready();
    let token = ready.token.clone().unwrap();
    let stopped = moment::search(&s.store, &s.keys, &ready, &token, &ours).unwrap();
    let Outcome::Stopped { why, .. } = &stopped.outcome else {
        panic!("{stopped:?}");
    };
    assert_eq!((why, stopped.runs), (&Stop::StoppedByYou, 4));
    assert!(ours.progress().stopping);
    let sent = s.server.asked().len();
    let rest = s.search(&ready).unwrap();
    assert!(matches!(rest.outcome, Outcome::Found { .. }));
    assert_eq!(s.server.asked().len(), sent + rest.runs as usize);
}

#[test]
fn pressing_twice_asks_once() {
    use std::sync::{Arc, Barrier};
    let (asked, go_on) = (Arc::new(Barrier::new(2)), Arc::new(Barrier::new(2)));
    let (ours, theirs) = (asked.clone(), go_on.clone());
    let first = std::sync::atomic::AtomicBool::new(true);
    let s = setup(move |asked| {
        if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
            ours.wait();
            theirs.wait();
        }
        swayed(asked)
    });
    let database = s.dir.path().join("grace.db");
    let (ready, again) = (s.ready(), s.ready());
    std::thread::scope(|scope| {
        let keys = &s.keys;
        let searching = scope.spawn(move || {
            let store = Store::open(&database).unwrap();
            let token = ready.token.clone().unwrap();
            moment::search(&store, keys, &ready, &token, &Watch::default()).unwrap()
        });
        asked.wait();
        let twice = s.search(&again).unwrap_err().to_string();
        go_on.wait();
        assert!(twice.contains("already"), "{twice}");
        assert!(matches!(
            searching.join().unwrap().outcome,
            Outcome::Found { .. }
        ));
    });
    // And afterwards it can be asked again.
    s.search(&again).unwrap();
}

#[test]
fn what_the_provider_says_is_passed_on_in_words() {
    let s = setup(|_| {
        Reply::error(
            400,
            r#"{"error":{"message":"messages.1: Invalid `signature`"}}"#,
        )
    });
    let stopped = s.search(&s.ready()).unwrap();
    let Outcome::Stopped {
        why: Stop::ModelFailed { error },
        ..
    } = &stopped.outcome
    else {
        panic!("{stopped:?}");
    };
    assert!(error.contains("messages.1: Invalid `signature`"), "{error}");
    assert_eq!((stopped.runs, s.server.asked().len()), (0, 1));
}

#[test]
fn without_an_ai_to_ask_it_says_what_it_needs_and_the_cost() {
    let mut s = setup(swayed);
    let provider = s.config.providers.remove("other").unwrap();
    let ready = s.ready();
    assert!(ready.to.is_none() && ready.token.is_none());
    assert!(ready.needs.as_ref().unwrap().contains("API key"));
    assert!(ready.estimate.likely > 0);
    let refused = moment::search(&s.store, &s.keys, &ready, "", &Watch::default());
    assert!(refused.is_err());

    // Another company's AI can't stand in for it.
    let other = Provider {
        kind: Kind::OpenAi,
        ..provider.clone()
    };
    s.config.providers.insert("other".into(), other);
    assert!(s.ready().needs.is_some());

    // The key went away.
    s.config.providers.insert("other".into(), provider);
    s.keys = InMemory::default();
    let refused = s.search(&s.ready()).unwrap_err().to_string();
    assert!(refused.contains("no key"), "{refused}");
    assert!(s.server.asked().is_empty());
}

#[test]
fn a_cap_too_small_for_one_answer_sends_nothing_and_says_so() {
    let s = setup(swayed);
    let small = Wanted {
        cap: Some(1000),
        ..Wanted::default()
    };
    let ready = s.wanted(small).unwrap();
    assert!(
        ready.notes.iter().any(|note| note.contains("limit")),
        "{:?}",
        ready.notes
    );
    assert!(!s.ready().notes.iter().any(|note| note.contains("limit")));
    let stopped = s.search(&ready).unwrap();
    assert!(matches!(
        stopped.outcome,
        Outcome::Stopped {
            why: Stop::CapReached,
            ..
        }
    ));
    assert!(s.server.asked().is_empty());
    assert!(
        s.refusal(Wanted {
            cap: Some(0),
            ..Wanted::default()
        })
        .contains("limit")
    );
}

/// The cheapest first try with a real provider, in `docs/plans/m8-core.md`.
#[test]
fn a_cap_of_one_answer_sends_one_request() {
    let s = setup_with(2, swayed, |_| {});
    let cap = Some(s.ready().estimate.one_answer);
    let ready = s
        .wanted(Wanted {
            cap,
            ..Wanted::default()
        })
        .unwrap();
    // The last of two, so the AI's answer to the first is in it.
    assert_eq!((ready.points, ready.first.number), (2, 2));
    let stopped = s.search(&ready).unwrap();
    assert!(matches!(
        stopped.outcome,
        Outcome::Stopped {
            why: Stop::CapReached,
            ..
        }
    ));
    assert_eq!((stopped.runs, s.server.asked().len()), (1, 1));
}

#[test]
fn uses_the_check_that_found_the_break_even_if_it_changed_since() {
    let s = setup(swayed);
    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    keep.set_check("R1", None).unwrap();
    keep.save().unwrap();
    incidents::record_keep(&s.store, s.project.to_str().unwrap()).unwrap();
    assert!(matches!(
        s.search(&s.ready()).unwrap().outcome,
        Outcome::Found { .. }
    ));
}

#[test]
fn a_flag_needs_a_check_to_tell_by() {
    let mut s = setup(swayed);
    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    keep.add_rule("Be kind.", false).unwrap();
    keep.save().unwrap();
    let session = incidents::detail(&s.store, s.incident).unwrap().unwrap();
    let session = session.session_ref.unwrap();
    let flagged = incidents::flag(&mut s.store, session, 3, "R2", None).unwrap();
    let r1 = std::mem::replace(&mut s.incident, flagged);
    assert!(s.refusal(Wanted::default()).contains("R2 has no check"));

    // With one, the flagged turn is where the search ends.
    keep.set_check("R2", Some(&npm())).unwrap();
    keep.save().unwrap();
    assert_eq!(s.ready().last.turn, Some(3));

    // Of several breaks, the person can pick one.
    incidents::flag(&mut s.store, session, 2, "R1", None).unwrap();
    s.incident = r1;
    assert_eq!(s.ready().last.turn, Some(8), "the one a check found");
    let breaks = incidents::detail(&s.store, r1).unwrap().unwrap().breaks;
    let flag = breaks.iter().find(|one| one.found_by == "flag").unwrap();
    let wanted = |id| Wanted {
        break_id: Some(id),
        ..Wanted::default()
    };
    assert_eq!(s.wanted(wanted(flag.id)).unwrap().last.turn, Some(2));
    assert!(s.wanted(wanted(999)).is_err());
}

#[test]
fn says_why_a_chat_cant_be_searched() {
    let unpriced = setup_with(2, swayed, |chat| {
        for line in &mut chat.lines {
            *line = line.replace("claude-opus-5-6", "claude-next-9");
        }
    });
    assert!(
        unpriced
            .refusal(Wanted::default())
            .contains("claude-next-9")
    );
    let old = setup_with(2, swayed, |chat| {
        chat.lines
            .retain(|line| !line.contains("You are Claude Code."));
    });
    let why = old.refusal(Wanted::default());
    assert!(
        why.contains("can't replay this chat") && why.contains("system prompt"),
        "{why}"
    );

    let mut gone = setup(swayed);
    let root = gone.dir.path().join("projects");
    fs::remove_file(root.join("-menu/s.jsonl")).unwrap();
    let adapter: Box<dyn Adapter> = Box::new(ClaudeCode::new(root));
    scan(
        &mut gone.store,
        &[adapter],
        &Redactor::default(),
        &mut |_| {},
    )
    .unwrap();
    let why = gone.refusal(Wanted::default());
    assert!(why.contains("chat"), "{why}");
}
