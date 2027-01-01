//! Stand-ins for the AIs' own commands, so that no test starts a real AI.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

/// A folder of stand-ins, to use as the only one on PATH.
pub struct Programs(pub PathBuf);

impl Programs {
    pub fn new(folder: PathBuf) -> Programs {
        fs::create_dir_all(&folder).unwrap();
        Programs(folder)
    }

    /// Puts a stand-in called `name` there, which answers this.
    pub fn answers(&self, name: &str, answer: &str) {
        self.install(name);
        self.set(name, "answer", answer);
    }

    /// One of `answer`, `errors`, `slow`, `stubborn` and `fails`.
    pub fn set(&self, name: &str, what: &str, text: &str) {
        fs::write(self.beside(name, what), text).unwrap();
    }

    /// What it was asked, or how: `asked`, `args`, `folder` or `finished`.
    pub fn saw(&self, name: &str, what: &str) -> Option<String> {
        fs::read_to_string(self.beside(name, what)).ok()
    }

    /// The arguments it got.
    #[cfg(unix)]
    pub fn args(&self, name: &str) -> Vec<String> {
        let args = self.saw(name, "args").unwrap();
        args.lines().map(String::from).collect()
    }

    #[cfg(unix)]
    fn beside(&self, name: &str, what: &str) -> PathBuf {
        self.0.join(format!("{name}.{what}"))
    }

    #[cfg(unix)]
    fn install(&self, name: &str) {
        let script = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../grace-core/tests/programs/ai.sh")
            .canonicalize()
            .unwrap();
        let _ = std::os::unix::fs::symlink(script, self.0.join(name));
    }

    #[cfg(windows)]
    fn beside(&self, name: &str, what: &str) -> PathBuf {
        self.0.join(format!("{name}.cmd.{what}"))
    }

    #[cfg(windows)]
    fn install(&self, name: &str) {
        let script = [
            "@echo off",
            "echo %*>\"%~f0.args\"",
            "cd>\"%~f0.folder\"",
            "findstr \"^\" >\"%~f0.asked\"",
            "if exist \"%~f0.slow\" (ping -n 5 127.0.0.1 >nul & echo late>\"%~f0.finished\")",
            "if exist \"%~f0.errors\" type \"%~f0.errors\" 1>&2",
            "if exist \"%~f0.answer\" type \"%~f0.answer\"",
            "if exist \"%~f0.fails\" exit /b 1",
            "exit /b 0",
        ];
        fs::write(self.0.join(format!("{name}.cmd")), script.join("\r\n")).unwrap();
    }
}

/// Claude Code's `--output-format json`, with this reply.
pub fn claude_says(reply: &str) -> String {
    serde_json::json!({
        "type": "result", "subtype": "success", "is_error": false, "num_turns": 1,
        "result": reply, "session_id": "44444444-4444-4444-8444-444444444444",
        "usage": {
            "input_tokens": 10, "cache_creation_input_tokens": 200,
            "cache_read_input_tokens": 3000, "output_tokens": 40,
        },
    })
    .to_string()
}

/// The events of Codex's `--json`, with this reply after these items.
pub fn codex_says(reply: &str, items: &[serde_json::Value]) -> String {
    use serde_json::json;
    let mut events = vec![
        json!({ "type": "thread.started", "thread_id": "t" }),
        json!({ "type": "turn.started" }),
    ];
    for item in items {
        events.push(json!({ "type": "item.completed", "item": item }));
    }
    let message = json!({ "id": "item_9", "type": "agent_message", "text": reply });
    events.push(json!({ "type": "item.completed", "item": message }));
    events.push(json!({ "type": "turn.completed", "usage": {
        "input_tokens": 3000, "cached_input_tokens": 2000,
        "output_tokens": 50, "reasoning_output_tokens": 20,
    }}));
    let lines: Vec<String> = events.iter().map(|event| format!("{event}\n")).collect();
    lines.concat()
}
