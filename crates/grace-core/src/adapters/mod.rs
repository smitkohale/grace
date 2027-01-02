//! Tool adapters turn each tool's session files into normalized events (spec §7.3).

pub mod antigravity;
pub mod claude_code;
pub mod codex;
mod parser;

use crate::{Boundary, Event, Redactor, TaskStatus, ToolId, timefmt};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

pub use antigravity::Antigravity;
pub use claude_code::ClaudeCode;
pub use codex::Codex;

/// A session file found on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRef {
    pub tool: ToolId,
    pub session_id: String,
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ms: Option<i64>,
}

/// What looking through a tool's folders found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Discovered {
    /// Session files, newest first.
    pub sessions: Vec<SessionRef>,
    /// Folders that couldn't be listed, so their sessions may still be there.
    pub unlisted: Vec<Unlisted>,
    /// Sessions whose file the tool compressed, by id. Grace can't read those,
    /// but keeps what she read before.
    pub compressed: Vec<String>,
}

/// A folder of sessions that couldn't be listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unlisted {
    pub folder: PathBuf,
    /// The reason, naming the folder.
    pub why: String,
    /// It isn't there. That's only a problem if sessions came from it before:
    /// most likely the tool was never used.
    pub missing: bool,
}

impl Discovered {
    /// What's in the folder that holds all of a tool's sessions.
    fn list_root(&mut self, folder: &Path) -> Vec<DirEntry> {
        self.entries(folder, true)
    }

    /// What's in a folder inside it. One that's gone took its sessions along.
    fn list(&mut self, folder: &Path) -> Vec<DirEntry> {
        self.entries(folder, false)
    }

    fn entries(&mut self, folder: &Path, root: bool) -> Vec<DirEntry> {
        let mut found = Vec::new();
        let listed = fs::read_dir(folder).and_then(|entries| {
            for entry in entries {
                found.push(entry?);
            }
            Ok(())
        });
        match listed {
            Err(err) if err.kind() != ErrorKind::NotFound => self.couldnt_list(folder, &err),
            Err(_) if root => self.unlisted.push(Unlisted {
                folder: folder.to_path_buf(),
                why: format!("{} isn't there", folder.display()),
                missing: true,
            }),
            _ => {}
        }
        found
    }

    /// Adds a session's file, found in `folder`.
    fn add(&mut self, tool: ToolId, session_id: String, folder: &Path, file: &DirEntry) {
        match file.metadata() {
            Ok(meta) if meta.is_file() => self.sessions.push(SessionRef {
                tool,
                session_id,
                path: file.path(),
                size: meta.len(),
                mtime_ms: meta.modified().ok().and_then(timefmt::system_time_ms),
            }),
            // Not there means deleted since the folder was listed.
            Err(err) if err.kind() != ErrorKind::NotFound => self.couldnt_list(folder, &err),
            _ => {}
        }
    }

    fn couldnt_list(&mut self, folder: &Path, err: &io::Error) {
        if self.unlisted.iter().any(|known| known.folder == folder) {
            return;
        }
        self.unlisted.push(Unlisted {
            folder: folder.to_path_buf(),
            why: format!("couldn't list {}: {err}", folder.display()),
            missing: false,
        });
    }

    fn newest_first(mut self) -> Self {
        self.sessions.sort_by(|a, b| {
            b.mtime_ms
                .cmp(&a.mtime_ms)
                .then_with(|| a.path.cmp(&b.path))
        });
        self
    }
}

/// What Grace knows about a session as a whole. Text fields are redacted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionInfo {
    pub session_id: String,
    pub project_path: Option<String>,
    pub title: Option<String>,
    pub first_prompt: Option<String>,
    pub last_prompt: Option<String>,
    pub version: Option<String>,
    pub entrypoint: Option<String>,
    pub git_branch: Option<String>,
    pub models: Vec<String>,
    pub started_at: Option<String>,
    pub last_active_at: Option<String>,
    pub turns: u32,
    pub compactions: u32,
}

/// Where to resume reading a session, plus everything the next read needs,
/// so a growing transcript is read incrementally with identical results.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParseState {
    /// The adapter's [`Adapter::parser_version`] that wrote this state. When
    /// Grace's parsing improves, sessions are re-read from the start.
    pub parser_version: u32,
    /// Byte offset just after the last complete line read.
    pub offset: u64,
    /// Number of the last complete line read.
    pub line_no: u64,
    /// The next event's `seq`.
    pub seq: u64,
    pub turn: u32,
    pub last_model: Option<String>,
    pub started: bool,
    /// Recent `(tool_use_id, tool name)` pairs, so results can name their tool.
    pub tool_names: Vec<(String, String)>,
    /// The folder the session started in, which it can come back to.
    pub first_folder: Option<String>,
    pub custom_title: Option<String>,
    pub summary_title: Option<String>,
    pub info: SessionInfo,
    /// The session's task list so far, so the next read updates it.
    pub tasks: Vec<TaskItem>,
    /// How many tasks TaskCreate added, which numbers them when its result
    /// doesn't.
    pub task_creates: u32,
    /// TaskCreate calls whose result isn't read yet: tool use id and the
    /// number the task probably gets.
    pub pending_creates: Vec<(String, String)>,
    /// Edits whose result isn't read yet, by tool use id. An edit counts
    /// only once its result says it worked.
    pub pending_edits: Vec<(String, EditRef)>,
    /// What only Codex's reader needs to remember.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex: Option<codex::CodexState>,
}

impl ParseState {
    pub fn new(session_id: &str) -> Self {
        Self {
            info: SessionInfo {
                session_id: session_id.to_string(),
                ..SessionInfo::default()
            },
            ..Self::default()
        }
    }
}

/// One item from a parse, in file order.
#[derive(Debug, Clone, PartialEq)]
pub enum Parsed {
    Event(Event),
    Boundary(Boundary),
    /// Where a message blob sits in the file, so a request's messages can be
    /// read back later without keeping their text (see `evidence`).
    Blob(BlobRef),
    /// The session's whole task list after an update.
    Tasks(Vec<TaskItem>),
    /// A file that one of the AI's edits changed.
    Edit(EditRef),
    /// More of what a message says than its event keeps, redacted, so search
    /// can find it. The words are looked up, not stored as text.
    Words {
        seq: u64,
        text: String,
    },
}

/// One task in a session's task list, as the agent last left it. Its words
/// are redacted. `line_no`, `turn` and `timestamp` say where it last changed,
/// so it links back to that turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskItem {
    pub text: String,
    pub status: TaskStatus,
    pub line_no: u64,
    pub turn: Option<u32>,
    pub timestamp: Option<String>,
    /// The tool's own name for the task, such as the number TaskCreate gave
    /// it, so later updates find it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// A file edit that worked, at its tool call's line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditRef {
    /// The edited file's path, redacted.
    pub path: String,
    pub line_no: u64,
    pub turn: Option<u32>,
    pub timestamp: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobRef {
    pub hash: String,
    /// Byte offset of the line's start.
    pub offset: u64,
    pub line_no: u64,
}

/// Counts from one parse call.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ParseStats {
    pub lines: u64,
    pub bad_lines: u64,
    pub ignored: u64,
    pub unknown: BTreeMap<String, u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParseOutcome {
    pub state: ParseState,
    pub stats: ParseStats,
}

/// Reads one tool's sessions. Discovery and parsing are read-only.
pub trait Adapter: Send + Sync {
    fn tool(&self) -> ToolId;

    /// Bump whenever parsing changes what gets stored, so saved sessions are re-read.
    fn parser_version(&self) -> u32;

    /// Finds session files, and says which folders it couldn't look in.
    fn discover(&self) -> Discovered;

    /// The folders to watch for changes.
    fn roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Whether the tool changes what it has written, so a session that changed
    /// is read from the start, not from where the last read stopped.
    fn rereads(&self) -> bool {
        false
    }

    /// Whether a session Grace hasn't read yet is one of the person's own,
    /// rather than one the tool runs on the side.
    fn wanted(&self, _session: &SessionRef) -> Result<bool> {
        Ok(true)
    }

    /// Streams a session from `state` (None = from the start) and calls `sink`
    /// for every event and context change, in order.
    fn parse(
        &self,
        session: &SessionRef,
        state: Option<ParseState>,
        redactor: &Redactor,
        sink: &mut dyn FnMut(Parsed) -> Result<()>,
    ) -> Result<ParseOutcome>;
}
