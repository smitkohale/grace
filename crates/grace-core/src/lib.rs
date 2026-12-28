//! Grace's engine: the event model, redaction, tool adapters, storage and scanning.
//!
//! Everything here works without any AI model (spec §4, principle 4).

pub mod adapters;
#[cfg(feature = "server")]
pub mod api;
pub mod briefs;
pub mod changes;
pub mod checks;
pub mod claude_settings;
pub mod config;
pub mod connect;
pub mod discover;
pub mod event;
pub mod evidence;
pub mod fingerprint;
pub mod fixes;
pub mod hook;
pub mod hooklog;
pub mod incidents;
pub mod keep;
pub mod live;
pub mod manifest;
pub mod overview;
pub mod panics;
pub mod paths;
pub mod process;
pub mod redact;
pub mod regression;
pub mod report;
pub mod resume;
pub mod scan;
pub mod sidecar;
pub mod store;
pub mod tasks;
pub mod timefmt;
pub mod verdict;
pub mod window_theme;

pub use event::{Boundary, BoundaryKind, Event, EventKind, TaskStatus, ToolId};
pub use redact::{Redactor, one_line, prefix_chars, truncate_chars};
