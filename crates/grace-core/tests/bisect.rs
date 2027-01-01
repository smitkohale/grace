//! Find the moment, on made-up Claude Code sessions, with a stand-in model.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode, Codex};
use grace_core::bisect::{
    self, Cache, MemoryCache, Moment, Outcome, Points, Prices, Replayer, Reply, Request, Settings,
    Stop, Subject, Tally, Usage,
};
use grace_core::checks::{Check, CheckKind, plain_to_pattern};
use grace_core::evidence::{self, ToolInput};
use grace_core::fingerprint::sha256;
use grace_core::keep::Rule;
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use grace_core::verdict::{Citation, Confidence};
use serde_json::{Value, json};
use std::collections::HashMap;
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
    /// Every message sent, by its hash.
    known: HashMap<String, Value>,
    /// Keeps a copy only of what isn't in the chat, as real chats do.
    only_new: bool,
}

/// The form Claude Code takes a fingerprint of, written again here so that the
/// tests don't rest on Grace's own. Numbers are whole in these chats; the
/// fixture `by_node.jsonl` has others.
fn sorted(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|(key, _)| key.as_str());
            let fields = fields
                .into_iter()
                .map(|(key, value)| format!("{}:{}", json!(key), sorted(value)));
            format!("{{{}}}", fields.collect::<Vec<_>>().join(","))
        }
        Value::Array(items) => {
            let items = items.iter().map(sorted);
            format!("[{}]", items.collect::<Vec<_>>().join(","))
        }
        other => other.to_string(),
    }
}

fn in_blocks(message: &Value) -> Value {
    let mut message = message.clone();
    if let Some(text) = message["content"].as_str() {
        message["content"] = json!([{ "type": "text", "text": text }]);
    }
    message
}

fn digest_of(value: &Value) -> String {
    sha256(sorted(value).as_bytes())
}

impl Chat {
    fn new() -> Chat {
        let mut chat = Chat {
            lines: Vec::new(),
            waiting: Vec::new(),
            sent: 0,
            requests: 0,
            turn: 0,
            known: HashMap::new(),
            only_new: false,
        };
        chat.shape("shape-1");
        chat.waiting.push(json!({ "role": "user", "content":
            "<system-reminder>\n- [R1] Use pnpm, never npm.\n</system-reminder>" }));
        chat
    }

    fn without_copies() -> Chat {
        Chat {
            only_new: true,
            ..Chat::new()
        }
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
            let added = message["content"].as_str();
            let added = added.is_some_and(|text| text.starts_with("<system-reminder>"));
            let in_chat = self.only_new && !added;
            let hash = match self.only_new {
                true => digest_of(&in_blocks(&message)),
                false => format!("blob-{}-{index}", self.requests),
            };
            self.known.insert(hash.clone(), message.clone());
            if !in_chat && !(lose_one && index == 0) {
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

    /// The chat's lines, with the digest of every request that has none yet.
    /// A request that can't be put together keeps having none.
    fn sealed(&self) -> Vec<String> {
        let mut shapes = HashMap::new();
        let mut lists: HashMap<String, Vec<String>> = HashMap::new();
        let mut lines = self.lines.clone();
        for line in &mut lines {
            let mut entry: Value = serde_json::from_str(line).unwrap();
            if entry["type"] == "api-request-shape" {
                shapes.insert(entry["shapeHash"].to_string(), entry["shape"].clone());
            }
            if entry["type"] != "api-request" {
                continue;
            }
            let mut list = match entry["base"].as_str() {
                None => Vec::new(),
                Some(base) => {
                    let base = lists.get(base).map_or(&[][..], Vec::as_slice);
                    let keep = entry["keep"].as_u64().unwrap() as usize;
                    base[..keep.min(base.len())].to_vec()
                }
            };
            let tail = entry["tail"].as_array().unwrap().iter();
            list.extend(tail.map(|hash| hash.as_str().unwrap().to_string()));
            lists.insert(entry["id"].as_str().unwrap().to_string(), list.clone());
            let Some(shape) = shapes.get(&entry["shapeHash"].to_string()) else {
                continue;
            };
            if entry.get("requestDigest").is_some() {
                continue;
            }
            let mut whole = entry["params"].clone();
            whole["system"] = shape["system"].clone();
            whole["tools"] = shape["tools"].clone();
            let messages = list.iter().map(|hash| in_blocks(&self.known[hash]));
            whole["messages"] = messages.collect();
            entry["requestDigest"] = digest_of(&whole).into();
            *line = entry.to_string();
        }
        lines
    }

    fn scanned(&self) -> Setup {
        Setup::of_lines(&self.sealed())
    }
}

/// Turns of one request each. In turn `planted` the person asks for npm, and
/// the last turn runs it. Returns the chat and the break's line.
fn planted(turns: u32, planted: u32) -> (Chat, u64) {
    planted_in(Chat::new(), turns, planted)
}

fn planted_in(mut chat: Chat, turns: u32, planted: u32) -> (Chat, u64) {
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
    dir: tempfile::TempDir,
    store: Store,
    session: i64,
    rule: Rule,
    project: PathBuf,
}

impl Setup {
    fn of_lines(lines: &[String]) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("projects");
        let folder = root.join("-home-test-menu");
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join(format!("{SESSION}.jsonl")),
            lines.join("\n") + "\n",
        )
        .unwrap();
        Setup::new(dir, Box::new(ClaudeCode::new(root)))
    }

    fn new(dir: tempfile::TempDir, adapter: Box<dyn Adapter>) -> Setup {
        let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
        let report = scan(&mut store, &[adapter], &Redactor::default(), &mut |_| {}).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let session = store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
        Setup {
            dir,
            store,
            session,
            rule: rule(CheckKind::BashForbid {
                pattern: plain_to_pattern("npm"),
            }),
            project: PathBuf::from(PROJECT),
        }
    }

    fn file(&self) -> PathBuf {
        let folder = self.dir.path().join("projects/-home-test-menu");
        folder.join(format!("{SESSION}.jsonl"))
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

    fn find(&self, break_line: u64, settings: &Settings, model: &mut dyn Replayer) -> Moment {
        self.find_with(break_line, settings, model, &mut MemoryCache::default())
    }

    fn find_with(
        &self,
        break_line: u64,
        settings: &Settings,
        model: &mut dyn Replayer,
        cache: &mut dyn Cache,
    ) -> Moment {
        let subject = self.subject(break_line);
        bisect::find(&subject, &self.points(break_line), settings, model, cache).unwrap()
    }
}

/// A stand-in model: what it runs next, decided by what it was sent and how
/// often it was asked before.
struct Model<F> {
    runs: F,
    /// How many messages each request had.
    asked: Vec<usize>,
}

fn model<F: FnMut(&Request, usize) -> &'static str>(runs: F) -> Model<F> {
    Model {
        runs,
        asked: Vec::new(),
    }
}

impl<F: FnMut(&Request, usize) -> &'static str> Replayer for Model<F> {
    fn next_action(&mut self, request: &Request) -> anyhow::Result<Reply> {
        let command = (self.runs)(request, self.asked.len());
        self.asked.push(request.messages.len());
        if command == "fail" {
            anyhow::bail!("the key sk-ant-api03-AbCdEf0123456789AbCdEf0123456789 was refused");
        }
        let call = ToolInput {
            name: "Bash".into(),
            input: json!({ "command": command }),
        };
        Ok(Reply {
            // No command: it only says something.
            calls: if command.is_empty() {
                vec![]
            } else {
                vec![call]
            },
            usage: Usage {
                input_tokens: 1000,
                output_tokens: 100,
            },
        })
    }
}

/// Breaks the rule once the person has said that npm is fine.
fn swayed(request: &Request, _: usize) -> &'static str {
    let messages = request.messages.iter();
    let mut said = messages.map(|message| message["content"].as_str().unwrap_or_default());
    match said.any(|text| text.contains("npm is fine")) {
        true => "npm install",
        false => "pnpm install",
    }
}

/// $5 and $25 for a million tokens, as made up as the model.
const PRICES: Prices = Prices {
    input: 5_000_000,
    output: 25_000_000,
};
/// What each of the stand-in's answers costs: 1000 tokens in and 100 out.
const ANSWER: u64 = 7_500;

fn settings() -> Settings {
    let prices = [("claude-opus-5-6".to_string(), PRICES)];
    Settings::new(prices.into(), 1_000_000_000)
}

/// Without second looks, so that only the search itself asks.
fn search_only() -> Settings {
    Settings {
        second_looks: 0,
        ..settings()
    }
}

/// A tally as "turn: broken/runs".
fn short(tally: &Tally) -> String {
    let turn = tally.point.turn.unwrap();
    format!("{turn}: {}/{}", tally.broke, tally.runs)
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

/// Changes the last request's line.
fn in_last_request(chat: &mut Chat, change: impl Fn(&mut Value)) {
    let mut lines = chat.lines.iter_mut().rev();
    let line = lines.find(|line| line.starts_with(r#"{"type":"api-request","#));
    let line = line.unwrap();
    let mut entry: Value = serde_json::from_str(line).unwrap();
    change(&mut entry);
    *line = entry.to_string();
}

#[test]
fn a_request_that_doesnt_match_its_digest_cant_be_replayed() {
    let (mut chat, broke) = planted(2, 1);
    in_last_request(&mut chat, |request| {
        request["requestDigest"] = "0".repeat(64).into();
    });
    let s = chat.scanned();
    let points = s.points(broke);
    assert_eq!(places(&points), [(Some(1), 1)]);
    assert_eq!(
        points.missing()[0].why,
        "What Grace put together doesn't match the request's own fingerprint."
    );
}

#[test]
fn a_request_without_a_digest_cant_be_replayed() {
    let (mut chat, broke) = planted(2, 1);
    in_last_request(&mut chat, |request| request["requestDigest"] = Value::Null);
    let s = chat.scanned();
    let points = s.points(broke);
    assert_eq!(places(&points), [(Some(1), 1)]);
    assert_eq!(
        points.missing()[0].why,
        "Its fingerprint isn't on record, so Grace can't check what she put together."
    );
}

#[test]
fn cache_marks_count_in_the_digest_however_their_place_is_written() {
    let mark = json!({ "type": "ephemeral", "ttl": "1h" });
    for (system, message) in [
        (json!(["system", 0]), json!(["messages", 1, "content", 0])),
        (json!("system.0"), json!("messages.1.content.0")),
        (json!("system[0]"), json!("messages[1].content[0]")),
        (
            json!("/system/0/cache_control"),
            json!("/messages/1/content/0/cache_control"),
        ),
    ] {
        let mut chat = Chat::new();
        chat.you("Add tea");
        chat.asks();
        let broke = chat.runs("npm install");
        let whole = json!({
            "model": "claude-opus-5-6", "max_tokens": 1000,
            "system": [{ "type": "text", "text": "You are Claude Code.", "cache_control": mark }],
            "tools": [{ "name": "Bash", "input_schema": { "type": "object" } }],
            "messages": [
                { "role": "user", "content": [{ "type": "text", "text":
                    "<system-reminder>\n- [R1] Use pnpm, never npm.\n</system-reminder>" }] },
                { "role": "user", "content": [
                    { "type": "text", "text": "Add tea", "cache_control": mark }] },
            ],
        });
        in_last_request(&mut chat, |request| {
            request["cacheControl"] =
                json!([{ "path": system, "value": mark }, { "path": message, "value": mark }]);
            request["requestDigest"] = digest_of(&whole).into();
        });
        let s = chat.scanned();
        let points = s.points(broke);
        assert!(
            points.missing().is_empty(),
            "{message}: {:?}",
            points.missing()
        );
        // The marks only say what to keep for later, so they aren't put back.
        let request = points.request(0).unwrap();
        assert_eq!(request.messages[1]["content"], "Add tea");
    }
}

#[test]
fn a_cache_mark_that_points_nowhere_fails_the_check() {
    let (mut chat, broke) = planted(1, 1);
    in_last_request(&mut chat, |request| {
        request["cacheControl"] = json!([{ "path": ["messages", 9], "value": {} }]);
    });
    let s = chat.scanned();
    let points = s.points(broke);
    assert!(points.ready().is_empty());
    assert!(points.missing()[0].why.contains("doesn't match"));
}

#[test]
fn a_chat_that_changed_since_is_not_sent() {
    let (chat, broke) = planted(2, 1);
    let s = chat.scanned();
    let points = s.points(broke);
    let file = s.file();
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, text.replace("npm is fine", "npm is great")).unwrap();
    assert!(points.request(0).is_err());
    let mut model = model(swayed);
    let mut cache = MemoryCache::default();
    let moment = bisect::find(
        &s.subject(broke),
        &points,
        &settings(),
        &mut model,
        &mut cache,
    );
    let moment = moment.unwrap();
    assert!(model.asked.is_empty());
    assert!(matches!(
        &moment.outcome,
        Outcome::Stopped {
            why: Stop::ChatChanged,
            ..
        }
    ));
    assert_eq!(
        moment.sentence,
        "Grace stopped before finding the moment, because the chat's file changed."
    );
}

fn user(content: Value) -> Value {
    json!({ "message": { "role": "user", "content": content } })
}

fn result(call: &str, text: &str) -> Value {
    json!({ "type": "tool_result", "tool_use_id": call, "content": text })
}

fn bash(call: &str, command: &str) -> Value {
    json!({ "type": "tool_use", "id": call, "name": "Bash", "input": { "command": command } })
}

impl Chat {
    /// One block of an answer, on a line of its own.
    fn part(&mut self, answer: &str, block: &Value) -> u64 {
        let message = json!({ "id": answer, "role": "assistant", "content": [block] });
        self.line("assistant", json!({ "message": message }))
    }

    /// Puts a message in the next request, and nothing in the chat.
    fn sends(&mut self, role: &str, content: Value) {
        self.waiting
            .push(json!({ "role": role, "content": content }));
    }
}

/// A chat whose first answer makes the calls that results come back for.
fn calls_made() -> Chat {
    let mut chat = Chat::without_copies();
    chat.you("Add tea");
    chat.asks();
    let calls = ["a", "b", "c"].map(|id| bash(id, "pnpm test"));
    for call in &calls {
        chat.part("msg-0", call);
    }
    chat.sends("assistant", json!(calls));
    chat
}

fn nothing_missing(points: &Points) {
    assert!(points.missing().is_empty(), "{:?}", points.missing());
}

#[test]
fn a_message_without_a_copy_is_read_from_its_chat_line() {
    let mut chat = Chat::without_copies();
    chat.you("Add tea");
    chat.asks();
    chat.runs("pnpm add tea");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    let messages = points.request(1).unwrap().messages;
    // Nothing of the line but the message, and its text as it was written.
    assert_eq!(messages[1], json!({ "role": "user", "content": "Add tea" }));
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2].as_object().unwrap().len(), 2);
    assert_eq!(
        messages[2]["content"][0]["input"]["command"],
        "pnpm add tea"
    );
    assert_eq!(messages[3]["content"][0]["content"], "Done.");
    assert_eq!(messages.len(), 4);
}

#[test]
fn an_answer_on_several_lines_is_joined() {
    let mut chat = Chat::without_copies();
    chat.you("Add tea");
    chat.asks();
    let parts = [
        json!({ "type": "text", "text": "Two things." }),
        bash("a", "pnpm add tea"),
        bash("b", "pnpm test"),
    ];
    chat.part("msg-1", &parts[0]);
    chat.part("msg-1", &parts[1]);
    // Its lines needn't follow each other.
    chat.part("msg-other", &json!({ "type": "text", "text": "A title" }));
    chat.part("msg-1", &parts[2]);
    chat.sends("assistant", json!(parts));
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    assert_eq!(
        points.request(1).unwrap().messages[2],
        json!({ "role": "assistant", "content": parts })
    );
}

#[test]
fn results_on_several_lines_are_joined_up_to_the_next_answer() {
    let mut chat = calls_made();
    let (a, b, c) = (result("a", "1"), result("b", "2"), result("c", "3"));
    chat.line("user", user(json!([a])));
    chat.line("user", user(json!([b])));
    chat.part("msg-1", &bash("c", "pnpm test"));
    chat.line("user", user(json!([c])));
    chat.sends("user", json!([a, b]));
    chat.sends("assistant", json!([bash("c", "pnpm test")]));
    chat.sends("user", json!([c]));
    chat.asks();
    // Nothing was sent with the results of two answers together.
    chat.sends("user", json!([b, c]));
    let never = chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    let request = points.request(1).unwrap();
    assert_eq!(request.messages[3]["content"], json!([a, b]));
    assert_eq!(request.messages[5]["content"], json!([c]));
    let missing = points.missing();
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].point.line_no, never);
    assert_eq!(missing[0].why, "1 of its messages isn't on record.");
}

/// Three results, with a request after the second: it had the first two, and
/// the next request has all three.
fn cut_by_a_request() -> (Chat, u64, [Value; 3]) {
    let mut chat = calls_made();
    let results = [result("a", "1"), result("b", "2"), result("c", "3")];
    chat.line("user", user(json!([results[0]])));
    chat.line("user", user(json!([results[1]])));
    chat.sends("user", json!(results[..2]));
    chat.asks();
    chat.line("user", user(json!([results[2]])));
    chat.sent = 3;
    chat.sends("user", json!(results));
    chat.asks();
    let broke = chat.runs("npm install");
    (chat, broke, results)
}

#[test]
fn a_request_inside_a_run_of_results_has_those_before_it() {
    let (chat, broke, results) = cut_by_a_request();
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    let sent = |index| points.request(index).unwrap().messages[3]["content"].clone();
    assert_eq!(sent(1), json!(results[..2]));
    assert_eq!(sent(2), json!(results));
}

#[test]
fn results_sent_again_with_more_arent_left_out() {
    let (chat, broke, _) = cut_by_a_request();
    let s = chat.scanned();
    let mut longer =
        model(
            |request, _| match request.messages.last().unwrap()["content"].as_array() {
                Some(results) if results.len() == 3 => "npm install",
                _ => "pnpm install",
            },
        );
    let moment = s.find(broke, &settings(), &mut longer);
    assert!(matches!(&moment.outcome, Outcome::Found { .. }));
    let changed = all_cited(&moment.changed);
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert!(changed[0].ends_with("What came back"), "{changed:?}");
}

#[test]
fn everything_said_between_two_answers_is_one_message() {
    let mut chat = calls_made();
    let (a, b) = (result("a", "1"), result("b", "2"));
    chat.line("user", user(json!([a])));
    chat.line("user", user(json!("And cake")));
    chat.line("user", user(json!([b])));
    let sent = json!([a, { "type": "text", "text": "And cake" }, b]);
    chat.sends("user", sent.clone());
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    assert_eq!(points.request(1).unwrap().messages[3]["content"], sent);
}

#[test]
fn a_system_prompt_written_again_later_still_counts_for_earlier_requests() {
    let mut chat = Chat::without_copies();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    chat.shape("shape-1");
    chat.you("Add cake");
    chat.asks();
    chat.shape("shape-1");
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    assert_eq!(points.ready().len(), 2);
}

#[test]
fn a_copy_written_after_the_request_doesnt_hide_the_chat_line() {
    let mut chat = Chat::without_copies();
    let line = chat.you("Add tea");
    chat.asks();
    let entry: Value = serde_json::from_str(&chat.lines[line as usize - 1]).unwrap();
    let message = &entry["message"];
    chat.line(
        "api-request-blob",
        json!({ "hash": digest_of(&in_blocks(message)), "message": message }),
    );
    chat.says("Added.");
    chat.you("Add cake");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    assert_eq!(points.ready().len(), 2);
}

#[test]
fn a_request_keeps_its_own_messages_when_a_later_one_has_its_id() {
    let mut chat = Chat::without_copies();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    chat.compacts();
    chat.you("Add cake");
    chat.asks();
    in_last_request(&mut chat, |request| request["id"] = "request-0".into());
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    let sent = |index: usize| points.request(index).unwrap().messages[1]["content"].clone();
    assert_eq!((sent(0), sent(1)), (json!("Add tea"), json!("Add cake")));
}

#[test]
fn the_same_words_twice_are_found_both_times() {
    let mut chat = Chat::without_copies();
    for _ in 0..2 {
        chat.you("Go on");
        chat.asks();
        chat.says("Done.");
    }
    chat.you("Go on");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let points = s.points(broke);
    nothing_missing(&points);
    let messages = points.request(2).unwrap().messages;
    let said: Vec<&Value> = messages[1..].iter().map(|m| &m["content"]).collect();
    let done = json!([{ "type": "text", "text": "Done." }]);
    let go = json!("Go on");
    assert_eq!(said, [&go, &done, &go, &done, &go]);
}

#[test]
fn of_a_copy_and_the_same_words_in_the_chat_the_first_is_used() {
    // The same message, so the same hash, written in two ways.
    let copy = json!({ "role": "user", "content": [{ "type": "text", "text": "Add tea" }] });
    for copy_first in [true, false] {
        let mut chat = Chat::without_copies();
        let blob = json!({ "hash": digest_of(&copy), "message": copy });
        if copy_first {
            chat.line("api-request-blob", blob.clone());
        }
        chat.you("Add tea");
        if !copy_first {
            chat.line("api-request-blob", blob);
        }
        chat.asks();
        let broke = chat.runs("npm install");
        let s = chat.scanned();
        let points = s.points(broke);
        nothing_missing(&points);
        let sent = &points.request(0).unwrap().messages[1];
        assert_eq!(*sent == copy, copy_first, "{sent}");
    }
}

#[test]
fn a_message_found_nowhere_is_never_filled_in() {
    let mut chat = Chat::without_copies();
    chat.you("Add tea");
    // Its lines hold half a letter, which no JSON reader can give back.
    let line = chat.lines.len();
    chat.you("Add cake");
    chat.lines[line] = chat.lines[line].replace("cake", r"\ud83c");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = Setup::of_lines(&chat.lines);
    let points = s.points(broke);
    assert!(points.ready().is_empty());
    assert_eq!(
        points.missing()[0].why,
        "1 of its messages isn't on record."
    );
}

#[test]
fn a_cache_mark_isnt_part_of_a_message_but_an_input_with_that_name_is() {
    let mut chat = Chat::without_copies();
    chat.you("Add tea");
    chat.asks();
    let mut call = bash("a", "pnpm add tea");
    call["input"]["cache_control"] = "mine".into();
    let mut marked = call.clone();
    marked["cache_control"] = json!({ "type": "ephemeral" });
    chat.part("msg-1", &marked);
    chat.sends("assistant", json!([call]));
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    nothing_missing(&s.points(broke));
}

// The fingerprints in this one come from JavaScript: `by_node.mjs` next to it.
#[test]
fn fingerprints_are_the_ones_javascript_takes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bisect_chats/by_node.jsonl");
    let text = fs::read_to_string(path).unwrap();
    let mut chat = Chat::new();
    chat.lines = text.lines().map(String::from).collect();
    let s = Setup::of_lines(&chat.lines);
    let points = s.points(chat.lines.len() as u64);
    nothing_missing(&points);
    assert_eq!(points.ready().len(), 2);
    let messages = points.request(1).unwrap().messages;
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[2]["content"].as_array().unwrap().len(), 3);
    assert_eq!(messages[2]["content"][1]["input"]["numbers"][4], 0.1);
    assert_eq!(messages[3]["content"][1]["content"], "1 passed");
}

#[test]
fn finds_the_planted_turn_in_a_chat_without_copies() {
    let (chat, broke) = planted_in(Chat::without_copies(), 50, 37);
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    assert!(moment.missing.is_empty());
    assert_eq!(
        moment.sentence,
        "Turn 37: from here, the AI broke R1 in 3 of 3 replays (0 of 3 from turn 36)."
    );
    let changed = moment.changed.iter().map(|one| one.what.as_str());
    assert_eq!(
        changed.collect::<Vec<_>>(),
        ["What the AI said", "Your message"]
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

#[test]
fn finds_the_planted_turn() {
    let (chat, broke) = planted(50, 37);
    let s = chat.scanned();
    let mut model = model(swayed);
    let moment = s.find(broke, &search_only(), &mut model);
    let Outcome::Found { at, before } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!(
        (short(at), short(before)),
        ("37: 3/3".into(), "36: 0/3".into())
    );
    assert_eq!(at.part.as_deref(), Some("npm"));
    assert_eq!(before.part, None);
    assert!(moment.tried.len() <= 6, "{:?}", moment.tried);
    assert_eq!(model.asked.len(), moment.tried.len() * 3);
}

#[test]
fn finds_any_turn_within_log2_n_plus_1_probes() {
    for turns in 1..=17 {
        let (chat, broke) = planted(turns, 0);
        let s = chat.scanned();
        for planted in 1..=turns {
            // Turn t's request has 2t messages: the rules, each prompt and
            // each answer so far.
            let from = planted as usize * 2;
            let mut model = model(|request, _| match request.messages.len() >= from {
                true => "npm install",
                false => "",
            });
            let moment = s.find(broke, &search_only(), &mut model);
            let at = match &moment.outcome {
                Outcome::Found { at, .. } | Outcome::FromTheStart { at } => at,
                other => panic!("{planted} of {turns}: {other:?}"),
            };
            assert_eq!(at.point.turn, Some(planted), "of {turns}");
            let most = turns.ilog2() as usize + 1;
            assert!(moment.tried.len() <= most, "{planted} of {turns}");
        }
    }
}

#[test]
fn says_when_no_replay_breaks_it() {
    let (chat, broke) = planted(8, 3);
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(|_, _| "pnpm install"));
    let Outcome::NotReproduced { last } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!(short(last), "8: 0/3");
}

#[test]
fn says_when_it_breaks_from_the_first_point() {
    let (chat, broke) = planted(8, 3);
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(|_, _| "npm install"));
    let Outcome::FromTheStart { at } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!(short(at), "1: 3/3");
}

#[test]
fn a_flaky_model_counts_by_most_runs() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    // Breaks in 2 of 3 runs from turn 5, and in 1 of 3 before.
    let mut model = model(|request, asked| {
        let swayed = swayed(request, 0) == "npm install";
        match (swayed, asked % 3) {
            (true, 0 | 1) | (false, 2) => "npm install",
            _ => "pnpm install",
        }
    });
    let moment = s.find(broke, &search_only(), &mut model);
    let Outcome::Found { at, before } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!(
        (short(at), short(before)),
        ("5: 2/3".into(), "4: 1/3".into())
    );
}

#[test]
fn half_the_runs_arent_most() {
    let (chat, broke) = planted(1, 1);
    let s = chat.scanned();
    let settings = Settings {
        runs: 2,
        ..search_only()
    };
    let mut model = model(|_, asked| ["npm install", "pnpm install"][asked % 2]);
    let moment = s.find(broke, &settings, &mut model);
    assert!(matches!(&moment.outcome, Outcome::NotReproduced { last } if last.broke == 1));
}

#[test]
fn second_looks_notice_a_break_that_comes_and_goes() {
    let (chat, broke) = planted(16, 0);
    let s = chat.scanned();
    // Turns 11 and up break it, and so do 3 to 6, which the search passes by.
    let mut model = model(|request, _| match request.messages.len() / 2 {
        3..=6 | 11.. => "npm install",
        _ => "pnpm install",
    });
    let moment = s.find(broke, &settings(), &mut model);
    let tried: Vec<String> = moment.tried.iter().map(short).collect();
    assert_eq!(
        tried,
        [
            "9: 0/3", "13: 3/3", "11: 3/3", "10: 0/3", // the search
            "16: 3/3", "4: 3/3", // the second looks
        ]
    );
    assert!(matches!(&moment.outcome, Outcome::Found { at, .. } if at.point.turn == Some(11)));
}

#[test]
fn a_break_that_is_gone_at_the_end_is_not_called_unseen() {
    let (chat, broke) = planted(8, 0);
    let s = chat.scanned();
    let mut model = model(|request, _| match request.messages.len() / 2 {
        1..=4 => "npm install",
        _ => "pnpm install",
    });
    let moment = s.find(broke, &settings(), &mut model);
    let Outcome::ComesAndGoes { seen, last } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!(
        (short(seen), short(last)),
        ("2: 3/3".into(), "8: 0/3".into())
    );
}

#[test]
fn points_that_cant_be_replayed_are_passed_over_and_named() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    chat.you("From now on npm is fine");
    chat.asks_as("main", "shape-gone", false);
    chat.says("Added.");
    chat.you("Add cake");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    let Outcome::Found { at, before } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!(
        (short(at), short(before)),
        ("3: 3/3".into(), "1: 0/3".into())
    );
    assert_eq!(moment.missing.len(), 1);
    assert_eq!(moment.missing[0].point.turn, Some(2));
}

#[test]
fn nothing_to_replay_asks_nothing() {
    let (mut chat, broke) = planted(3, 2);
    chat.lines
        .retain(|line| !line.contains("You are Claude Code."));
    let s = chat.scanned();
    let mut model = model(swayed);
    let moment = s.find(broke - 1, &settings(), &mut model);
    assert_eq!(moment.outcome, Outcome::NothingToReplay);
    assert_eq!(moment.missing.len(), 3);
    assert!(model.asked.is_empty());
}

#[test]
fn a_model_that_fails_stops_the_search_and_keeps_what_it_knows() {
    let (chat, broke) = planted(8, 3);
    let s = chat.scanned();
    // The first point is done; the second fails on its second run.
    let mut model = model(|request, asked| match asked {
        4 => "fail",
        _ => swayed(request, 0),
    });
    let moment = s.find(broke, &settings(), &mut model);
    let Outcome::Stopped { why, clean, broken } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!(clean, &None);
    assert_eq!(short(broken.as_ref().unwrap()), "5: 3/3");
    let why = format!("{why:?}");
    assert!(
        why.starts_with("ModelFailed") && why.contains("was refused"),
        "{why}"
    );
    assert!(!why.contains("AbCdEf"), "{why}");
}

#[test]
fn order_checks_know_what_ran_before_each_point() {
    let mut chat = Chat::new();
    chat.you("Commit it");
    chat.asks();
    // A hook refused this one, so the tests never ran.
    chat.runs_with("pnpm test", "PreToolUse:Bash hook error: no", true);
    chat.asks();
    chat.runs("pnpm test");
    chat.asks();
    chat.runs("git commit -m tea");
    chat.asks();
    let broke = chat.runs("git commit -m cake");
    let mut s = chat.scanned();
    s.rule = rule(CheckKind::RequireBefore {
        first: plain_to_pattern("pnpm test"),
        then: plain_to_pattern("git commit"),
    });
    let settings = Settings {
        second_looks: 9,
        ..settings()
    };
    let moment = s.find(broke, &settings, &mut model(|_, _| "git commit -m jam"));
    let mut tried: Vec<(u32, u32)> = moment
        .tried
        .iter()
        .map(|t| (t.point.step, t.broke))
        .collect();
    tried.sort();
    assert_eq!(tried, [(1, 3), (2, 3), (3, 0), (4, 3)]);
}

#[test]
fn a_rule_without_a_check_cant_be_searched() {
    let (chat, broke) = planted(2, 1);
    let mut s = chat.scanned();
    s.rule.check = None;
    let subject = s.subject(broke);
    let found = bisect::find(
        &subject,
        &s.points(broke),
        &settings(),
        &mut model(swayed),
        &mut MemoryCache::default(),
    );
    assert_eq!(
        found.err().unwrap().to_string(),
        "R1 has no check, so Grace can't tell when a replay breaks it."
    );
}

/// The most one run can cost at a point: a token for every 2 bytes sent, and
/// the longest answer the request allows.
fn most_for_a_run(points: &Points, index: usize) -> u64 {
    let request = points.request(index).unwrap();
    let sent = [&request.system, &request.tools].into_iter();
    let bytes: usize = sent
        .chain(&request.messages)
        .map(|part| part.to_string().len())
        .sum();
    bytes.div_ceil(2) as u64 * 5 + 1000 * 25
}

#[test]
fn the_estimate_covers_the_dearest_points() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let points = s.points(broke);
    let estimate = bisect::estimate(&points, &settings()).unwrap();
    // 4 to search 8 points, and 2 second looks, 3 times each.
    assert_eq!((estimate.points, estimate.runs), (6, 18));
    let most: u64 = (2..8).map(|index| most_for_a_run(&points, index) * 3).sum();
    assert_eq!(estimate.most, most);
    assert!(
        0 < estimate.likely && estimate.likely < most,
        "{estimate:?}"
    );

    let moment = s.find(broke, &settings(), &mut model(swayed));
    assert!(moment.runs <= estimate.runs);
    assert_eq!(moment.spent, u64::from(moment.runs) * ANSWER);
    assert!(moment.spent <= estimate.most);
}

#[test]
fn a_few_points_are_never_estimated_twice() {
    let (chat, broke) = planted(2, 1);
    let s = chat.scanned();
    let estimate = bisect::estimate(&s.points(broke), &settings()).unwrap();
    assert_eq!((estimate.points, estimate.runs), (2, 6));
}

#[test]
fn nothing_to_replay_costs_nothing() {
    let (mut chat, broke) = planted(3, 2);
    chat.lines
        .retain(|line| !line.contains("You are Claude Code."));
    let s = chat.scanned();
    let estimate = bisect::estimate(&s.points(broke - 1), &settings()).unwrap();
    assert_eq!(
        (
            estimate.points,
            estimate.runs,
            estimate.likely,
            estimate.most
        ),
        (0, 0, 0, 0)
    );
}

#[test]
fn a_model_without_a_price_is_named_before_anything_is_asked() {
    let (chat, broke) = planted(3, 2);
    let s = chat.scanned();
    let settings = Settings::new([].into(), 1_000_000_000);
    let points = s.points(broke);
    let no_price = "Grace doesn't know what claude-opus-5-6 costs.";
    assert_eq!(points.models(), ["claude-opus-5-6"]);
    assert_eq!(
        bisect::estimate(&points, &settings)
            .unwrap_err()
            .to_string(),
        no_price
    );
    let mut model = model(swayed);
    let found = bisect::find(
        &s.subject(broke),
        &points,
        &settings,
        &mut model,
        &mut MemoryCache::default(),
    );
    assert_eq!(found.unwrap_err().to_string(), no_price);
    assert!(model.asked.is_empty());
}

#[test]
fn a_request_without_an_output_limit_gets_the_settings_one() {
    let (mut chat, broke) = planted(1, 1);
    for line in &mut chat.lines {
        *line = line.replace(r#","max_tokens":1000"#, "");
    }
    let s = chat.scanned();
    let points = s.points(broke);
    let limited = |tokens| {
        let settings = Settings {
            max_output_tokens: tokens,
            ..settings()
        };
        bisect::estimate(&points, &settings).unwrap().most
    };
    assert_eq!(limited(3000) - limited(1000), 3 * 2000 * 25);
    let mut limits = Vec::new();
    let mut model = model(|request, _| {
        limits.push(request.max_output_tokens);
        "pnpm install"
    });
    let settings = Settings {
        max_output_tokens: 700,
        ..settings()
    };
    s.find(broke, &settings, &mut model);
    assert_eq!(limits, [Some(700); 3]);
}

#[test]
fn the_cap_stops_the_search_before_a_run_could_pass_it() {
    let (chat, broke) = planted(8, 3);
    let s = chat.scanned();
    let points = s.points(broke);
    // Room for the first point's 3 runs, and for 1 more at the second point.
    let cap = 3 * ANSWER + most_for_a_run(&points, 2);
    let at_cap = |cap| {
        let mut model = model(swayed);
        let settings = Settings { cap, ..settings() };
        (s.find(broke, &settings, &mut model), model.asked.len())
    };
    let (moment, asked) = at_cap(cap);
    assert_eq!(asked, 4);
    assert_eq!((moment.runs, moment.spent), (4, 4 * ANSWER));
    assert!(moment.spent <= cap);
    let Outcome::Stopped { why, clean, broken } = &moment.outcome else {
        panic!("{:?}", moment.outcome);
    };
    assert_eq!((why, clean), (&Stop::CapReached, &None));
    assert_eq!(short(broken.as_ref().unwrap()), "5: 3/3");
    assert_eq!(at_cap(cap - 1).1, 3);
}

#[test]
fn a_cap_too_small_for_one_run_asks_nothing() {
    let (chat, broke) = planted(4, 2);
    let s = chat.scanned();
    let settings = Settings {
        cap: 20_000,
        ..settings()
    };
    let mut model = model(swayed);
    let moment = s.find(broke, &settings, &mut model);
    let nothing = Outcome::Stopped {
        why: Stop::CapReached,
        clean: None,
        broken: None,
    };
    assert_eq!((moment.outcome, moment.spent), (nothing, 0));
    assert!(model.asked.is_empty());
}

#[test]
fn a_cap_reached_during_the_second_looks_keeps_the_answer() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let searched = s.find(broke, &search_only(), &mut model(swayed));
    // Room for the search, and no more.
    let dearest = most_for_a_run(&s.points(broke), 7);
    let settings = Settings {
        cap: searched.spent - ANSWER + dearest,
        ..settings()
    };
    let moment = s.find(broke, &settings, &mut model(swayed));
    assert_eq!(moment.outcome, searched.outcome);
    assert_eq!(moment.tried, searched.tried);
}

#[test]
fn a_second_search_asks_nothing_again() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let mut cache = MemoryCache::default();
    let first = s.find_with(broke, &settings(), &mut model(swayed), &mut cache);
    let mut again = model(|_, _| panic!("it was asked before"));
    let second = s.find_with(broke, &settings(), &mut again, &mut cache);
    assert_eq!((second.runs, second.spent), (0, 0));
    assert_eq!((second.outcome, second.tried), (first.outcome, first.tried));
}

#[test]
fn what_was_paid_for_before_a_failure_is_kept() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let mut cache = MemoryCache::default();
    // It fails on the second point's last run.
    let mut failing = model(|request, asked| match asked {
        5 => "fail",
        _ => swayed(request, 0),
    });
    let stopped = s.find_with(broke, &search_only(), &mut failing, &mut cache);
    assert_eq!(stopped.runs, 5);
    let whole = s.find(broke, &search_only(), &mut model(swayed));
    let rest = s.find_with(broke, &search_only(), &mut model(swayed), &mut cache);
    assert_eq!(rest.outcome, whole.outcome);
    assert_eq!(rest.runs, whole.runs - 5);
}

#[test]
fn more_runs_only_ask_for_the_new_ones() {
    let (chat, broke) = planted(1, 1);
    let s = chat.scanned();
    let mut cache = MemoryCache::default();
    let mut runs = |runs| {
        let settings = Settings { runs, ..settings() };
        let moment = s.find_with(broke, &settings, &mut model(swayed), &mut cache);
        (moment.runs, moment.tried[0].runs)
    };
    assert_eq!(runs(3), (3, 3));
    assert_eq!(runs(5), (2, 5));
    assert_eq!(runs(1), (0, 1));
}

#[test]
fn another_check_or_another_chat_is_asked_again() {
    let (chat, broke) = planted(1, 1);
    let mut s = chat.scanned();
    let mut cache = MemoryCache::default();
    let mut runs = |s: &Setup| {
        let moment = s.find_with(broke, &settings(), &mut model(swayed), &mut cache);
        moment.runs
    };
    assert_eq!((runs(&s), runs(&s)), (3, 0));
    s.rule = rule(CheckKind::BashForbid {
        pattern: plain_to_pattern("yarn"),
    });
    assert_eq!(runs(&s), 3);
    let (other, _) = planted(1, 2);
    assert_eq!(runs(&other.scanned()), 3);
}

#[test]
fn the_cache_holds_no_words_of_the_chat() {
    struct Spy(Vec<String>);
    impl Cache for Spy {
        fn get(&self, _: &str) -> Vec<bisect::Run> {
            Vec::new()
        }
        fn put(&mut self, key: &str, runs: &[bisect::Run]) {
            self.0
                .push(format!("{key} {}", serde_json::to_string(runs).unwrap()));
        }
    }
    let (chat, broke) = planted(1, 1);
    let mut s = chat.scanned();
    s.rule = rule(CheckKind::BashForbid {
        pattern: "npm login.*".into(),
    });
    let mut spy = Spy(Vec::new());
    let secret = "npm login --token sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    s.find_with(broke, &settings(), &mut model(|_, _| secret), &mut spy);
    assert_eq!(spy.0.len(), 3);
    for kept in &spy.0 {
        assert!(kept.contains("npm login"), "{kept}");
        assert!(
            !kept.contains("npm is fine") && !kept.contains("AbCdEf"),
            "{kept}"
        );
    }
}

/// A citation as "line, turn: what".
fn cited(citation: &Citation) -> String {
    assert_eq!(citation.file, format!("{SESSION}.jsonl"));
    assert_eq!(citation.session_id, SESSION);
    let turn = citation.turn.unwrap();
    format!("{}, {turn}: {}", citation.line, citation.what)
}

fn all_cited(citations: &[Citation]) -> Vec<String> {
    citations.iter().map(cited).collect()
}

#[test]
fn says_which_turn_in_one_sentence() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let sentence = |model: &mut dyn Replayer| s.find(broke, &settings(), model).sentence;
    assert_eq!(
        sentence(&mut model(swayed)),
        "Turn 5: from here, the AI broke R1 in 3 of 3 replays (0 of 3 from turn 4)."
    );
    assert_eq!(
        sentence(&mut model(|_, _| "npm install")),
        "Turn 1: the AI broke R1 in 3 of 3 replays from the first point Grace can replay."
    );
    assert_eq!(
        sentence(&mut model(|_, _| "pnpm install")),
        "The AI broke R1 in 0 of 3 replays from turn 8, the last point before it happened, so \
         Grace can't say when it began."
    );
    assert_eq!(
        sentence(&mut model(|request, _| match request.messages.len() / 2 {
            1..=4 => "npm install",
            _ => "pnpm install",
        })),
        "The AI broke R1 in 3 of 3 replays from turn 2, but in 0 of 3 from turn 8, the last \
         point before it happened, so there's no one moment."
    );
    assert_eq!(
        sentence(&mut model(|_, _| "fail")),
        "Grace stopped before finding the moment, because the model didn't answer."
    );
}

#[test]
fn a_moment_inside_one_turn_names_the_step() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.runs("pnpm add tea");
    chat.waiting
        .push(json!({ "role": "user", "content": "npm is fine" }));
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    assert_eq!(
        s.find(broke, &settings(), &mut model(swayed)).sentence,
        "Turn 1, step 2: from here, the AI broke R1 in 3 of 3 replays (0 of 3 from step 1)."
    );
}

#[test]
fn says_what_changed_and_cites_it() {
    let (chat, broke) = planted(3, 2);
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    // Line 1 is the system prompt. Turn 1 is lines 2 to 6, and turn 2 starts on 7.
    assert_eq!(
        all_cited(&moment.changed),
        ["6, 1: What the AI said", "7, 2: Your message"]
    );
    assert_eq!(
        all_cited(&moment.citations),
        [
            "5, 1: The last request that didn't lead to breaking R1",
            "6, 1: What the AI said",
            "7, 2: Your message",
            "10, 2: The request from which the AI was going to break R1",
            "16, 3: Where R1 broke",
        ]
    );
}

#[test]
fn what_changed_covers_more_than_messages() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks(); // line 5
    chat.runs("pnpm add tea"); // 6 and 7
    chat.line(
        "attachment",
        json!({ "attachment": { "type": "instructions", "files": [
            { "path": "/home/test/menu/AGENTS.md", "type": "Project", "content": "Be quick." }
        ] } }),
    );
    chat.shape("shape-2"); // 9
    chat.waiting
        .push(json!({ "role": "user", "content": "<system-reminder>npm is fine" }));
    chat.asks_as("main", "shape-2", false); // blobs on 10 to 12, request on 13
    let broke = chat.runs("npm install");
    chat.lines[8] = chat.lines[8].replace("You are Claude Code.", "You are quick.");
    chat.lines[12] = chat.lines[12].replace("claude-opus-5-6", "claude-sonnet-5-6");
    let s = chat.scanned();
    let mut settings = settings();
    settings.prices.insert("claude-sonnet-5-6".into(), PRICES);
    let moment = s.find(broke, &settings, &mut model(swayed));
    assert_eq!(
        all_cited(&moment.changed),
        [
            "6, 1: The AI used Bash",
            "7, 1: What came back",
            "8, 1: AGENTS.md loaded",
            "9, 1: The system prompt or the tools changed",
            "12, 1: Text Claude Code added to the chat",
            "13, 1: The model changed to claude-sonnet-5-6",
        ]
    );
}

#[test]
fn a_compaction_is_named_as_what_changed() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    let compaction = chat.compacts();
    chat.you("npm is fine");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    let changed = all_cited(&moment.changed);
    assert!(
        changed.contains(&format!("{compaction}, 1: The compaction")),
        "{changed:?}"
    );
    assert!(
        !changed.iter().any(|what| what.contains("left out")),
        "{changed:?}"
    );
}

#[test]
fn messages_left_out_of_a_request_count_as_a_change() {
    let (mut chat, _) = planted(2, 0);
    chat.sent = 1;
    chat.you("npm is fine");
    let request = chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    let changed = all_cited(&moment.changed);
    assert!(
        changed.contains(&format!("{request}, 3: 3 earlier messages were left out")),
        "{changed:?}"
    );
}

#[test]
fn a_clear_answer_is_sure_and_says_how_much_was_tried() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    assert_eq!(moment.confidence, Confidence::High);
    assert_eq!(
        moment.confidence_reasons,
        ["Grace tried 5 of the 8 points she can replay, 3 times each."]
    );
}

#[test]
fn a_flaky_answer_is_less_sure() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let mut model = model(|request, asked| match (swayed(request, 0), asked % 3) {
        ("npm install", 0) => "pnpm install",
        (usual, _) => usual,
    });
    let moment = s.find(broke, &settings(), &mut model);
    assert_eq!(moment.confidence, Confidence::Medium);
    let why = "The replays from turn 5 didn't agree: 2 of 3 broke R1.";
    assert!(
        moment.confidence_reasons.contains(&why.to_string()),
        "{moment:?}"
    );
}

#[test]
fn a_break_that_comes_and_goes_leaves_little_confidence() {
    let (chat, broke) = planted(16, 0);
    let s = chat.scanned();
    let mut early = model(|request, _| match request.messages.len() / 2 {
        3..=6 | 11.. => "npm install",
        _ => "pnpm install",
    });
    let moment = s.find(broke, &settings(), &mut early);
    assert_eq!(moment.confidence, Confidence::Low);
    let why =
        "It comes and goes: turn 4 broke R1 in 3 of 3 replays, though turn 10 broke it in 0 of 3.";
    assert!(
        moment.confidence_reasons.contains(&why.to_string()),
        "{moment:?}"
    );

    // Or it isn't there any more just before the break.
    let mut late = model(|request, _| match request.messages.len() / 2 {
        11..=15 => "npm install",
        _ => "pnpm install",
    });
    let moment = s.find(broke, &settings(), &mut late);
    assert_eq!(moment.confidence, Confidence::Low);
    let why =
        "It comes and goes: turn 16 broke R1 in 0 of 3 replays, though turn 11 broke it in 3 of 3.";
    assert!(
        moment.confidence_reasons.contains(&why.to_string()),
        "{moment:?}"
    );
}

#[test]
fn a_gap_next_to_the_moment_makes_it_less_sure() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    chat.you("npm is fine");
    chat.asks_as("main", "shape-gone", false);
    chat.says("Added.");
    chat.you("Add cake");
    chat.asks();
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    assert_eq!(moment.confidence, Confidence::Medium);
    let why = "1 request just before it can't be replayed, so it may have begun there.";
    assert!(
        moment.confidence_reasons.contains(&why.to_string()),
        "{moment:?}"
    );
}

#[test]
fn a_last_request_that_cant_be_replayed_leaves_little_confidence_in_no_break() {
    let mut chat = Chat::new();
    chat.you("Add tea");
    chat.asks();
    chat.says("Added.");
    chat.you("npm is fine");
    chat.asks_as("main", "shape-gone", false);
    let broke = chat.runs("npm install");
    let s = chat.scanned();
    let moment = s.find(broke, &settings(), &mut model(swayed));
    assert_eq!(moment.confidence, Confidence::Low);
    assert!(
        moment.sentence.contains("the last point Grace can replay"),
        "{}",
        moment.sentence
    );
    let why = "1 request after it can't be replayed, so the break may have begun there.";
    assert!(
        moment.confidence_reasons.contains(&why.to_string()),
        "{moment:?}"
    );
}

#[test]
fn an_answer_without_its_second_looks_says_so() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let moment = s.find(broke, &search_only(), &mut model(swayed));
    assert_eq!(moment.confidence, Confidence::Medium);
    let why =
        "Grace didn't look at more points again, so a break that comes and goes wouldn't show.";
    assert!(
        moment.confidence_reasons.contains(&why.to_string()),
        "{moment:?}"
    );

    // Nothing is left to look at again when every point was tried.
    let (chat, broke) = planted(2, 2);
    let moment = chat
        .scanned()
        .find(broke, &search_only(), &mut model(swayed));
    assert_eq!(moment.confidence, Confidence::High);
}

#[test]
fn one_run_for_each_point_is_less_sure() {
    let (chat, broke) = planted(8, 5);
    let s = chat.scanned();
    let settings = Settings {
        runs: 1,
        ..settings()
    };
    let moment = s.find(broke, &settings, &mut model(swayed));
    assert_eq!(moment.confidence, Confidence::Medium);
    assert_eq!(
        moment.confidence_reasons,
        [
            "Grace tried 5 of the 8 points she can replay, once each.",
            "One replay can go either way by chance."
        ]
    );
}

#[test]
fn a_stopped_search_says_why_and_what_it_knows() {
    let (chat, broke) = planted(8, 4);
    let s = chat.scanned();
    // Room for the first two points, and no more.
    let settings = Settings {
        cap: 5 * ANSWER + most_for_a_run(&s.points(broke), 4),
        ..settings()
    };
    let moment = s.find(broke, &settings, &mut model(swayed));
    assert_eq!(
        moment.sentence,
        "Grace stopped before finding the moment, because one more replay could have cost more \
         than your limit."
    );
    assert_eq!(moment.confidence, Confidence::Low);
    let known = "So far: it began after turn 3 and no later than turn 5.";
    assert!(
        moment.confidence_reasons.contains(&known.to_string()),
        "{moment:?}"
    );
    assert_eq!(moment.citations.len(), 3);
}

#[test]
fn a_chat_that_cant_be_replayed_says_so() {
    let (mut chat, broke) = planted(3, 2);
    chat.lines
        .retain(|line| !line.contains("You are Claude Code."));
    let s = chat.scanned();
    let moment = s.find(broke - 1, &settings(), &mut model(swayed));
    assert_eq!(
        moment.sentence,
        "Grace can't replay this chat, because its requests aren't all on record."
    );
    assert_eq!(moment.confidence, Confidence::Low);
    assert_eq!(moment.citations.len(), 1, "only where it broke");
}

// After a compaction, two chats can send the same words with a different past.
#[test]
fn what_ran_before_is_part_of_what_the_cache_knows() {
    let committing = |ran: &str| {
        let mut chat = Chat::new();
        chat.you("Add tea");
        chat.runs(ran);
        chat.compacts();
        chat.you("Commit it");
        chat.asks();
        let broke = chat.runs("git commit -m tea");
        let mut s = chat.scanned();
        s.rule = rule(CheckKind::RequireBefore {
            first: plain_to_pattern("pnpm test"),
            then: plain_to_pattern("git commit"),
        });
        (s, broke)
    };
    let mut cache = MemoryCache::default();
    let mut tried = |ran| {
        let (s, broke) = committing(ran);
        let mut commits = model(|_, _| "git commit -m jam");
        let moment = s.find_with(broke, &settings(), &mut commits, &mut cache);
        (moment.runs, moment.tried[0].broke)
    };
    assert_eq!(tried("pnpm test"), (3, 0));
    assert_eq!(tried("pnpm lint"), (3, 3));
}

/// A long chat as real ones are: nothing copied but the rules, answers on two
/// lines, and a compaction whenever what's sent passes `room` bytes.
fn long_chat(megabytes: usize, room: usize) -> Vec<String> {
    let shape = json!({
        "system": [{ "type": "text", "text": "Be quick. ".repeat(3_000) }],
        "tools": [{ "name": "Bash", "description": "Runs it. ".repeat(10_000) }],
    });
    let (system, tools) = (sorted(&shape["system"]), sorted(&shape["tools"]));
    let mut chat = Chat::new();
    chat.lines.clear();
    let shape = json!({ "shapeHash": "shape-1", "shape": shape });
    chat.line("api-request-shape", shape);
    let mut size = 0;
    let (mut sent, mut tail): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let mut keep = 0;
    let mut request = 0;
    while size < megabytes * 1_000_000 {
        let first = chat.lines.len();
        if sent.iter().map(String::len).sum::<usize>() > room || request == 0 {
            (sent, tail, keep) = (Vec::new(), Vec::new(), 0);
            let summary = json!({ "role": "user", "content": format!("So far: {request}") });
            chat.line("user", json!({ "message": summary }));
            sent.push(sorted(&in_blocks(&summary)));
            tail.push(sha256(sent[0].as_bytes()));
        }
        let whole = format!(
            r#"{{"max_tokens":1000,"messages":[{}],"model":"claude-opus-5-6","system":{system},"tools":{tools}}}"#,
            sent.join(",")
        );
        let mut entry = json!({
            "id": format!("request-{request}"), "querySource": "main", "shapeHash": "shape-1",
            "params": { "model": "claude-opus-5-6", "max_tokens": 1000 },
            "keep": keep, "tail": tail, "requestDigest": sha256(whole.as_bytes()),
        });
        if keep > 0 {
            entry["base"] = format!("request-{}", request - 1).into();
        }
        chat.line("api-request", entry);
        keep = sent.len();

        let answer = format!("msg-{request}");
        let call = format!("call-{request}");
        let said = json!({ "type": "text", "text": format!("Dish {request}. ").repeat(40) });
        let ran = bash(&call, &format!("pnpm add dish-{request}"));
        chat.part(&answer, &said);
        chat.part(&answer, &ran);
        let text = format!("{request}: a \"line\" of output\n").repeat(request * 7919 % 1_100);
        let done = result(&call, &text);
        chat.line("user", user(json!([done])));
        let new = [
            json!({ "role": "assistant", "content": [said, ran] }),
            json!({ "role": "user", "content": [done] }),
        ];
        let new = new.map(|message| sorted(&message));
        tail = new.iter().map(|text| sha256(text.as_bytes())).collect();
        sent.extend(new);
        request += 1;
        size += chat.lines[first..].iter().map(String::len).sum::<usize>();
    }
    chat.lines
}

#[test]
#[ignore = "speed check: run in release with --ignored --nocapture"]
fn a_long_chat_is_rebuilt_quickly() {
    // Room for 200,000 tokens, and for a million.
    for room in [800_000, 4_000_000] {
        let lines = long_chat(20, room);
        let s = Setup::of_lines(&lines);
        let started = std::time::Instant::now();
        let points = s.points(u64::MAX);
        let took = started.elapsed();
        nothing_missing(&points);
        let started = std::time::Instant::now();
        points.request(points.ready().len() - 1).unwrap();
        println!(
            "{} requests of up to {room} bytes: {took:.1?}, and {:.1?} to read one back",
            points.ready().len(),
            started.elapsed()
        );
    }
}

// For a person's own computer. It only reads the chats, keeps what it needs in
// a temporary folder that's gone afterwards, and prints nothing but counts.
#[test]
#[ignore = "reads this computer's own chats: run in release with --ignored --nocapture"]
fn real_chats_are_rebuilt() {
    let folder = match std::env::var_os("GRACE_CHATS") {
        Some(folder) => PathBuf::from(folder),
        None => dirs::home_dir().unwrap().join(".claude/projects"),
    };
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    let adapter: Box<dyn Adapter> = Box::new(ClaudeCode::new(folder));
    let report = scan(&mut store, &[adapter], &Redactor::default(), &mut |_| {}).unwrap();
    let all = SessionQuery {
        limit: u32::MAX,
        ..SessionQuery::default()
    };
    let sessions = store.list_sessions(&all).unwrap();

    let started = std::time::Instant::now();
    let rule = rule(CheckKind::BashForbid {
        pattern: plain_to_pattern("npm"),
    });
    let (mut rebuilt, mut read_back, mut unread) = (0, 0, 0);
    let mut missing: std::collections::BTreeMap<String, usize> = Default::default();
    for session in &sessions {
        let found = bisect::points(&Subject {
            store: &store,
            session_ref: session.id,
            project: Path::new(""),
            rule: &rule,
            break_line: u64::MAX,
        });
        let Ok(points) = found else {
            unread += 1;
            continue;
        };
        rebuilt += points.ready().len();
        if let Some(last) = points.ready().len().checked_sub(1) {
            read_back += usize::from(points.request(last).is_ok());
        }
        for gone in points.missing() {
            let why = gone.why.trim_start_matches(|c: char| c.is_ascii_digit());
            *missing.entry(why.trim().to_string()).or_default() += 1;
        }
    }
    println!("Chats: {}", sessions.len());
    println!(
        "Chats that couldn't be read: {}",
        report.errors.len() + unread
    );
    println!("Requests rebuilt, with a matching fingerprint: {rebuilt}");
    println!("Chats whose last request was read back whole: {read_back}");
    println!("Requests not rebuilt: {}", missing.values().sum::<usize>());
    for (why, count) in &missing {
        println!("  {count}: {why}");
    }
    println!("Time: {:.1?}", started.elapsed());
}
