//! What the Ollama proxy sees, kept as sessions (spec §8.7), and what the
//! person is told and asked about it.

mod common;

use common::{Fixture, SECRET};
use grace_core::config::Config;
use grace_core::evidence;
use grace_core::ollama_chats::{self, Keeper, Notice};
use grace_core::ollama_proxy::{
    Fit, Leave, Message, RuleAtRisk, Seen, Sink, Size, Window, WindowSource,
};
use grace_core::saved_chats;
use grace_core::store::{SessionQuery, SessionRow, Store};
use grace_core::{EventKind, ToolId};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

struct Grace {
    fixture: Fixture,
    home: PathBuf,
    keeper: Keeper,
    told: Arc<Mutex<Vec<Notice>>>,
}

fn grace() -> Grace {
    let fixture = Fixture::new();
    let home = fixture.dir.path().join("grace home");
    let told: Arc<Mutex<Vec<Notice>>> = Arc::default();
    let keeper = keeper(&home, &told);
    Grace {
        fixture,
        home,
        keeper,
        told,
    }
}

fn keeper(home: &Path, told: &Arc<Mutex<Vec<Notice>>>) -> Keeper {
    let told = told.clone();
    let tell = move |notice| told.lock().unwrap().push(notice);
    Keeper::new(home.to_path_buf(), Arc::new(tell))
}

/// A request at this minute, from `user: …`, `assistant: …` and so on.
fn seen(minute: u32, messages: &[&str]) -> Seen {
    let messages = messages.iter().map(|message| {
        let (role, text) = message.split_once(": ").unwrap();
        Message {
            role: role.into(),
            text: text.into(),
        }
    });
    Seen {
        at: format!("2026-12-17T10:{minute:02}:00.000Z"),
        path: "/api/chat".into(),
        model: "small:2b".into(),
        messages: messages.collect(),
        size: Size {
            low: 3000,
            high: 4000,
        },
        window: Some(Window {
            tokens: 2048,
            source: WindowSource::Loaded,
        }),
        largest: Some(8192),
        fit: Fit::TooLong,
        refuses: false,
        rules_at_risk: vec![],
    }
}

fn risk(id: &str, certain: bool) -> RuleAtRisk {
    RuleAtRisk {
        id: id.into(),
        text: format!("The words of {id}."),
        certain,
    }
}

impl Grace {
    fn sessions(&self) -> Vec<SessionRow> {
        let store = &self.fixture.store;
        store.list_sessions(&SessionQuery::default()).unwrap()
    }

    fn only(&self) -> SessionRow {
        let mut all = self.sessions();
        assert_eq!(all.len(), 1, "{all:#?}");
        all.remove(0)
    }

    fn said(&self, session: &SessionRow) -> Vec<(EventKind, String)> {
        let detail = self.fixture.store.session_detail(session.id, None, 1000);
        let events = detail.unwrap().unwrap().events.into_iter();
        events.map(|event| (event.kind, event.summary)).collect()
    }
}

#[test]
fn a_request_is_a_session_with_its_words_and_evidence() {
    let grace = grace();
    grace.keeper.request(seen(
        5,
        &[
            "system: [R1] Be brief.",
            "user: What grows\nin shade?",
            "assistant: Moss.",
            "tool: 12 degrees",
            "user: And in sun?",
        ],
    ));
    let session = grace.only();
    assert_eq!(session.tool, ToolId::Ollama);
    assert_eq!(session.title.as_deref(), Some("What grows in shade?"));
    assert_eq!(session.last_prompt.as_deref(), Some("And in sun?"));
    assert_eq!(session.models, ["small:2b"]);
    assert_eq!(session.turns, 2);
    assert_eq!(session.project_path, None);
    assert_eq!(
        session.last_active_at.as_deref(),
        Some("2026-12-17T10:05:00.000Z")
    );
    let said = grace.said(&session);
    let kinds: Vec<EventKind> = said.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(
        kinds,
        [
            EventKind::InstructionLoad,
            EventKind::UserMessage,
            EventKind::AssistantMessage,
            EventKind::ToolResult,
            EventKind::UserMessage
        ]
    );
    // Each event names its line, and the line holds the whole message (R11).
    let detail = grace.fixture.store.session_detail(session.id, None, 10);
    let line = detail.unwrap().unwrap().events[1].line_no;
    let file = PathBuf::from(&session.source_file);
    assert!(file.starts_with(&grace.home), "{file:?}");
    let lines = evidence::lines_at(&file, &[line].into()).unwrap();
    let entry = serde_json::from_str(&lines[&line]).unwrap();
    assert_eq!(evidence::user_text(&entry), "What grows\nin shade?");

    let requests = ollama_chats::requests(&grace.fixture.store, session.id).unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].size.low, 3000);
    assert_eq!(requests[0].window.unwrap().tokens, 2048);
    assert_eq!(requests[0].fit, Fit::TooLong);
}

#[test]
fn requests_that_go_on_with_a_chat_are_one_session() {
    let grace = grace();
    let keep = |minute, messages: &[&str]| grace.keeper.request(seen(minute, messages));
    keep(
        1,
        &["system: It's 10:01.", "user: a", "assistant: b", "user: c"],
    );
    // The next question, after the app changed its system message.
    keep(
        2,
        &[
            "system: It's 10:02.",
            "user: a",
            "assistant: b",
            "user: c",
            "assistant: d",
            "user: e",
        ],
    );
    // The same again, and the last question in other words.
    keep(
        3,
        &[
            "user: a",
            "assistant: b",
            "user: c",
            "assistant: d",
            "user: e",
        ],
    );
    keep(
        4,
        &[
            "user: a",
            "assistant: b",
            "user: c",
            "assistant: d",
            "user: E!",
        ],
    );
    // The app left out the oldest messages to make room.
    keep(
        5,
        &[
            "user: c",
            "assistant: d",
            "user: E!",
            "assistant: f",
            "user: g",
        ],
    );
    let session = grace.only();
    let words: Vec<String> = grace.said(&session).into_iter().map(|one| one.1).collect();
    assert_eq!(words, ["a", "b", "c", "d", "E!", "f", "g"]);
    assert_eq!(
        session.started_at.as_deref(),
        Some("2026-12-17T10:01:00.000Z")
    );
    let requests = ollama_chats::requests(&grace.fixture.store, session.id).unwrap();
    assert_eq!(requests.len(), 5);

    // Another chat, though it starts the same way.
    keep(6, &["user: a", "assistant: other", "user: c"]);
    assert_eq!(grace.sessions().len(), 2);
    // Grace remembers which is which after a restart.
    let again = keeper(&grace.home, &grace.told);
    again.request(seen(
        7,
        &[
            "user: a",
            "assistant: other",
            "user: c",
            "assistant: x",
            "user: y",
        ],
    ));
    assert_eq!(grace.sessions().len(), 2);
}

#[test]
fn single_prompts_to_a_model_share_a_session_a_day() {
    let grace = grace();
    for (minute, text) in [(1, "user: fn a("), (2, "user: fn b(")] {
        grace.keeper.request(Seen {
            path: "/api/generate".into(),
            ..seen(minute, &[text])
        });
    }
    let session = grace.only();
    assert_eq!(session.turns, 2);
    assert_eq!(session.title.as_deref(), Some("Single prompts to small:2b"));
    grace.keeper.request(Seen {
        path: "/api/generate".into(),
        at: "2026-12-18T10:00:00.000Z".into(),
        ..seen(1, &["user: fn c("])
    });
    assert_eq!(grace.sessions().len(), 2);
}

#[test]
fn a_cut_rule_is_told_once_a_chat() {
    let grace = grace();
    let keep = |minute, messages: &[&str], rules: &[RuleAtRisk]| {
        grace.keeper.request(Seen {
            rules_at_risk: rules.to_vec(),
            ..seen(minute, messages)
        });
        std::mem::take(&mut *grace.told.lock().unwrap())
    };
    // Not certain: nothing to tell.
    assert_eq!(keep(1, &["user: a"], &[risk("R1", false)]), []);
    let told = keep(
        2,
        &["user: a", "assistant: b", "user: c"],
        &[risk("R1", true)],
    );
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].title, "R1 doesn't reach small:2b");
    assert!(told[0].body.contains("2,048 tokens"), "{told:?}");
    // The same chat, with one more rule cut: only that one is new.
    let chat = [
        "user: a",
        "assistant: b",
        "user: c",
        "assistant: d",
        "user: e",
    ];
    let told = keep(3, &chat, &[risk("R1", true), risk("R2", true)]);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].title, "R2 doesn't reach small:2b");
    assert!(told[0].page.starts_with("/sessions/"), "{told:?}");
    assert_eq!(keep(4, &chat, &[risk("R1", true), risk("R2", true)]), []);
    // Another chat.
    assert_eq!(keep(5, &["user: z"], &[risk("R1", true)]).len(), 1);
}

#[test]
fn a_cloud_model_waits_until_the_person_answers() {
    let grace = grace();
    assert_eq!(grace.keeper.may_leave("big:cloud"), Leave::Ask);
    assert_eq!(grace.keeper.may_leave("big:cloud"), Leave::Ask);
    let told = std::mem::take(&mut *grace.told.lock().unwrap());
    assert_eq!(told.len(), 1, "asked once while it waits: {told:?}");
    assert!(told[0].title.contains("big:cloud"), "{told:?}");
    assert!(told[0].body.contains("leave this computer"), "{told:?}");
    assert_eq!(told[0].page, "/connections");
    assert_eq!(grace.keeper.waiting(), ["big:cloud"]);

    let answer = |model: &str, answer: Option<bool>| {
        ollama_chats::answer_about(&grace.home, model, answer).unwrap();
    };
    answer("Big:Cloud", Some(true));
    assert_eq!(grace.keeper.may_leave("big:cloud"), Leave::Yes);
    assert!(grace.keeper.waiting().is_empty());
    assert_eq!(grace.keeper.may_leave("other:cloud"), Leave::Ask);
    answer("big:cloud", Some(false));
    assert_eq!(grace.keeper.may_leave("big:cloud"), Leave::No);
    // Taken back: she asks again.
    answer("big:cloud", None);
    assert_eq!(grace.keeper.may_leave("big:cloud"), Leave::Ask);

    // Settings that can't be read are no yes.
    answer("big:cloud", Some(true));
    std::fs::write(Config::path(&grace.home), "[ollama_proxy").unwrap();
    assert_ne!(grace.keeper.may_leave("big:cloud"), Leave::Yes);
}

#[test]
fn a_chat_grace_keeps_herself_can_be_deleted_and_no_other() {
    let mut grace = grace();
    grace.keeper.request(seen(1, &["user: a"]));
    let session = grace.only();
    let file = PathBuf::from(&session.source_file);
    assert!(file.is_file());
    let store = &mut grace.fixture.store;
    assert!(saved_chats::delete(store, &grace.home, session.id).unwrap());
    assert!(!file.exists());
    assert!(!saved_chats::delete(store, &grace.home, session.id).unwrap());

    let folder = grace.fixture.project("Maple & Moss");
    let spec = common::Spec {
        id: "s1",
        started: "2026-12-17T08:49:00.000Z",
        ended: "2026-12-17T10:09:00.000Z",
        ..common::Spec::default()
    };
    let other = grace.fixture.session(&folder, spec);
    assert!(!saved_chats::delete(&mut grace.fixture.store, &grace.home, other).unwrap());
    assert_eq!(grace.sessions().len(), 1);
}

#[test]
fn nothing_secret_is_kept_even_if_the_proxy_let_it_through() {
    let grace = grace();
    let text = format!("user: my key is {SECRET}");
    grace.keeper.request(seen(1, &[&text]));
    let file = std::fs::read_to_string(grace.only().source_file).unwrap();
    assert!(!file.contains(SECRET));
}

#[test]
fn the_settings_are_off_at_first_and_keep_the_rest_of_the_file() {
    let grace = grace();
    let config = Config::load(&grace.home).unwrap();
    assert!(!config.ollama_proxy.on);
    std::fs::write(
        Config::path(&grace.home),
        "# mine\n[ollama_proxy]\non = true # yes\npages = [\"http://localhost:3000\"]\nnew = 1\n[ollama_proxy.cloud]\n\"big:cloud\" = true\n",
    )
    .unwrap();
    let mut config = Config::load(&grace.home).unwrap();
    assert!(config.ollama_proxy.on);
    assert_eq!(config.ollama_proxy.pages, ["http://localhost:3000"]);
    assert!(config.ollama_proxy.cloud["big:cloud"]);
    config.ollama_proxy.on = false;
    config.ollama_proxy.cloud.clear();
    config.save(&grace.home).unwrap();
    assert_eq!(Config::load(&grace.home).unwrap(), config);
    let text = std::fs::read_to_string(Config::path(&grace.home)).unwrap();
    for kept in ["# mine", "# yes", "new = 1"] {
        assert!(text.contains(kept), "{text}");
    }
    // A store opened by someone else sees nothing of it.
    Store::open(&grace.home.join("grace.db")).unwrap();
}
