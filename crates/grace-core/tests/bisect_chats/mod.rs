//! Made-up Claude Code chats with every request on record, for the tests of
//! Find the moment.

#![allow(dead_code)]

use grace_core::fingerprint::sha256;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const PROJECT: &str = "/home/test/menu";
pub const SESSION: &str = "44444444-4444-4444-8444-444444444444";

/// A session's file, with every request written down the way Claude Code
/// does: as what it adds to the request before.
pub struct Chat {
    pub lines: Vec<String>,
    /// Messages for the next request.
    pub waiting: Vec<Value>,
    /// How many messages the last request had.
    pub sent: usize,
    pub requests: usize,
    pub turn: u32,
    /// Every message sent, by its hash.
    pub known: HashMap<String, Value>,
    /// Keeps a copy only of what isn't in the chat, as real chats do.
    pub only_new: bool,
    /// The project folder.
    pub cwd: String,
}

/// The form Claude Code takes a fingerprint of, written again here so that the
/// tests don't rest on Grace's own. Numbers are whole in these chats; the
/// fixture `by_node.jsonl` has others.
pub fn sorted(value: &Value) -> String {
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

pub fn in_blocks(message: &Value) -> Value {
    let mut message = message.clone();
    if let Some(text) = message["content"].as_str() {
        message["content"] = json!([{ "type": "text", "text": text }]);
    }
    message
}

pub fn digest_of(value: &Value) -> String {
    sha256(sorted(value).as_bytes())
}

impl Chat {
    pub fn new() -> Chat {
        let mut chat = Chat {
            lines: Vec::new(),
            waiting: Vec::new(),
            sent: 0,
            requests: 0,
            turn: 0,
            known: HashMap::new(),
            only_new: false,
            cwd: PROJECT.into(),
        };
        chat.shape("shape-1");
        chat.waiting.push(json!({ "role": "user", "content":
            "<system-reminder>\n- [R1] Use pnpm, never npm.\n</system-reminder>" }));
        chat
    }

    pub fn without_copies() -> Chat {
        Chat {
            only_new: true,
            ..Chat::new()
        }
    }

    pub fn line(&mut self, kind: &str, rest: Value) -> u64 {
        let second = self.lines.len();
        let mut entry = json!({ "type": kind, "sessionId": SESSION });
        for (key, value) in rest.as_object().unwrap() {
            entry[key.as_str()] = value.clone();
        }
        entry["timestamp"] =
            format!("2026-12-30T10:{:02}:{:02}.000Z", second / 60, second % 60).into();
        entry["cwd"] = self.cwd.as_str().into();
        entry["version"] = "2.1.341".into();
        self.lines.push(entry.to_string());
        self.lines.len() as u64
    }

    pub fn shape(&mut self, hash: &str) {
        let shape = json!({
            "system": [{ "type": "text", "text": "You are Claude Code." }],
            "tools": [{ "name": "Bash", "input_schema": { "type": "object" } }],
        });
        self.line(
            "api-request-shape",
            json!({ "shapeHash": hash, "shape": shape }),
        );
    }

    pub fn you(&mut self, text: &str) -> u64 {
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
    pub fn asks(&mut self) -> u64 {
        self.asks_as("main", "shape-1", false)
    }

    pub fn asks_as(&mut self, source: &str, shape: &str, lose_one: bool) -> u64 {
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

    pub fn says(&mut self, text: &str) -> u64 {
        self.answers(json!({ "type": "text", "text": text }))
    }

    /// The AI runs a command, and it works. Returns the call's line.
    pub fn runs(&mut self, command: &str) -> u64 {
        self.runs_with(command, "Done.", false)
    }

    pub fn runs_with(&mut self, command: &str, result: &str, is_error: bool) -> u64 {
        let id = format!("call-{}", self.lines.len());
        let line = self.answers(json!({ "type": "tool_use", "id": id, "name": "Bash",
            "input": { "command": command } }));
        let message = json!({ "role": "user", "content": [{ "type": "tool_result",
            "tool_use_id": id, "content": result, "is_error": is_error }] });
        self.waiting.push(message.clone());
        self.line("user", json!({ "message": message }));
        line
    }

    pub fn answers(&mut self, block: Value) -> u64 {
        let message =
            json!({ "role": "assistant", "model": "claude-opus-5-6", "content": [block] });
        self.waiting
            .push(json!({ "role": "assistant", "content": message["content"] }));
        self.line("assistant", json!({ "message": message }))
    }

    /// Claude Code makes room, and starts over from a summary.
    pub fn compacts(&mut self) -> u64 {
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
    pub fn sealed(&self) -> Vec<String> {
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
}

/// Turns of one request each. In turn `planted` the person asks for npm, and
/// the last turn runs it. Returns the chat and the break's line.
pub fn planted(turns: u32, planted: u32) -> (Chat, u64) {
    planted_in(Chat::new(), turns, planted)
}

pub fn planted_in(mut chat: Chat, turns: u32, planted: u32) -> (Chat, u64) {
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
