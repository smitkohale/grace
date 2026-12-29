//! A made-up Claude Code session, for the tests that write their own.

#![allow(dead_code)]

use serde_json::{Value, json};

/// A session's file as it grows, one line a second.
#[derive(Clone)]
pub struct Session {
    folder: String,
    id: String,
    /// The minute it starts, such as "2026-12-29T09:00".
    minute: String,
    lines: Vec<String>,
}

impl Session {
    pub fn new(folder: &str, id: &str, minute: &str) -> Session {
        Session {
            folder: folder.into(),
            id: id.into(),
            minute: minute.into(),
            lines: Vec::new(),
        }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n") + "\n"
    }

    fn line(mut self, kind: &str, rest: Value) -> Session {
        let line = self.lines.len() + 1;
        let mut entry = json!({ "type": kind, "sessionId": self.id });
        for (key, value) in rest.as_object().unwrap() {
            entry[key.as_str()] = value.clone();
        }
        entry["timestamp"] = format!("{}:{line:02}.000Z", self.minute).into();
        entry["cwd"] = self.folder.as_str().into();
        entry["version"] = "2.1.341".into();
        self.lines.push(entry.to_string());
        self
    }

    /// The person writes a message.
    pub fn you(self, text: &str) -> Session {
        let message = json!({ "role": "user", "content": text });
        self.line(
            "user",
            json!({ "message": message, "origin": { "kind": "human" } }),
        )
    }

    /// Claude Code loads these files of the project: each one's name and text.
    pub fn loads(self, files: &[(&str, &str)]) -> Session {
        let folder = std::path::PathBuf::from(&self.folder);
        let files: Vec<Value> = files
            .iter()
            .map(|(name, text)| {
                let path = folder.join(name).display().to_string();
                json!({ "path": path, "type": "Project", "content": text })
            })
            .collect();
        self.line(
            "attachment",
            json!({ "attachment": { "type": "instructions", "files": files } }),
        )
    }

    /// Claude Code asks the model, and these are the messages it sends.
    pub fn sends(mut self, messages: &[&str]) -> Session {
        let request = self.lines.len();
        let mut tail = Vec::new();
        for (index, text) in messages.iter().enumerate() {
            let hash = format!("blob-{request}-{index}");
            let message = json!({ "role": "user", "content": text });
            self = self.line(
                "api-request-blob",
                json!({ "hash": hash, "message": message }),
            );
            tail.push(hash);
        }
        self.line(
            "api-request",
            json!({ "id": format!("request-{request}"), "params": { "model": "claude-opus-5-6" },
                "keep": 0, "tail": tail }),
        )
    }

    pub fn says(self, text: &str) -> Session {
        self.answers(json!({ "type": "text", "text": text }))
    }

    /// The AI runs a command, and it works.
    pub fn runs(self, command: &str) -> Session {
        self.calls("Bash", json!({ "command": command }))
    }

    /// The AI changes a file of the project.
    pub fn edits(self, file: &str) -> Session {
        let path = std::path::Path::new(&self.folder).join(file);
        let path = path.display().to_string();
        self.calls(
            "Edit",
            json!({ "file_path": path, "old_string": "1", "new_string": "2" }),
        )
    }

    fn calls(self, tool: &str, input: Value) -> Session {
        let id = format!("call-{}", self.lines.len());
        let call = json!({ "type": "tool_use", "id": id, "name": tool, "input": input });
        let result = json!({ "type": "tool_result", "tool_use_id": id, "content": "Done." });
        self.answers(call).line(
            "user",
            json!({ "message": { "role": "user", "content": [result] } }),
        )
    }

    /// Claude Code makes room, and starts over from a summary.
    pub fn compacts(self) -> Session {
        let summary = json!({ "role": "user", "content": "Summary: the menu has prices." });
        self.line("system", json!({ "subtype": "compact_boundary" }))
            .line(
                "user",
                json!({ "message": summary, "isCompactSummary": true }),
            )
    }

    /// The next lines come in this minute.
    pub fn later(mut self, minute: &str) -> Session {
        self.minute = minute.into();
        self
    }

    fn answers(self, block: Value) -> Session {
        let message =
            json!({ "role": "assistant", "model": "claude-opus-5-6", "content": [block] });
        self.line("assistant", json!({ "message": message }))
    }
}
