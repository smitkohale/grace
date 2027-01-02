//! Grace's engine: the event model, redaction, tool adapters, storage and scanning.
//!
//! Everything here works without any AI model (spec §4, principle 4).

pub mod adapters;
pub mod antigravity_settings;
#[cfg(feature = "server")]
pub mod api;
pub mod ask;
pub mod bisect;
pub mod briefs;
pub mod browsers;
pub mod catalog;
pub mod changes;
pub mod chat;
pub mod checkpoints;
pub mod checks;
pub mod claude_settings;
pub mod codex_settings;
pub mod computer;
pub mod config;
pub mod connect;
pub mod discover;
pub mod event;
pub mod evidence;
pub mod files;
pub mod fingerprint;
pub mod fixes;
pub mod handoff;
pub mod hook;
pub mod hooklog;
pub mod hooks;
mod hooks_file;
pub mod incidents;
mod json_text;
pub mod keep;
pub mod keys;
pub mod live;
pub mod manifest;
pub mod mcp;
pub mod memory_check;
pub mod memory_watch;
pub mod moment;
pub mod ollama_chats;
pub mod ollama_proxy;
pub mod ollama_switch;
pub mod open_in;
pub mod overview;
pub mod pack;
pub mod pages;
pub mod panics;
pub mod paths;
pub mod process;
pub mod profile;
pub mod providers;
pub mod quick_ask;
pub mod quick_check;
pub mod redact;
pub mod regression;
pub mod report;
pub mod resume;
pub mod safe_stop;
pub mod saved_chats;
pub mod saved_tests;
pub mod scan;
pub mod scoreboard;
pub mod search;
pub mod sidecar;
pub mod store;
pub mod suggest;
pub mod tasks;
pub mod timefmt;
pub mod verdict;
pub mod web_chats;
pub mod window_theme;

pub use event::{Boundary, BoundaryKind, Event, EventKind, TaskStatus, ToolId};
pub use redact::{Redactor, one_line, prefix_chars, truncate_chars};

/// Names as a sentence has them: "R1", "R1 and R2", "R1, R2 and D1".
pub fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}
