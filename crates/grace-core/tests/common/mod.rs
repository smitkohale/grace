//! Made-up sessions for the Where you left off tests, stored as the reader
//! would have stored them.

#![allow(dead_code)]

use grace_core::adapters::{
    EditRef, ParseOutcome, ParseState, ParseStats, Parsed, SessionRef, TaskItem,
};
use grace_core::resume::{self, Card};
use grace_core::store::{SessionQuery, Store};
use grace_core::{Boundary, BoundaryKind, Event, EventKind, TaskStatus, ToolId, timefmt};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

pub const NOW: &str = "2026-12-17T12:00:00.000Z";
/// Where today starts. The app sends local midnight.
pub const TODAY: &str = "2026-12-17T00:00:00.000Z";
pub const SECRET: &str = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";

pub fn ms(at: &str) -> i64 {
    timefmt::parse_rfc3339_ms(at).unwrap()
}

/// One made-up session, as the reader would have stored it.
#[derive(Default)]
pub struct Spec<'a> {
    pub id: &'a str,
    /// The transcript's file name, when it isn't the session's ID.
    pub file: Option<&'a str>,
    pub started: &'a str,
    pub ended: &'a str,
    /// Each prompt's words and line. Prompt N is turn N.
    pub prompts: &'a [(&'a str, u64)],
    /// The session's task list as it was left: words, status and line.
    pub tasks: &'a [(&'a str, TaskStatus, u64)],
    /// Each edit's file, relative to the project or absolute, and line.
    pub edits: &'a [(&'a str, u64)],
    /// Context changes: kind, line and when.
    pub boundaries: &'a [(BoundaryKind, u64, &'a str)],
}

pub struct Fixture {
    pub dir: tempfile::TempDir,
    pub store: Store,
}

impl Fixture {
    pub fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("grace home").join("grace.db")).unwrap();
        Fixture { dir, store }
    }

    pub fn project(&self, name: &str) -> PathBuf {
        let folder = self.dir.path().join("Projects").join(name);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Stores a session and returns its reference.
    pub fn session(&mut self, project: &Path, spec: Spec<'_>) -> i64 {
        let source_file = self.write(project, spec);
        self.store
            .list_sessions(&SessionQuery {
                limit: 10_000,
                ..SessionQuery::default()
            })
            .unwrap()
            .into_iter()
            .find(|row| row.source_file == source_file)
            .unwrap()
            .id
    }

    /// Stores a session and returns its transcript's path.
    pub fn write(&mut self, project: &Path, spec: Spec<'_>) -> String {
        let source = SessionRef {
            tool: ToolId::ClaudeCode,
            session_id: spec.id.into(),
            path: self
                .dir
                .path()
                .join("transcripts")
                .join(format!("{}.jsonl", spec.file.unwrap_or(spec.id))),
            size: 1,
            mtime_ms: Some(1),
        };
        let source_file = source.path.to_string_lossy().into_owned();
        self.store
            .write_session(&source, None, false, |writer, _| {
                for (index, (text, line)) in spec.prompts.iter().enumerate() {
                    writer.push(Parsed::Event(Event {
                        seq: index as u64,
                        kind: EventKind::UserMessage,
                        label: "user/prompt".into(),
                        line_no: *line,
                        turn: Some(index as u32 + 1),
                        timestamp: Some(spec.ended.into()),
                        uuid: None,
                        parent_uuid: None,
                        model: None,
                        summary: (*text).into(),
                        detail: json!({ "meta": false }),
                    }))?;
                }
                if !spec.tasks.is_empty() {
                    let tasks = spec.tasks.iter().map(|(text, status, line)| TaskItem {
                        text: (*text).into(),
                        status: *status,
                        line_no: *line,
                        turn: Some(1),
                        timestamp: Some(spec.ended.into()),
                        key: None,
                    });
                    writer.push(Parsed::Tasks(tasks.collect()))?;
                }
                for (file, line) in spec.edits {
                    writer.push(Parsed::Edit(EditRef {
                        path: project.join(file).display().to_string(),
                        line_no: *line,
                        turn: Some(1),
                        timestamp: Some(spec.ended.into()),
                    }))?;
                }
                for (kind, line, at) in spec.boundaries {
                    writer.push(Parsed::Boundary(Boundary {
                        kind: *kind,
                        event_seq: 0,
                        line_no: *line,
                        timestamp: Some((*at).into()),
                        detail: json!({}),
                    }))?;
                }
                let mut state = ParseState::new(spec.id);
                state.seq = spec.prompts.len() as u64;
                state.info.project_path = Some(project.display().to_string());
                state.info.started_at = Some(spec.started.into());
                state.info.last_active_at = Some(spec.ended.into());
                state.info.turns = spec.prompts.len() as u32;
                state.info.last_prompt = spec.prompts.last().map(|(text, _)| (*text).into());
                Ok(ParseOutcome {
                    state,
                    stats: ParseStats::default(),
                })
            })
            .unwrap();
        source_file
    }

    pub fn home(&self) -> resume::Home {
        resume::home(&self.store, ms(NOW), ms(TODAY)).unwrap()
    }

    pub fn card(&self, name: &str) -> Card {
        self.home()
            .cards
            .into_iter()
            .find(|card| card.project.name == name)
            .unwrap()
    }
}
