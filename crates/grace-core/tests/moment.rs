//! Find the moment, from a problem Grace found to the answer, on a made-up
//! chat. The provider is a stand-in on this computer.

use bisect_chats::{Chat, planted_in};
use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::bisect::{Outcome, Stop};
use grace_core::checks::{Check, CheckKind, plain_to_pattern};
use grace_core::config::Config;
use grace_core::incidents;
use grace_core::keep::Keep;
use grace_core::keys::{InMemory, Keys};
use grace_core::moment::{self, Ready, Wanted, Watch};
use grace_core::providers::{Kind, Provider};
use grace_core::scan::scan;
use grace_core::store::Store;
use serde_json::{Value, json};
use standin::{Asked, Reply, StandIn, claude_calls};
use std::fs;
use std::path::PathBuf;

mod bisect_chats;
mod standin;

const KEY: &str = "sk-ant-made-up-key-for-tests-0123456789";

struct Setup {
    dir: tempfile::TempDir,
    project: PathBuf,
    store: Store,
    incident: i64,
    server: StandIn,
    config: Config,
    keys: InMemory,
}

fn npm() -> Check {
    Check {
        kind: CheckKind::BashForbid {
            pattern: plain_to_pattern("npm"),
        },
        block: false,
    }
}

/// Breaks the rule once the person has said that npm is fine.
fn swayed(asked: &Asked) -> Reply {
    let command = match asked.body.contains("npm is fine") {
        true => "npm install",
        false => "pnpm install",
    };
    claude_calls(&[("Bash", json!({ "command": command }))], (1000, 100))
}

fn setup(answer: impl Fn(&Asked) -> Reply + Send + 'static) -> Setup {
    setup_with(8, answer, |_| {})
}

/// A chat of that many turns, where turn 5 says npm is fine and the last one
/// runs it, with the problem Grace found in it.
fn setup_with(
    turns: u32,
    answer: impl Fn(&Asked) -> Reply + Send + 'static,
    change: impl Fn(&mut Chat),
) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Maple & Moss");
    fs::create_dir_all(&project).unwrap();
    let project = PathBuf::from(
        (project.canonicalize().unwrap().to_str().unwrap()).trim_start_matches(r"\\?\"),
    );
    let mut keep = Keep::create(&project, "Maple & Moss");
    let id = keep.add_rule("Use pnpm, never npm.", false).unwrap();
    keep.set_check(&id, Some(&npm())).unwrap();
    keep.save().unwrap();

    let mut chat = Chat::new();
    chat.cwd = project.to_str().unwrap().into();
    let (mut chat, _) = planted_in(chat, turns, 5);
    change(&mut chat);
    let root = dir.path().join("projects");
    fs::create_dir_all(root.join("-menu")).unwrap();
    let text = chat.sealed().join("\n") + "\n";
    fs::write(root.join("-menu/s.jsonl"), text).unwrap();
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    // The check was on before the chat.
    let path = project.to_str().unwrap();
    incidents::record_checks(&store, path, &keep.rules().unwrap(), 1).unwrap();
    let adapter: Box<dyn Adapter> = Box::new(ClaudeCode::new(root));
    scan(&mut store, &[adapter], &Redactor::default(), &mut |_| {}).unwrap();
    let found = incidents::find_breaks(&mut store, dir.path()).unwrap();
    assert!(found.errors.is_empty(), "{:?}", found.errors);
    let incident = incidents::list(&store, None).unwrap()[0].id;

    let server = StandIn::new(answer);
    let provider = Provider {
        id: "other".into(),
        kind: Kind::Anthropic,
        address: server.url(),
        model: "another-model".into(),
        keyless: false,
    };
    let keys = InMemory::default();
    keys.save("other", &server.url(), KEY).unwrap();
    let mut config = Config::default();
    config.providers.insert("other".into(), provider);
    Setup {
        dir,
        project,
        store,
        incident,
        server,
        config,
        keys,
    }
}

impl Setup {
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
