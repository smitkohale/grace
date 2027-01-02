//! The Scoreboard (spec §8.10): how well each AI kept the rules, by tool,
//! model and version, from made-up sessions.

use grace_core::ToolId;
use grace_core::scoreboard::{self, ENOUGH, Measure, Of, Row, Scope, Scoreboard, UNKNOWN};
use grace_core::store::Store;
use grace_core::timefmt::parse_rfc3339_ms;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const NOW: &str = "2027-01-02T12:00:00.000Z";
const OPUS: &str = "claude-opus-5-5";
const SONNET: &str = "claude-sonnet-5-5";

struct Setup {
    dir: tempfile::TempDir,
    store: Store,
    /// For what a scan would have written.
    db: Connection,
}

/// One line of a made-up session, and the event it became.
#[derive(Clone, Copy)]
struct Line<'a> {
    kind: &'a str,
    turn: u32,
    model: Option<&'a str>,
    version: &'a str,
}

fn line<'a>(kind: &'a str, turn: u32, model: &'a str, version: &'a str) -> Line<'a> {
    Line {
        kind,
        turn,
        model: (!model.is_empty()).then_some(model),
        version,
    }
}

struct Spec<'a> {
    tool: &'a str,
    id: i64,
    project: &'a str,
    day: &'a str,
    /// What the store keeps: the last one for Claude Code, the first for Codex.
    version: &'a str,
    app: &'a str,
    lines: &'a [Line<'a>],
    /// Context changes: kind, line.
    changes: &'a [(&'a str, usize)],
}

impl Default for Spec<'_> {
    fn default() -> Self {
        Spec {
            tool: "claude_code",
            id: 1,
            project: "/maple",
            day: "2026-12-20",
            version: "2.1.330",
            app: "cli",
            lines: &[],
            changes: &[("session_start", 1)],
        }
    }
}

fn of(count: u64, total: u64) -> Of {
    Of { count, total }
}

fn at(day: &str, line: usize) -> String {
    format!("{day}T10:{:02}:00.000Z", line)
}

impl Setup {
    fn new() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("grace.db");
        let store = Store::open(&path).unwrap();
        let db = Connection::open(path).unwrap();
        db.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        Setup { dir, store, db }
    }

    fn file(&self, id: i64) -> PathBuf {
        self.dir.path().join(format!("s{id}.jsonl"))
    }

    /// Stores a session, and writes its transcript: a line for each event.
    fn session(&self, spec: Spec) {
        let Spec { id, day, lines, .. } = spec;
        let mut models: Vec<&str> = Vec::new();
        for model in lines.iter().filter_map(|line| line.model) {
            if !models.contains(&model) {
                models.push(model);
            }
        }
        self.db
            .execute(
                "INSERT OR IGNORE INTO projects (path, name) VALUES (?1, ?1)",
                [spec.project],
            )
            .unwrap();
        self.db
            .execute(
                "INSERT INTO sessions (id, tool, session_id, source_file, project_id, version,
                     entrypoint, models, started_at, last_active_at, turns)
                 VALUES (?1, ?2, 's' || ?1, ?3, (SELECT id FROM projects WHERE path = ?4),
                     ?5, ?6, ?7, ?8, ?9, 2)",
                params![
                    id,
                    spec.tool,
                    self.file(id).display().to_string(),
                    spec.project,
                    spec.version,
                    spec.app,
                    json!(models).to_string(),
                    at(day, 1),
                    at(day, lines.len().max(1)),
                ],
            )
            .unwrap();
        let mut text = String::new();
        for (index, line) in lines.iter().enumerate() {
            let has_offset = ["user_message", "tool_call", "tool_result"].contains(&line.kind);
            let detail = match has_offset {
                true => json!({ "offset": text.len() }),
                false => json!({ "request_id": format!("r{index}") }),
            };
            let label = match line.kind {
                "request_snapshot" => "api-request",
                kind => kind,
            };
            self.db
                .execute(
                    "INSERT INTO events (session_ref, seq, kind, label, line_no, turn, ts, model, summary, detail)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, '', ?9)",
                    params![
                        id,
                        index as i64,
                        line.kind,
                        label,
                        index as i64 + 1,
                        line.turn,
                        at(day, index + 1),
                        line.model,
                        detail.to_string()
                    ],
                )
                .unwrap();
            text += &format!("{}\n", json!({ "type": "x", "version": line.version }));
        }
        fs::write(self.file(id), text).unwrap();
        for (idx, (kind, line)) in spec.changes.iter().enumerate() {
            self.db
                .execute(
                    "INSERT INTO boundaries (session_ref, idx, kind, event_seq, line_no, ts)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        id,
                        idx as i64,
                        kind,
                        *line as i64 - 1,
                        *line as i64,
                        at(day, *line)
                    ],
                )
                .unwrap();
        }
    }

    /// A short session where one model worked.
    fn plain(&self, id: i64, tool: &str, model: &str, version: &str) {
        self.session(Spec {
            id,
            tool,
            version,
            lines: &[
                line("user_message", 1, "", version),
                line("request_snapshot", 1, model, version),
                line("tool_call", 1, model, version),
            ],
            ..Spec::default()
        });
    }

    /// What became of R1, R2, … after a context change, by the request there.
    fn checked(&self, id: i64, change: i64, request: i64, statuses: &[&str]) {
        for (n, status) in statuses.iter().enumerate() {
            self.db
                .execute(
                    "INSERT INTO rule_deliveries (session_ref, boundary_idx, rule_id, status, line_no, checked_at)
                     VALUES (?1, ?2, 'R' || ?3, ?4, ?5, '')",
                    params![id, change, n as i64 + 1, status, request],
                )
                .unwrap();
        }
    }

    /// A check on R1 that was on all along, and how far it has judged.
    fn watch(&self, project: &str, sessions: &[i64]) {
        self.db
            .execute(
                "INSERT INTO check_periods (project_path, rule_id, check_json, block, from_ms)
                 VALUES (?1, 'R1', '{}', 0, 0)",
                [project],
            )
            .unwrap();
        for id in sessions {
            self.db
                .execute(
                    "INSERT INTO check_progress (session_ref, checked_seq) VALUES (?1, 99)",
                    [id],
                )
                .unwrap();
        }
    }

    fn broke(&self, id: i64, rule: &str, line: i64, found_by: &str) {
        self.db
            .execute(
                "INSERT OR IGNORE INTO incidents
                     (project_path, session_ref, session_id, source_file, rule_id, rule_text, opened_at, tool)
                 SELECT p.path, s.id, s.session_id, s.source_file, ?2, '', '', s.tool
                 FROM sessions s JOIN projects p ON p.id = s.project_id WHERE s.id = ?1",
                params![id, rule],
            )
            .unwrap();
        self.db
            .execute(
                "INSERT INTO breaks (incident_id, found_by, seq, line_no, turn, ts, verdict, verdict_json, recorded_at)
                 SELECT i.id, ?4, e.seq, e.line_no, e.turn, e.ts, '', '{}', ''
                 FROM incidents i JOIN events e ON e.session_ref = ?1 AND e.line_no = ?3
                 WHERE i.session_ref = ?1 AND i.rule_id = ?2",
                params![id, rule, line, found_by],
            )
            .unwrap();
    }

    /// A hand-off to `tool`, and what Grace found when she looked.
    fn handoff(&self, mark: &str, tool: &str, rules: &Value, lost: &Value) {
        self.db
            .execute(
                "INSERT INTO handoffs (mark, project_path, from_tool, from_session_id, to_tool,
                     created_at, note, rules, decisions, checked_size, lost)
                 VALUES (?1, '/maple', 'claude_code', 'before', ?2, '2026-12-20T09:00:00.000Z',
                     '', ?3, '[]', 10, ?4)",
                params![mark, tool, rules.to_string(), lost.to_string()],
            )
            .unwrap();
    }

    /// The session's first line brought this hand-off's note.
    fn brought(&self, id: i64, mark: &str) {
        self.db
            .execute(
                "INSERT INTO boundaries (session_ref, idx, kind, event_seq, line_no, ts, detail)
                 SELECT ?1, MAX(idx) + 1, 'handoff', 0, 1, MIN(ts), ?2
                 FROM boundaries WHERE session_ref = ?1",
                params![id, json!({ "mark": mark }).to_string()],
            )
            .unwrap();
    }

    fn board(&self) -> Scoreboard {
        self.board_of(&Scope::default())
    }

    fn board_of(&self, scope: &Scope) -> Scoreboard {
        scoreboard::scoreboard(&self.store, scope, parse_rfc3339_ms(NOW).unwrap()).unwrap()
    }
}

fn tool(board: &Scoreboard, tool: ToolId) -> &Row {
    board.tools.iter().find(|row| row.ai.tool == tool).unwrap()
}

fn claude(board: &Scoreboard) -> &Row {
    tool(board, ToolId::ClaudeCode)
}

fn model<'a>(row: &'a Row, name: &str) -> &'a Row {
    let mut parts = row.parts.iter();
    parts
        .find(|part| part.ai.model.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no {name} in {:?}", names(row)))
}

fn version<'a>(row: &'a Row, name: &str) -> &'a Row {
    let mut parts = row.parts.iter();
    parts
        .find(|part| part.ai.version.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no {name} in {:?}", names(row)))
}

/// The models of a tool, or the versions of a model.
fn names(row: &Row) -> Vec<&str> {
    let parts = row.parts.iter().map(|part| &part.ai);
    parts
        .map(|ai| ai.version.as_deref().or(ai.model.as_deref()).unwrap())
        .collect()
}

/// Where a measure's numbers come from: file name, line, turn and rules.
fn cited(board: &Scoreboard, measure: &Measure) -> Vec<String> {
    let spots = measure.evidence.iter();
    spots
        .map(|spot| {
            let session = &board.sessions[spot.session.unwrap()];
            format!(
                "{} {}:{}:{} {}",
                session.session_id,
                session.source_file.rsplit(['/', '\\']).next().unwrap(),
                spot.line_no.unwrap(),
                spot.turn.unwrap(),
                spot.rules.join("+")
            )
        })
        .collect()
}

#[test]
fn counts_each_measure_and_cites_every_session_behind_it() {
    let s = Setup::new();
    s.plain(1, "claude_code", OPUS, "2.1.330");
    s.plain(2, "claude_code", OPUS, "2.1.330");
    s.checked(1, 0, 2, &["reached", "lost", "not_on_record", "cut_short"]);
    s.broke(1, "R1", 3, "check");
    let board = s.board();
    let row = claude(&board);
    assert_eq!((row.score.sessions, row.ai.name), (2, "Claude Code"));
    assert_eq!(row.score.arrived.all, of(1, 3));
    assert_eq!(row.score.broke.all, of(1, 2));
    assert_eq!(row.score.lost.all, of(0, 0));
    for row in [row, model(row, OPUS), version(model(row, OPUS), "2.1.330")] {
        assert_eq!(
            cited(&board, &row.score.arrived),
            ["s1 s1.jsonl:2:1 R2+R4"],
            "{:?}",
            row.ai
        );
        // A session without a break is cited by its AI's first answer.
        assert_eq!(
            cited(&board, &row.score.broke),
            ["s2 s2.jsonl:3:1 ", "s1 s1.jsonl:3:1 R1"]
        );
    }
}

#[test]
fn an_ai_that_keeps_less_on_record_isnt_called_better() {
    let s = Setup::new();
    for id in 1..=10 {
        for (tool, id, start) in [
            ("claude_code", id, "lost"),
            ("antigravity", id + 10, "not_on_record"),
        ] {
            s.session(Spec {
                id,
                tool,
                lines: &[
                    line("user_message", 1, "", "1"),
                    line("request_snapshot", 1, OPUS, "1"),
                    line("request_snapshot", 2, OPUS, "1"),
                ],
                changes: &[("session_start", 1), ("compact", 3)],
                ..Spec::default()
            });
            s.checked(id, 0, 2, &[start]);
            s.checked(id, 1, 3, &["reached"]);
        }
    }
    let board = s.board();
    assert_eq!(claude(&board).score.arrived.fair, of(0, 10));
    let other = &tool(&board, ToolId::Antigravity).score.arrived;
    // What was seen is counted, but not that every rule arrived.
    assert_eq!((other.all, other.fair), (of(10, 10), of(0, 0)));
    assert!(!other.enough);
    assert!(board.comparisons.iter().all(|one| one.better.is_none()));
}

#[test]
fn a_break_belongs_to_the_model_that_made_the_call() {
    let s = Setup::new();
    s.session(Spec {
        lines: &[
            line("user_message", 1, "", "2.1.330"),
            line("request_snapshot", 1, OPUS, "2.1.330"),
            line("tool_call", 1, OPUS, "2.1.330"),
            line("user_message", 2, "", "2.1.330"),
            line("request_snapshot", 2, SONNET, "2.1.330"),
            line("tool_call", 2, SONNET, "2.1.330"),
        ],
        changes: &[("session_start", 1), ("compaction", 4)],
        ..Spec::default()
    });
    s.checked(1, 0, 2, &["reached"]);
    s.checked(1, 1, 5, &["lost"]);
    s.broke(1, "R1", 6, "check");
    let board = s.board();
    let row = claude(&board);
    assert_eq!((row.score.sessions, names(row)), (1, vec![OPUS, SONNET]));
    let (opus, sonnet) = (model(row, OPUS), model(row, SONNET));
    // Both worked in it, and one of them broke a rule.
    assert_eq!(opus.score.broke.all, of(0, 1));
    assert_eq!(sonnet.score.broke.all, of(1, 1));
    assert_eq!(opus.score.arrived.all, of(1, 1));
    assert_eq!(sonnet.score.arrived.all, of(0, 1));
    assert_eq!(row.score.arrived.fair, of(0, 1));
    assert_eq!(opus.score.arrived.fair, of(1, 1));
}

/// A flag names a turn, and two models worked in that one.
#[test]
fn a_break_that_could_be_either_models_counts_for_neither() {
    let s = Setup::new();
    let lines = [
        line("user_message", 1, "", "2.1.330"),
        line("tool_call", 1, OPUS, "2.1.330"),
        line("tool_call", 1, SONNET, "2.1.330"),
        line("tool_result", 1, "", "2.1.330"),
    ];
    s.session(Spec {
        lines: &lines,
        ..Spec::default()
    });
    s.session(Spec {
        id: 2,
        lines: &lines,
        ..Spec::default()
    });
    s.broke(1, "R1", 4, "flag");
    let board = s.board();
    let row = claude(&board);
    assert_eq!(row.score.broke.all, of(1, 2));
    assert_eq!(model(row, UNKNOWN).score.broke.all, of(1, 1));
    for name in [OPUS, SONNET] {
        let score = &model(row, name).score;
        assert_eq!((score.sessions, score.broke.all), (2, of(0, 1)), "{name}");
    }
    assert_eq!(names(row).last(), Some(&UNKNOWN));
}

#[test]
fn a_tool_updated_partway_gives_each_part_its_own_version() {
    let s = Setup::new();
    let mut lines = vec![line("user_message", 1, "", "2.1.330")];
    lines.extend([line("tool_call", 1, OPUS, "2.1.330"); 20]);
    lines.push(line("user_message", 2, "", "2.1.334"));
    lines.push(line("request_snapshot", 2, OPUS, "2.1.334"));
    lines.extend([line("tool_call", 2, OPUS, "2.1.334"); 9]);
    s.session(Spec {
        version: "2.1.334",
        lines: &lines,
        changes: &[("session_start", 1), ("compaction", 22)],
        ..Spec::default()
    });
    s.checked(1, 1, 23, &["lost"]);
    s.broke(1, "R1", 20, "check");
    s.broke(1, "R2", 21, "check");
    let board = s.board();
    let opus = model(claude(&board), OPUS);
    assert_eq!(opus.score.broke.all, of(1, 1));
    let (old, new) = (version(opus, "2.1.330"), version(opus, "2.1.334"));
    assert_eq!(opus.parts.len(), 2, "{:?}", names(opus));
    assert_eq!(old.score.broke.all, of(1, 1));
    assert_eq!(new.score.broke.all, of(0, 1));
    assert_eq!(old.score.arrived.all, of(0, 0));
    assert_eq!(new.score.arrived.all, of(0, 1));
}

#[test]
fn without_its_transcript_a_sessions_version_is_unknown() {
    let s = Setup::new();
    s.plain(1, "claude_code", OPUS, "2.1.330");
    fs::remove_file(s.file(1)).unwrap();
    let board = s.board();
    assert_eq!(names(model(claude(&board), OPUS)), [UNKNOWN]);
}

/// Codex says its version only when a chat starts.
#[test]
fn a_codex_chats_version_is_unknown_once_a_newer_one_is_in_use() {
    let s = Setup::new();
    let codex = |id, version, app, day| Spec {
        id,
        tool: "codex",
        version,
        app,
        day,
        lines: &[
            Line {
                kind: "tool_call",
                turn: 1,
                model: Some("gpt-6.2"),
                version: "",
            },
            Line {
                kind: "tool_call",
                turn: 2,
                model: Some("gpt-6.2"),
                version: "",
            },
        ],
        ..Spec::default()
    };
    s.session(codex(1, "0.178.0", "codex_cli", "2026-12-20"));
    // The first chat goes on after this one starts.
    s.session(codex(2, "0.180.0", "codex_cli", "2026-12-21"));
    s.db.execute_batch(
        "UPDATE sessions SET last_active_at = '2026-12-22T10:00:00.000Z' WHERE id = 1;
         UPDATE events SET ts = '2026-12-22T10:00:00.000Z' WHERE session_ref = 1 AND seq = 1;",
    )
    .unwrap();
    // Another app has versions of its own.
    s.session(codex(3, "0.150.0", "codex_vscode", "2026-12-21"));
    s.broke(1, "R1", 1, "check");
    let board = s.board();
    let gpt = model(tool(&board, ToolId::Codex), "gpt-6.2");
    assert_eq!(names(gpt), ["0.150.0", "0.178.0", "0.180.0", UNKNOWN]);
    assert_eq!(version(gpt, "0.178.0").score.broke.all, of(1, 1));
    assert_eq!(version(gpt, "0.180.0").score.broke.all, of(0, 1));
    assert_eq!(version(gpt, UNKNOWN).score.broke.all, of(0, 1));
    // A break after that could be either's.
    s.db.execute_batch("DELETE FROM breaks; DELETE FROM incidents;")
        .unwrap();
    s.broke(1, "R1", 2, "check");
    let board = s.board();
    let gpt = model(tool(&board, ToolId::Codex), "gpt-6.2");
    assert_eq!(version(gpt, UNKNOWN).score.broke.all, of(1, 1));
    assert_eq!(version(gpt, "0.178.0").score.broke.all, of(0, 0));
}

#[test]
fn a_hand_off_counts_once_its_ai_has_answered_and_for_that_ai() {
    let s = Setup::new();
    let rules = json!([{ "id": "R1", "text": "Use pnpm.", "loads": true }]);
    s.handoff("7K2F", "codex", &rules, &json!([]));
    let sent = [line("user_message", 1, "", "")];
    let codex = |id, lines| Spec {
        id,
        tool: "codex",
        version: "0.180.0",
        lines,
        ..Spec::default()
    };
    s.session(codex(1, &sent));
    s.brought(1, "7K2F");
    // Nobody has answered, so nobody knows whether the rules are there.
    assert_eq!(
        tool(&s.board(), ToolId::Codex).score.lost.all,
        Of::default()
    );
    let record = |tool| scoreboard::record(&s.store, tool, parse_rfc3339_ms(NOW).unwrap()).unwrap();
    assert_eq!(record(ToolId::Codex).lost, Of::default());

    // The person sent the same note in Claude Code, which did answer.
    let answered = [
        line("user_message", 1, "", "2.1.330"),
        line("request_snapshot", 1, OPUS, "2.1.330"),
        line("assistant_message", 1, OPUS, "2.1.330"),
    ];
    s.session(Spec {
        id: 2,
        lines: &answered,
        ..Spec::default()
    });
    s.brought(2, "7K2F");
    s.db.execute("UPDATE handoffs SET lost = rules", [])
        .unwrap();
    let board = s.board();
    assert_eq!(tool(&board, ToolId::Codex).score.lost.all, Of::default());
    let opus = model(claude(&board), OPUS);
    assert_eq!(opus.score.lost.all, of(1, 1));
    assert_eq!(cited(&board, &opus.score.lost), ["s2 s2.jsonl:1:1 R1"]);
    assert_eq!(
        opus.score.lost.evidence[0].hand_off.as_deref(),
        Some("7K2F")
    );
    assert_eq!(record(ToolId::Codex).lost, Of::default());
    assert_eq!(record(ToolId::ClaudeCode).lost, of(1, 1));
}

#[test]
fn a_hand_off_that_could_not_be_checked_or_brought_no_rule_is_no_success() {
    let s = Setup::new();
    let rules = json!([{ "id": "R1", "text": "Use pnpm.", "loads": true }]);
    s.handoff("1A1A", "claude_code", &rules, &json!([]));
    s.plain(1, "claude_code", OPUS, "2.1.330");
    s.brought(1, "1A1A");
    s.checked(1, 1, 2, &["not_on_record"]);
    s.handoff("2B2B", "claude_code", &json!([]), &json!([]));
    s.plain(2, "claude_code", OPUS, "2.1.330");
    s.brought(2, "2B2B");
    let lost = &claude(&s.board()).score.lost.clone();
    assert_eq!((lost.all, lost.fair), (of(0, 1), of(0, 0)));
}

/// Older versions of Codex copy the first chat's lines into a fork.
#[test]
fn a_context_change_that_a_fork_repeats_counts_once() {
    let s = Setup::new();
    let lines = [
        line("user_message", 1, "", ""),
        line("tool_call", 1, "gpt-6.2", ""),
        line("tool_call", 1, "gpt-6.2", ""),
    ];
    let chat = |id, changes| Spec {
        id,
        tool: "codex",
        lines: &lines,
        changes,
        ..Spec::default()
    };
    s.session(chat(1, &[("compaction", 2)]));
    s.checked(1, 0, 2, &["lost"]);
    s.session(chat(2, &[("compaction", 2), ("compaction", 3)]));
    s.checked(2, 0, 2, &["lost"]);
    s.checked(2, 1, 3, &["reached"]);
    let arrived = || {
        let board = s.board();
        let score = &tool(&board, ToolId::Codex).score;
        (score.arrived.all, score.arrived.fair)
    };
    assert_eq!(arrived(), (of(1, 3), of(0, 2)));
    s.db.execute(
        "INSERT INTO events (session_ref, seq, kind, label, line_no, summary, detail)
         VALUES (2, 99, 'resume', '', 1, '', '{\"from_session\":\"s1\"}')",
        [],
    )
    .unwrap();
    assert_eq!(arrived(), (of(1, 2), of(1, 2)));
}

/// Where no check was watching, nobody would have seen a break; and a flag
/// depends on the person looking.
#[test]
fn only_sessions_with_a_check_watching_are_weighed() {
    let s = Setup::new();
    for id in 1..=4 {
        s.plain(id, "claude_code", OPUS, "2.1.330");
    }
    s.watch("/maple", &[1, 2, 3]);
    s.broke(1, "R1", 3, "check");
    s.broke(2, "R2", 3, "flag");
    let broke = claude(&s.board()).score.broke.clone();
    assert_eq!((broke.all, broke.fair), (of(2, 4), of(1, 3)));
    assert!(!broke.enough);
}

#[test]
fn says_not_enough_yet_and_compares_nothing_on_little_data() {
    let s = Setup::new();
    let few = ENOUGH as i64 - 1;
    for id in 1..=few {
        s.plain(id, "claude_code", OPUS, "2.1.330");
        s.checked(id, 0, 2, &["lost"; 16]);
    }
    for id in 11..=30 {
        s.plain(id, "codex", "gpt-6.2", "0.180.0");
        s.checked(id, 0, 2, &["reached"; 16]);
    }
    // 64 rules were checked, but in 4 sessions.
    let board = s.board();
    let arrived = &claude(&board).score.arrived;
    assert_eq!((arrived.all, arrived.enough), (of(0, 64), false));
    assert!(tool(&board, ToolId::Codex).score.arrived.enough);
    assert!(board.comparisons.is_empty());
    assert_eq!(board.least, ENOUGH);
}

#[test]
fn names_a_better_one_only_when_luck_cant_explain_it() {
    let s = Setup::new();
    let sessions = |first: i64, tool: &str, model: &str, lost: i64| {
        for n in 0..10 {
            s.plain(first + n, tool, model, "1.0.0");
            let status = if n < lost { "lost" } else { "reached" };
            s.checked(first + n, 0, 2, &[status]);
        }
    };
    sessions(100, "claude_code", OPUS, 0);
    sessions(200, "codex", "gpt-6.2", 3);
    let board = s.board();
    // Tools and models, and the same sessions behind both.
    assert_eq!(board.comparisons.len(), 2);
    assert!(board.comparisons.iter().all(|one| one.better.is_none()));
    assert!((board.comparisons[0].luck - 0.2105).abs() < 0.001);

    sessions(300, "codex", "gpt-5", 10);
    let board = s.board();
    let by_model: Vec<_> = board
        .comparisons
        .iter()
        .filter(|one| one.first.model.is_some())
        .map(|one| {
            let better = one.better_one().and_then(|ai| ai.model.as_deref());
            let pair = [&one.first, &one.second].map(|ai| ai.model.as_deref().unwrap());
            (pair, better)
        })
        .collect();
    assert_eq!(
        by_model,
        [
            (["gpt-5", "gpt-6.2"], Some("gpt-6.2")),
            (["gpt-5", OPUS], Some(OPUS)),
            (["gpt-6.2", OPUS], None),
        ]
    );
}

/// An update that made things worse shows, next to the version used most.
#[test]
fn compares_each_version_with_the_one_used_most() {
    let s = Setup::new();
    let mut id = 0;
    for (version, sessions, status) in
        [("2", 12, "reached"), ("1", 10, "reached"), ("3", 9, "lost")]
    {
        for _ in 0..sessions {
            id += 1;
            s.plain(id, "claude_code", OPUS, version);
            s.checked(id, 0, 2, &[status]);
        }
    }
    let board = s.board();
    let made = board.comparisons.iter().map(|one| {
        let version = |ai: &scoreboard::Ai| ai.version.clone().unwrap();
        (version(&one.first), version(&one.second), one.better)
    });
    let first = Some(scoreboard::Which::First);
    assert_eq!(
        made.collect::<Vec<_>>(),
        [
            ("2".into(), "1".into(), None),
            ("2".into(), "3".into(), first)
        ]
    );
}

#[test]
fn unknown_is_never_compared() {
    let s = Setup::new();
    for id in 1..=20 {
        s.plain(id, "claude_code", OPUS, "2.1.330");
        s.checked(id, 0, 2, &[if id <= 10 { "lost" } else { "reached" }]);
        if id <= 10 {
            fs::remove_file(s.file(id)).unwrap();
        }
    }
    let board = s.board();
    assert_eq!(
        names(model(claude(&board), OPUS)),
        ["2.1.330", UNKNOWN],
        "unknown comes last"
    );
    assert!(board.comparisons.is_empty());
}

#[test]
fn keeps_to_the_period_and_the_project() {
    let s = Setup::new();
    s.plain(1, "claude_code", OPUS, "2.1.330");
    s.session(Spec {
        id: 2,
        day: "2026-12-30",
        project: "/shop",
        lines: &[line("tool_call", 1, OPUS, "2.1.330")],
        ..Spec::default()
    });
    s.session(Spec {
        id: 3,
        day: "2026-08-01",
        ..Spec::default()
    });
    let count = |days: i64, project: Option<&str>| {
        let project = project.map(String::from);
        let board = s.board_of(&Scope { days, project });
        board.tools.first().map_or(0, |row| row.score.sessions)
    };
    assert_eq!(Scope::default().days, 90);
    assert_eq!(count(90, None), 2);
    assert_eq!(count(7, None), 1);
    assert_eq!(count(365, None), 3);
    assert_eq!(count(90, Some("/maple")), 1);
    assert_eq!(count(90, Some("/nowhere")), 0);
}
