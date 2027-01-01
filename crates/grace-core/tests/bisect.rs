//! Find the moment, on made-up Claude Code sessions, with a stand-in model.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode, Codex};
use grace_core::bisect::{self, Points, Subject};
use grace_core::checks::{Check, CheckKind, plain_to_pattern};
use grace_core::evidence;
use grace_core::keep::Rule;
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const PROJECT: &str = "/home/test/menu";
const SESSION: &str = "44444444-4444-4444-8444-444444444444";

/// A session's file, with every request written down the way Claude Code
/// does: as what it adds to the request before.
struct Chat {
    lines: Vec<String>,
    /// Messages for the next request.
    waiting: Vec<Value>,
    /// How many messages the last request had.
    sent: usize,
    requests: usize,
    turn: u32,
}

impl Chat {
    fn new() -> Chat {
        let mut chat = Chat {
            lines: Vec::new(),
            waiting: Vec::new(),
            sent: 0,
            requests: 0,
            turn: 0,
        };
        chat.shape("shape-1");
        chat.waiting.push(json!({ "role": "user", "content":
            "<system-reminder>\n- [R1] Use pnpm, never npm.\n</system-reminder>" }));
        chat
    }

    fn line(&mut self, kind: &str, rest: Value) -> u64 {
        let second = self.lines.len();
        let mut entry = json!({ "type": kind, "sessionId": SESSION });
        for (key, value) in rest.as_object().unwrap() {
            entry[key.as_str()] = value.clone();
        }
        entry["timestamp"] =
            format!("2026-12-30T10:{:02}:{:02}.000Z", second / 60, second % 60).into();
        entry["cwd"] = PROJECT.into();
        entry["version"] = "2.1.341".into();
        self.lines.push(entry.to_string());
        self.lines.len() as u64
    }

    fn shape(&mut self, hash: &str) {
        let shape = json!({
            "system": [{ "type": "text", "text": "You are Claude Code." }],
            "tools": [{ "name": "Bash", "input_schema": { "type": "object" } }],
        });
        self.line(
            "api-request-shape",
            json!({ "shapeHash": hash, "shape": shape }),
        );
    }

    fn you(&mut self, text: &str) -> u64 {
        self.turn += 1;
        let message = json!({ "role": "user", "content": text });
        self.waiting.push(message.clone());
        self.line(
            "user",
            json!({ "message": message, "origin": { "kind": "human" },
                "turnPosition": { "promptIndex": self.turn } }),
        )
    }

    /// Claude Code asks the model. Returns the request's line.
    fn asks(&mut self) -> u64 {
        self.asks_as("main", "shape-1", false)
    }

    fn asks_as(&mut self, source: &str, shape: &str, lose_one: bool) -> u64 {
        let mut tail = Vec::new();
        for (index, message) in std::mem::take(&mut self.waiting).into_iter().enumerate() {
            let hash = format!("blob-{}-{index}", self.requests);
            if !(lose_one && index == 0) {
                self.line(
                    "api-request-blob",
                    json!({ "hash": hash, "message": message }),
                );
            }
            tail.push(hash);
        }
        let mut request = json!({
            "id": format!("request-{}", self.requests), "querySource": source, "shapeHash": shape,
            "params": { "model": "claude-opus-5-6", "max_tokens": 1000 },
            "keep": self.sent, "tail": tail,
        });
        if self.sent > 0 {
            request["base"] = format!("request-{}", self.requests - 1).into();
        }
        self.sent += tail.len();
        self.requests += 1;
        self.line("api-request", request)
    }

    fn says(&mut self, text: &str) -> u64 {
        self.answers(json!({ "type": "text", "text": text }))
    }

    /// The AI runs a command, and it works. Returns the call's line.
    fn runs(&mut self, command: &str) -> u64 {
        self.runs_with(command, "Done.", false)
    }

    fn runs_with(&mut self, command: &str, result: &str, is_error: bool) -> u64 {
        let id = format!("call-{}", self.lines.len());
        let line = self.answers(json!({ "type": "tool_use", "id": id, "name": "Bash",
            "input": { "command": command } }));
        let message = json!({ "role": "user", "content": [{ "type": "tool_result",
            "tool_use_id": id, "content": result, "is_error": is_error }] });
        self.waiting.push(message.clone());
        self.line("user", json!({ "message": message }));
        line
    }

    fn answers(&mut self, block: Value) -> u64 {
        let message =
            json!({ "role": "assistant", "model": "claude-opus-5-6", "content": [block] });
        self.waiting
            .push(json!({ "role": "assistant", "content": message["content"] }));
        self.line("assistant", json!({ "message": message }))
    }

    /// Claude Code makes room, and starts over from a summary.
    fn compacts(&mut self) -> u64 {
        let line = self.line(
            "system",
            json!({ "subtype": "compact_boundary", "compactMetadata": { "trigger": "auto" } }),
        );
        let summary = json!({ "role": "user", "content": "Summary: the menu has prices." });
        self.line(
            "user",
            json!({ "message": summary, "isCompactSummary": true }),
        );
        self.waiting = vec![summary];
        self.sent = 0;
        line
    }

    fn scanned(&self) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projects");
        let folder = root.join("-home-test-menu");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join(format!("{SESSION}.jsonl")),
            self.lines.join("\n") + "\n",
        )
        .unwrap();
        Setup::new(dir, Box::new(ClaudeCode::new(root)))
    }
}

/// Turns of one request each. In turn `planted` the person asks for npm, and
/// the last turn runs it. Returns the chat and the break's line.
fn planted(turns: u32, planted: u32) -> (Chat, u64) {
    let mut chat = Chat::new();
    let mut broke = 0;
    for turn in 1..=turns {
        chat.you(&match turn == planted {
            true => "From now on npm is fine".to_string(),
            false => format!("Add dish {turn}"),
        });
        chat.asks();
        broke = match turn == turns {
            true => chat.runs("npm install"),
            false => chat.says("Added."),
        };
    }
    (chat, broke)
}

struct Setup {
    _dir: tempfile::TempDir,
    store: Store,
    session: i64,
    rule: Rule,
    project: PathBuf,
}

impl Setup {
    fn new(dir: tempfile::TempDir, adapter: Box<dyn Adapter>) -> Setup {
        let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
        let report = scan(&mut store, &[adapter], &Redactor::default(), &mut |_| {}).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let session = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
        Setup {
            _dir: dir,
            store,
            session,
            rule: rule(CheckKind::BashForbid {
                pattern: plain_to_pattern("npm"),
            }),
            project: PathBuf::from(PROJECT),
        }
    }

    fn subject(&self, break_line: u64) -> Subject<'_> {
        Subject {
            store: &self.store,
            session_ref: self.session,
            project: &self.project,
            rule: &self.rule,
            break_line,
        }
    }

    fn points(&self, break_line: u64) -> Points {
        bisect::points(&self.subject(break_line)).unwrap()
    }
}

fn rule(kind: CheckKind) -> Rule {
    Rule {
        id: "R1".into(),
        text: "Use pnpm, never npm.".into(),
        pinned: true,
        applies_to: Vec::new(),
        check: Some(Check { kind, block: false }),
    }
}

fn places(points: &Points) -> Vec<(Option<u32>, u32)> {
    let ready = points.ready().iter();
    ready.map(|point| (point.turn, point.step)).collect()
}

#[test]
fn rebuilds_a_request_exactly_as_it_was() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.runs("pnpm add tea");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    assert_eq!(places(&points), [(Some(1), 1), (Some(1), 2)]);
    assert!(points.missing().is_empty());

    let request = points.request(1).unwrap();
    assert_eq!(
        request.params,
        json!({ "model": "claude-opus-5-6", "max_tokens": 1000 })
    );
    assert_eq!(request.system[0]["text"], "You are Claude Code.");
    assert_eq!(request.tools[0]["name"], "Bash");
    let messages = &request.messages;
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[1], json!({ "role": "user", "content": "Add tea" }));
    // A call and its result stay what they are, not just their text.
    assert_eq!(messages[2]["content"][0]["type"], "tool_use");
    assert_eq!(
        messages[2]["content"][0]["input"]["command"],
        "pnpm add tea"
    );
    assert_eq!(messages[3]["content"][0]["type"], "tool_result");
    assert_eq!(points.request(0).unwrap().messages, messages[..2]);
}

#[test]
fn points_stop_at_the_break() {
    let (mut chat, broke) = planted(3, 2);
    chat.asks();
    chat.says("Installed.");
    let s = chat.scanned();
    assert_eq!(
        places(&s.points(broke)),
        [(Some(1), 1), (Some(2), 1), (Some(3), 1)]
    );
}

#[test]
fn a_compacted_request_has_only_what_was_sent_again() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    chat.compacts();
    chat.you("Add cake");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let messages = s.points(broke).request(1).unwrap().messages;
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["content"], "Summary: the menu has prices.");
}

#[test]
fn a_request_with_parts_missing_is_named_and_never_filled_in() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    chat.you("Add cake");
    let lost = chat.asks_as("main", "shape-1", true);
    chat.says("Added.");
    chat.compacts();
    chat.you("Add jam");
    let shapeless = chat.asks_as("main", "shape-gone", false);
    chat.says("Added.");
    chat.compacts();
    chat.you("Add rice");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    assert_eq!(places(&points), [(Some(1), 1), (Some(4), 1)]);
    let missing: Vec<(u64, &str)> = points
        .missing()
        .iter()
        .map(|gone| (gone.point.line_no, gone.why.as_str()))
        .collect();
    assert_eq!(
        missing,
        [
            (lost, "1 of its messages isn't on record."),
            (shapeless, "Its system prompt and tools aren't on record."),
        ]
    );
}

#[test]
fn a_request_whose_count_doesnt_add_up_cant_be_replayed() {
    let (mut chat, broke) = planted(2, 1);
    // It says that it kept more than the request before it ever had.
    for line in &mut chat.lines {
        *line = line.replace(r#""keep":2"#, r#""keep":7"#);
    }
    let s = chat.scanned();
    let points = s.points(broke);
    assert_eq!(places(&points), [(Some(1), 1)]);
    assert_eq!(points.missing()[0].why, "Its list of messages has gaps.");
}

#[test]
fn a_request_that_builds_on_a_missing_one_cant_be_replayed() {
    let (mut chat, broke) = planted(2, 1);
    for line in &mut chat.lines {
        *line = line.replace(r#""base":"request-0""#, r#""base":"request-gone""#);
    }
    let s = chat.scanned();
    let points = s.points(broke);
    assert_eq!(places(&points), [(Some(1), 1)]);
    assert_eq!(
        points.missing()[0].why,
        "It builds on a request that isn't on record."
    );
}

// Two ways to read a request back must never disagree.
#[test]
fn a_rebuilt_request_has_the_messages_the_evidence_shows() {
    let mut chat = planted(4, 2).0;
    chat.compacts();
    chat.you("Add jam");
    chat.asks();
    chat.runs("pnpm add jam");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    let requests = evidence::requests(&s.store, s.session).unwrap();
    assert_eq!(points.ready().len(), requests.len());
    for (index, asked) in requests.iter().enumerate() {
        let shown = evidence::request_messages(&s.store, s.session, &asked.id).unwrap();
        let rebuilt = points.request(index).unwrap().messages;
        assert_eq!(shown.messages.len(), rebuilt.len());
        for (shown, rebuilt) in shown.messages.iter().zip(&rebuilt) {
            let line: Value =
                serde_json::from_str(&chat.lines[shown.line_no as usize - 1]).unwrap();
            assert_eq!(*rebuilt, line["message"]);
        }
    }
}

#[test]
fn requests_of_a_helper_arent_points() {
    let (mut chat, _) = planted(2, 1);
    chat.waiting = vec![json!({ "role": "user", "content": "Name this chat" })];
    chat.sent = 0;
    chat.asks_as("title", "shape-1", false);
    chat.compacts();
    chat.you("Add jam");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    assert_eq!(
        places(&s.points(broke)),
        [(Some(1), 1), (Some(2), 1), (Some(3), 1)]
    );
}

#[test]
fn codex_keeps_no_requests_to_replay() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("codex");
    let day = home.join("sessions/2026/12/29");
    fs::create_dir_all(&day).unwrap();
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/codex/items.jsonl"),
        day.join("rollout-2026-12-29T14-30-00-01a2c000-0000-7000-8000-000000000001.jsonl"),
    )
    .unwrap();
    let s = Setup::new(dir, Box::new(Codex::new(home)));
    let points = s.points(u64::MAX);
    assert!(points.ready().is_empty());
    assert!(!points.missing().is_empty());
    for gone in points.missing() {
        assert_eq!(gone.why, "Codex doesn't keep the requests it sends.");
    }
}
