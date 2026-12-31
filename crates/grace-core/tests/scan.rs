//! Scanning real files: skipping, incremental reads, resets and removals.

use grace_core::adapters::{
    Adapter, ClaudeCode, Codex, Discovered, ParseOutcome, ParseState, Parsed, SessionRef,
};
use grace_core::incidents;
use grace_core::scan::{ScanReport, scan};
use grace_core::store::{SessionQuery, SessionRow, Store};
use grace_core::{Redactor, ToolId};
use serde_json::json;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

fn fixture_text(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/claude_code")
        .join(name);
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

struct Setup {
    _dir: tempfile::TempDir,
    root: PathBuf,
    file: PathBuf,
    store: Store,
}

fn setup() -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let project = root.join("C--Users-Test-User-Projects-Maple---Moss");
    fs::create_dir_all(&project).unwrap();
    let file = project.join("11111111-1111-4111-8111-111111111111.jsonl");
    let store = Store::open(&dir.path().join("grace home").join("grace.db")).unwrap();
    Setup {
        _dir: dir,
        root,
        file,
        store,
    }
}

impl Setup {
    fn scan(&mut self) -> ScanReport {
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(self.root.clone()))];
        scan(
            &mut self.store,
            &adapters,
            &Redactor::default(),
            &mut |_| {},
        )
        .unwrap()
    }

    /// A scan with nothing to report.
    fn run(&mut self) -> ScanReport {
        let report = self.scan();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.unread.is_empty(), "{:?}", report.unread);
        report
    }

    fn event_count(&self) -> u64 {
        self.store.list_sessions(&SessionQuery::default()).unwrap()[0].event_count
    }
}

fn first_lines(text: &str, count: usize) -> String {
    text.lines()
        .take(count)
        .map(|line| format!("{line}\n"))
        .collect()
}

/// Claude Code's reader, except that it crashes on one session, the way a
/// reader bug meeting an unexpected transcript would.
struct CrashesOn {
    inner: ClaudeCode,
    bad: PathBuf,
}

impl Adapter for CrashesOn {
    fn tool(&self) -> ToolId {
        self.inner.tool()
    }

    fn parser_version(&self) -> u32 {
        self.inner.parser_version()
    }

    fn discover(&self) -> Discovered {
        self.inner.discover()
    }

    fn parse(
        &self,
        session: &SessionRef,
        state: Option<ParseState>,
        redactor: &Redactor,
        sink: &mut dyn FnMut(Parsed) -> anyhow::Result<()>,
    ) -> anyhow::Result<ParseOutcome> {
        if session.path == self.bad {
            panic!("a reader bug");
        }
        self.inner.parse(session, state, redactor, sink)
    }
}

#[test]
fn a_session_that_crashes_the_reader_is_reported_and_the_rest_are_read() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    let bad = s
        .file
        .with_file_name("22222222-2222-4222-8222-222222222222.jsonl");
    fs::write(&bad, fixture_text("basic.jsonl")).unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(CrashesOn {
        inner: ClaudeCode::new(s.root.clone()),
        bad: bad.clone(),
    })];

    let report = scan(&mut s.store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
    assert_eq!((report.sessions_found, report.parsed), (2, 1));
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(report.errors[0].contains("22222222"), "{:?}", report.errors);
    assert!(
        report.errors[0].contains("a reader bug"),
        "{:?}",
        report.errors
    );
    // The store still works, and holds the session that was read.
    let sessions = s.store.list_sessions(&SessionQuery::default()).unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].event_count, 17);
}

#[test]
fn a_tool_whose_sessions_cannot_be_listed_is_named_and_loses_none() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    s.run();
    // Something's there, but it can't be listed.
    fs::remove_dir_all(&s.root).unwrap();
    fs::write(&s.root, "not a folder").unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(s.root.clone()))];

    let report = scan(&mut s.store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
    assert_eq!(report.unread.len(), 1, "{:?}", report.unread);
    assert_eq!(report.unread[0].tool, ToolId::ClaudeCode);
    assert!(
        report.unread[0].why.contains("couldn't list"),
        "{:?}",
        report.unread
    );
    // It isn't one bad session among good ones.
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let sessions = s.store.list_sessions(&SessionQuery::default()).unwrap();
    assert_eq!(sessions.len(), 1, "what was read before is kept");
}

#[test]
fn a_missing_sessions_folder_is_named_and_loses_none() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    s.run();
    // As when the drive it's on isn't there.
    let away = s.root.with_file_name("away");
    fs::rename(&s.root, &away).unwrap();

    let report = s.scan();
    assert_eq!(report.unread.len(), 1, "{:?}", report.unread);
    assert_eq!(report.unread[0].tool, ToolId::ClaudeCode);
    let folder = s.root.display().to_string();
    assert!(
        report.unread[0].why.contains(&folder),
        "{:?}",
        report.unread
    );
    assert_eq!(report.removed, 0);
    assert_eq!(s.event_count(), 17, "what was read before is kept");

    // Back again: the same session, not a second one.
    fs::rename(&away, &s.root).unwrap();
    let back = s.run();
    assert_eq!((back.sessions_found, back.skipped, back.removed), (1, 1, 0));
}

#[test]
fn someone_without_the_tool_hears_nothing_about_its_folder() {
    let mut s = setup();
    fs::remove_dir_all(&s.root).unwrap();
    let report = s.run();
    assert_eq!(report.sessions_found, 0);
}

#[test]
fn a_project_folder_that_cannot_be_listed_keeps_its_sessions() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    let other = s.root.join("C--Users-Test-User-Projects-Other");
    fs::create_dir_all(&other).unwrap();
    let gone = other.join("22222222-2222-4222-8222-222222222222.jsonl");
    fs::write(&gone, fixture_text("basic.jsonl")).unwrap();
    s.run();

    fs::remove_file(&gone).unwrap();
    let project = s.file.parent().unwrap().to_path_buf();
    let locked = Locked::new(&project);
    let report = s.scan();
    assert_eq!(report.unread.len(), 1, "{:?}", report.unread);
    assert!(
        report.unread[0]
            .why
            .contains(&project.display().to_string()),
        "{:?}",
        report.unread
    );
    // The folder that could be listed says its session is gone.
    assert_eq!((report.sessions_found, report.removed), (0, 1));
    assert_eq!(s.event_count(), 17, "what was read before is kept");

    drop(locked);
    let back = s.run();
    assert_eq!((back.sessions_found, back.skipped, back.removed), (1, 1, 0));
}

/// A folder nobody may list, until this is dropped.
struct Locked(PathBuf);

impl Locked {
    fn new(folder: &Path) -> Self {
        Self::set(folder, true);
        assert!(fs::read_dir(folder).is_err(), "still listable");
        Self(folder.to_path_buf())
    }

    #[cfg(windows)]
    fn set(folder: &Path, locked: bool) {
        // S-1-1-0 is Everyone, whatever Windows' language.
        let change: &[&str] = match locked {
            true => &["/deny", "*S-1-1-0:(RD)"],
            false => &["/remove:d", "*S-1-1-0"],
        };
        let done = std::process::Command::new("icacls")
            .arg(folder)
            .args(change)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    #[cfg(unix)]
    fn set(folder: &Path, locked: bool) {
        use std::os::unix::fs::PermissionsExt;
        let mode = if locked { 0o300 } else { 0o700 };
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        Self::set(&self.0, false);
    }
}

#[test]
fn rescan_skips_unchanged() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    let first = s.run();
    assert_eq!(
        (first.sessions_found, first.parsed, first.skipped),
        (1, 1, 0)
    );
    assert_eq!(first.events_added, 17);
    let second = s.run();
    assert_eq!(
        (second.parsed, second.skipped, second.events_added),
        (0, 1, 0)
    );
    assert_eq!(s.event_count(), 17);
}

#[test]
fn rescan_after_append_is_incremental() {
    let mut s = setup();
    let full = fixture_text("basic.jsonl");
    fs::write(&s.file, first_lines(&full, 9)).unwrap();
    assert_eq!(s.run().events_added, 12);

    let rest: String = full
        .lines()
        .skip(9)
        .map(|line| format!("{line}\n"))
        .collect();
    fs::OpenOptions::new()
        .append(true)
        .open(&s.file)
        .unwrap()
        .write_all(rest.as_bytes())
        .unwrap();
    assert_eq!(s.run().events_added, 5);
    assert_eq!(s.event_count(), 17);

    let id = s.store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    let detail = s.store.session_detail(id, None, 100).unwrap().unwrap();
    let seqs: Vec<u64> = detail.events.iter().map(|e| e.seq).collect();
    assert_eq!(seqs, (0..17).collect::<Vec<_>>());
    assert_eq!(detail.boundaries.len(), 1, "one session start, not two");
    assert_eq!(
        detail.session.title.as_deref(),
        Some("Fix the sprite sheet")
    );
}

#[test]
fn truncated_file_resets_session() {
    let mut s = setup();
    let full = fixture_text("basic.jsonl");
    fs::write(&s.file, &full).unwrap();
    s.run();
    fs::write(&s.file, first_lines(&full, 3)).unwrap();
    s.run();
    assert_eq!(s.event_count(), 4);
}

#[test]
fn replaced_file_is_rescanned_from_the_start() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    s.run();
    // Different content, larger than before: must not resume mid-file.
    let replacement = fixture_text("compaction.jsonl").repeat(3);
    fs::write(&s.file, replacement).unwrap();
    s.run();
    let row = &s.store.list_sessions(&SessionQuery::default()).unwrap()[0];
    assert_eq!(row.title.as_deref(), Some("Build the level editor"));
    assert_eq!(row.event_count, 21);
}

#[test]
fn removed_file_removes_session() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    s.run();
    fs::remove_file(&s.file).unwrap();
    let report = s.run();
    assert_eq!(report.removed, 1);
    assert!(
        s.store
            .list_sessions(&SessionQuery::default())
            .unwrap()
            .is_empty()
    );
}

/// A project without sessions, such as the folder a project was moved out of,
/// isn't one to list, not even until the next scan.
#[test]
fn a_project_its_sessions_left_is_gone_after_that_scan() {
    let mut s = setup();
    let prompt = |cwd: &str, minute: u32| {
        let line = json!({
            "type": "user",
            "message": { "role": "user", "content": "Water the tea" },
            "origin": { "kind": "human" },
            "cwd": cwd,
            "timestamp": format!("2026-12-17T10:{minute:02}:00.000Z"),
        });
        format!("{line}\n")
    };
    let folders = |s: &Setup| -> Vec<String> {
        let projects = s.store.list_projects().unwrap();
        projects.into_iter().map(|project| project.path).collect()
    };
    let before = prompt(r"C:\Users\Test User\OneDrive\Tea", 0);
    fs::write(&s.file, &before).unwrap();
    s.run();
    assert_eq!(folders(&s), [r"C:\Users\Test User\OneDrive\Tea"]);

    fs::write(&s.file, before + &prompt(r"C:\dev\tea", 1)).unwrap();
    s.run();
    assert_eq!(folders(&s), [r"C:\dev\tea"]);
}

/// The Claude Code adapter with a chosen parser version.
struct Versioned(ClaudeCode, u32);

impl Adapter for Versioned {
    fn tool(&self) -> ToolId {
        self.0.tool()
    }
    fn parser_version(&self) -> u32 {
        self.1
    }
    fn discover(&self) -> Discovered {
        self.0.discover()
    }
    fn parse(
        &self,
        session: &SessionRef,
        state: Option<ParseState>,
        redactor: &Redactor,
        sink: &mut dyn FnMut(Parsed) -> anyhow::Result<()>,
    ) -> anyhow::Result<ParseOutcome> {
        let mut outcome = self.0.parse(session, state, redactor, sink)?;
        outcome.state.parser_version = self.1;
        Ok(outcome)
    }
}

/// Claude Code's reader, in a scan that another one overtakes: that one reads
/// the session after this one has looked at what's stored.
struct Overtaken {
    inner: ClaudeCode,
    root: PathBuf,
    database: PathBuf,
}

impl Adapter for Overtaken {
    fn tool(&self) -> ToolId {
        self.inner.tool()
    }
    fn parser_version(&self) -> u32 {
        let other: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(self.root.clone()))];
        let mut store = Store::open(&self.database).unwrap();
        let report = scan(&mut store, &other, &Redactor::default(), &mut |_| {}).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        self.inner.parser_version()
    }
    fn discover(&self) -> Discovered {
        self.inner.discover()
    }
    fn parse(
        &self,
        session: &SessionRef,
        state: Option<ParseState>,
        redactor: &Redactor,
        sink: &mut dyn FnMut(Parsed) -> anyhow::Result<()>,
    ) -> anyhow::Result<ParseOutcome> {
        self.inner.parse(session, state, redactor, sink)
    }
}

/// The desktop app's own check and its window can read the same new lines.
#[test]
fn a_session_that_two_scans_read_at_once_is_saved_once() {
    let mut s = setup();
    let text = fixture_text("compaction.jsonl");
    let mut both = |text: &str| {
        fs::write(&s.file, text).unwrap();
        let overtaken = Overtaken {
            inner: ClaudeCode::new(s.root.clone()),
            root: s.root.clone(),
            database: s._dir.path().join("grace home/grace.db"),
        };
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(overtaken)];
        let report = scan(&mut s.store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        let session = s.store.list_sessions(&SessionQuery::default()).unwrap()[0].clone();
        let detail = s
            .store
            .session_detail(session.id, None, 100)
            .unwrap()
            .unwrap();
        let events = detail.events.len() as u64;
        assert_eq!(session.event_count, events);
        (detail.boundaries.len(), events)
    };
    // New, and then longer.
    let lines = text.lines().count();
    assert_eq!(both(&first_lines(&text, 2)).0, 1);
    assert_eq!(both(&first_lines(&text, lines)), (2, 7));
}

#[test]
fn parser_upgrade_rereads_sessions() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    let run = |s: &mut Setup, version: u32| {
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(Versioned(
            ClaudeCode::new(s.root.clone()),
            version,
        ))];
        scan(&mut s.store, &adapters, &Redactor::default(), &mut |_| {}).unwrap()
    };
    assert_eq!(run(&mut s, 1).parsed, 1);
    assert_eq!(run(&mut s, 1).skipped, 1);
    let upgraded = run(&mut s, 2);
    assert_eq!((upgraded.parsed, upgraded.events_added), (1, 17));
    assert_eq!(s.event_count(), 17, "re-read from the start, not appended");
}

/// Parser v3 stores where each tool call's line starts, so sessions read by
/// version 2 must be read again.
#[test]
fn older_parser_state_is_reparsed() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    let old: Vec<Box<dyn Adapter>> = vec![Box::new(Versioned(ClaudeCode::new(s.root.clone()), 2))];
    scan(&mut s.store, &old, &Redactor::default(), &mut |_| {}).unwrap();
    let report = s.run();
    assert_eq!((report.parsed, report.skipped), (1, 0));
    assert_eq!(s.event_count(), 17, "re-read from the start, not appended");
}

/// Before version 5, two scans that ran at once could save a session twice
/// (see above). Reading every session again puts that right.
#[test]
fn a_session_that_an_older_grace_saved_twice_is_put_right() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("compaction.jsonl")).unwrap();
    let old: Vec<Box<dyn Adapter>> = vec![Box::new(Versioned(ClaudeCode::new(s.root.clone()), 4))];
    scan(&mut s.store, &old, &Redactor::default(), &mut |_| {}).unwrap();
    let once = s.event_count();
    let database = s._dir.path().join("grace home/grace.db");
    rusqlite::Connection::open(database)
        .unwrap()
        .execute_batch(
            "INSERT INTO events (session_ref, seq, kind, label, line_no, turn, summary)
                 SELECT session_ref, seq + 1000, kind, label, line_no, turn, summary FROM events;
             UPDATE sessions SET event_count = 2 * event_count;",
        )
        .unwrap();
    assert_eq!(s.event_count(), 2 * once);

    s.run();
    assert_eq!(s.event_count(), once);
    let session = s.store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    let detail = s.store.session_detail(session, None, 100).unwrap().unwrap();
    assert_eq!(detail.events.len() as u64, once);
}

#[test]
fn unknown_types_are_recorded_as_drift() {
    let mut s = setup();
    fs::write(&s.file, fixture_text("basic.jsonl")).unwrap();
    let report = s.run();
    assert_eq!(report.unknown.get("future-thing"), Some(&1));
    let drift = s.store.drift().unwrap();
    assert_eq!(drift.len(), 1);
    assert_eq!(
        (drift[0].label.as_str(), drift[0].version.as_str()),
        ("future-thing", "2.1.330")
    );
}

const CHAT: &str = "01a2c000-0000-7000-8000-000000000001";
const OTHER_CHAT: &str = "01a2c000-0000-7000-8000-000000000002";

/// Codex's folder, next to Claude Code's.
struct CodexSetup {
    claude: Setup,
    home: PathBuf,
}

impl CodexSetup {
    fn new() -> Self {
        let claude = setup();
        let home = claude.root.with_file_name("codex");
        fs::create_dir_all(home.join("sessions/2026/12/29")).unwrap();
        Self { claude, home }
    }

    fn file(&self, id: &str) -> PathBuf {
        let day = self.home.join("sessions/2026/12/29");
        day.join(format!("rollout-2026-12-29T14-30-00-{id}.jsonl"))
    }

    /// Moves a chat to where Codex keeps archived ones.
    fn archive(&self, id: &str) -> PathBuf {
        let archive = self.home.join("archived_sessions");
        fs::create_dir_all(&archive).unwrap();
        let to = archive.join(self.file(id).file_name().unwrap());
        fs::rename(self.file(id), &to).unwrap();
        to
    }

    /// A scan of both tools that reads everything it finds.
    fn run(&mut self) -> ScanReport {
        let report = self.scan();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert!(report.unread.is_empty(), "{:?}", report.unread);
        report
    }

    fn scan(&mut self) -> ScanReport {
        let adapters: Vec<Box<dyn Adapter>> = vec![
            Box::new(ClaudeCode::new(self.claude.root.clone())),
            Box::new(Codex::new(self.home.clone())),
        ];
        let store = &mut self.claude.store;
        scan(store, &adapters, &Redactor::default(), &mut |_| {}).unwrap()
    }

    fn sessions(&self) -> Vec<SessionRow> {
        let store = &self.claude.store;
        store.list_sessions(&SessionQuery::default()).unwrap()
    }
}

fn codex_sample(name: &str) -> String {
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/codex");
    let text = fs::read_to_string(samples.join(name)).unwrap();
    text.replace("\r\n", "\n")
}

/// The first line of a chat in `folder`, with `extra` fields.
fn codex_header(folder: &str, extra: serde_json::Value) -> String {
    let mut header = json!({ "cwd": folder, "cli_version": "0.180.0", "source": "vscode" });
    header
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let line = json!({
        "timestamp": "2026-12-29T09:00:00.000Z", "type": "session_meta", "payload": header,
    });
    format!("{line}\n")
}

#[test]
fn chats_codex_runs_on_the_side_are_left_out() {
    let mut s = CodexSetup::new();
    fs::write(s.file(CHAT), codex_sample("items.jsonl")).unwrap();
    let side = codex_header(r"c:\Maple", json!({ "thread_source": "guardian_review" }));
    fs::write(s.file(OTHER_CHAT), side).unwrap();
    for skipped in [0, 1] {
        let report = s.run();
        assert_eq!((report.sessions_found, report.skipped), (1, skipped));
        let ids: Vec<String> = s.sessions().into_iter().map(|row| row.session_id).collect();
        assert_eq!(ids, [CHAT]);
    }
}

#[test]
fn a_codex_chat_counts_once_its_first_line_is_whole() {
    let mut s = CodexSetup::new();
    let text = codex_sample("items.jsonl");
    fs::write(s.file(CHAT), &text[..200]).unwrap();
    assert_eq!(s.run().sessions_found, 0);
    assert!(s.sessions().is_empty());

    fs::write(s.file(CHAT), &text).unwrap();
    assert_eq!(s.run().sessions_found, 1);
    assert_eq!(s.sessions()[0].event_count, 23);
}

#[test]
fn an_archived_codex_chat_stays_the_same_session() {
    let mut s = CodexSetup::new();
    let project = s.home.with_file_name("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    let keep = "version = 1\n[[rules]]\nid = \"R1\"\ntext = \"Use pnpm, never npm.\"\n";
    fs::write(project.join(".grace/keep.toml"), keep).unwrap();
    let prompt = json!({
        "timestamp": "2026-12-29T09:00:01.000Z", "type": "event_msg",
        "payload": { "type": "user_message", "message": "Install it" },
    });
    let header = codex_header(&project.display().to_string(), json!({}));
    fs::write(s.file(CHAT), format!("{header}{prompt}\n")).unwrap();
    s.run();
    let before = s.sessions().remove(0);
    let store = &mut s.claude.store;
    let incident = incidents::flag(store, before.id, 1, "R1", None).unwrap();

    let archived = s.archive(CHAT).display().to_string();
    let report = s.run();
    assert_eq!((report.parsed, report.skipped, report.removed), (0, 1, 0));
    let after = s.sessions().remove(0);
    assert_eq!((after.id, after.source_file), (before.id, archived.clone()));
    // What Grace found in it still leads to its lines.
    let detail = incidents::detail(&s.claude.store, incident)
        .unwrap()
        .unwrap();
    assert_eq!(detail.source_file, archived);
    assert_eq!(detail.session_ref, Some(before.id));
}

#[test]
fn a_compressed_codex_chat_keeps_what_was_read() {
    let mut s = CodexSetup::new();
    fs::write(s.file(CHAT), codex_sample("items.jsonl")).unwrap();
    s.run();
    let compressed = s.file(CHAT).with_extension("jsonl.zst");
    fs::rename(s.file(CHAT), &compressed).unwrap();
    let report = s.run();
    assert_eq!((report.sessions_found, report.removed), (0, 0));
    assert_eq!(s.sessions()[0].event_count, 23);

    fs::remove_file(&compressed).unwrap();
    assert_eq!(s.run().removed, 1);
}

#[test]
fn a_codex_folder_that_is_away_loses_no_chat() {
    let mut s = CodexSetup::new();
    fs::write(s.file(CHAT), codex_sample("items.jsonl")).unwrap();
    s.run();
    s.archive(CHAT);
    fs::write(s.file(OTHER_CHAT), codex_sample("direct.jsonl")).unwrap();
    s.run();
    let away = s.home.with_file_name("away");
    fs::rename(&s.home, &away).unwrap();

    let report = s.scan();
    assert_eq!(report.removed, 0);
    assert_eq!(report.unread.len(), 2, "{:?}", report.unread);
    assert_eq!(s.sessions().len(), 2);

    fs::rename(&away, &s.home).unwrap();
    assert_eq!(s.run().skipped, 2);
}

#[test]
fn both_tools_share_a_project_however_they_spell_its_folder() {
    let folder = r"C:\Users\Test User\Projects\Maple & Moss";
    let paths = |s: &CodexSetup| -> Vec<String> {
        let projects = s.claude.store.list_projects().unwrap();
        projects.into_iter().map(|project| project.path).collect()
    };
    let mut s = CodexSetup::new();
    // Codex in VS Code writes `c:\`.
    fs::write(s.file(CHAT), codex_sample("items.jsonl")).unwrap();
    s.run();
    assert_eq!(paths(&s), [folder]);

    fs::write(&s.claude.file, fixture_text("basic.jsonl")).unwrap();
    s.run();
    assert_eq!(paths(&s), [folder]);
    let rows = s.sessions();
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .all(|row| row.project_path.as_deref() == Some(folder))
    );
}
