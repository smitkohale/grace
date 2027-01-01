//! Reading one session file with a reader, and writing down what it found.

#![allow(dead_code)]

use grace_core::adapters::{
    Adapter, EditRef, ParseOutcome, ParseState, Parsed, SessionRef, TaskItem,
};
use grace_core::{Boundary, Event, Redactor};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Its patterns take a while to build, so all reads share one.
static REDACTOR: LazyLock<Redactor> = LazyLock::new(Redactor::default);

/// A made-up sample: `tests/fixtures/<tool>/<name>`.
pub fn fixture(tool: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(tool)
        .join(name)
}

pub struct Run {
    pub events: Vec<Event>,
    pub boundaries: Vec<Boundary>,
    /// The session's task list after each update.
    pub tasks: Vec<Vec<TaskItem>>,
    pub edits: Vec<EditRef>,
    pub outcome: ParseOutcome,
}

pub fn session_ref(adapter: &dyn Adapter, path: &Path) -> SessionRef {
    let meta = fs::metadata(path).unwrap();
    SessionRef {
        tool: adapter.tool(),
        session_id: path.file_stem().unwrap().to_string_lossy().into_owned(),
        path: path.to_path_buf(),
        size: meta.len(),
        mtime_ms: None,
    }
}

/// Reads `path`, carrying on from `state` when there is one.
pub fn read(adapter: &dyn Adapter, path: &Path, state: Option<ParseState>) -> Run {
    let (mut events, mut boundaries) = (Vec::new(), Vec::new());
    let (mut tasks, mut edits) = (Vec::new(), Vec::new());
    let mut sink = |item: Parsed| -> anyhow::Result<()> {
        match item {
            Parsed::Event(event) => events.push(event),
            Parsed::Boundary(boundary) => boundaries.push(boundary),
            Parsed::Blob(_) | Parsed::Words { .. } => {}
            Parsed::Tasks(list) => tasks.push(list),
            Parsed::Edit(edit) => edits.push(edit),
        }
        Ok(())
    };
    let outcome = adapter
        .parse(&session_ref(adapter, path), state, &REDACTOR, &mut sink)
        .unwrap();
    Run {
        events,
        boundaries,
        tasks,
        edits,
        outcome,
    }
}

pub fn write_temp(dir: &Path, name: &str, lines: &[&str]) -> PathBuf {
    let path = dir.join(name);
    let mut text = lines.join("\n");
    text.push('\n');
    fs::write(&path, text).unwrap();
    path
}

/// A readable dump for snapshots: context changes, events, then session info.
pub fn render(run: &Run) -> String {
    let mut out = String::new();
    for b in &run.boundaries {
        out += &format!(
            "boundary {:<13} seq {:>2} line {:>2} {}\n",
            b.kind.as_str(),
            b.event_seq,
            b.line_no,
            b.detail
        );
    }
    for e in &run.events {
        let turn = e.turn.map_or_else(|| "-".to_string(), |t| t.to_string());
        out += &format!(
            "{:>2} L{:<2} t{:<2} {:<17} {:<34} {}\n",
            e.seq,
            e.line_no,
            turn,
            e.kind.as_str(),
            e.label,
            e.summary
        );
    }
    let info = &run.outcome.state.info;
    out += &format!(
        "info: title={:?} turns={} compactions={} models={:?}\n",
        info.title, info.turns, info.compactions, info.models
    );
    out += &format!(
        "info: version={:?} entrypoint={:?} branch={:?} project={:?}\n",
        info.version, info.entrypoint, info.git_branch, info.project_path
    );
    out += &format!(
        "info: started={:?} last={:?}\n",
        info.started_at, info.last_active_at
    );
    out += &format!(
        "info: first_prompt={:?} last_prompt={:?}\n",
        info.first_prompt, info.last_prompt
    );
    let stats = &run.outcome.stats;
    out += &format!(
        "stats: lines={} bad={} ignored={} unknown={:?}\n",
        stats.lines, stats.bad_lines, stats.ignored, stats.unknown
    );
    out
}
