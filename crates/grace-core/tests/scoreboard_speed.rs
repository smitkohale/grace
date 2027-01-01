//! How fast the Scoreboard answers (spec §8.10) on a large made-up database:
//! 2,000 sessions in 90 days with 1,000 events each, in two tools:
//! `cargo test --release -p grace-core --test scoreboard_speed -- --ignored --nocapture`.

use grace_core::ToolId;
use grace_core::scoreboard::{self, Scope};
use grace_core::store::Store;
use grace_core::timefmt::{format_rfc3339_ms, parse_rfc3339_ms};
use rusqlite::{Connection, params};
use serde_json::json;
use std::fs;
use std::time::Instant;

const SESSIONS: i64 = 2_000;
const EVENTS: i64 = 1_000;
const CHANGES: i64 = 4;
const RULES: i64 = 16;
const HANDOFFS: i64 = 200;
const PROJECTS: i64 = 20;

fn middle(mut look: impl FnMut()) -> f64 {
    let mut times: Vec<f64> = (0..5)
        .map(|_| {
            let started = Instant::now();
            look();
            started.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[2]
}

#[test]
#[ignore = "speed check: run in release with --ignored"]
fn the_scoreboard_of_2000_sessions_takes_well_under_a_second() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grace.db");
    let now = parse_rfc3339_ms("2027-01-02T12:00:00Z").unwrap();
    let store = Store::open(&path).unwrap();
    let mut db = Connection::open(&path).unwrap();
    let tx = db.transaction().unwrap();
    for p in 1..=PROJECTS {
        let folder = format!("/projects/{p}");
        tx.execute(
            "INSERT INTO projects VALUES (?1, ?2, ?2)",
            params![p, folder],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO check_periods (project_path, rule_id, check_json, block, from_ms)
             VALUES (?1, 'R1', '{}', 0, 0)",
            [folder],
        )
        .unwrap();
    }
    // What a tool result leaves behind, at its longest.
    let summary = "a line of output ".repeat(9);
    for id in 1..=SESSIONS {
        let codex = id % 2 == 0;
        let (tool, models) = match codex {
            true => ("codex", ["gpt-6.2", "gpt-5"]),
            false => ("claude_code", ["claude-opus-5-5", "claude-sonnet-5-5"]),
        };
        // Some have a second model, and some go on after an update.
        let second = id % 10 == 1;
        let updated = id % 20 == 3;
        let (old, new) = (format!("2.1.{}", id / 100), format!("2.1.{}", id / 100 + 1));
        let started = now - (SESSIONS - id + 1) * 60 * 60 * 1000;
        let at = |seq: i64| format_rfc3339_ms(started + seq * 3_000);
        let file = dir.path().join(format!("s{id}.jsonl"));
        let used: &[&str] = if second { &models } else { &models[..1] };
        tx.execute(
            "INSERT INTO sessions (id, tool, session_id, source_file, project_id, version,
                 entrypoint, models, started_at, last_active_at, turns)
             VALUES (?1, ?2, 's' || ?1, ?3, ?4, ?5, 'cli', ?6, ?7, ?8, 50)",
            params![
                id,
                tool,
                file.display().to_string(),
                id % PROJECTS + 1,
                if updated { &new } else { &old },
                json!(used).to_string(),
                at(0),
                at(EVENTS),
            ],
        )
        .unwrap();
        let mut text = String::new();
        let mut insert = tx
            .prepare_cached(
                "INSERT INTO events (session_ref, seq, kind, label, line_no, turn, ts, model, summary, detail)
                 VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .unwrap();
        for seq in 0..EVENTS {
            let kind = match seq % 4 {
                0 if seq % 20 == 0 => "user_message",
                0 => "assistant_message",
                1 => "request_snapshot",
                2 => "tool_call",
                _ => "tool_result",
            };
            let model = used[usize::from(second && seq > EVENTS / 2)];
            let model = (kind != "user_message" && kind != "tool_result").then_some(model);
            let detail = format!(r#"{{"tool":"Bash","offset":{}}}"#, text.len());
            insert
                .execute(params![
                    id,
                    seq,
                    kind,
                    seq + 1,
                    seq / 20 + 1,
                    at(seq),
                    model,
                    summary,
                    detail
                ])
                .unwrap();
            let version = if updated && seq > EVENTS / 3 {
                &new
            } else {
                &old
            };
            text += &format!("{{\"type\":\"user\",\"version\":\"{version}\"}}\n");
        }
        fs::write(file, text).unwrap();
        for idx in 0..CHANGES {
            let seq = idx * EVENTS / CHANGES;
            // Every tenth chat of Codex's started with a note.
            let note = codex && idx == 0 && id % (SESSIONS / HANDOFFS) == 0;
            let kind = if note { "handoff" } else { "compaction" };
            tx.execute(
                "INSERT INTO boundaries VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    id,
                    idx,
                    kind,
                    seq,
                    seq + 1,
                    at(seq),
                    json!({ "mark": id.to_string() }).to_string()
                ],
            )
            .unwrap();
            for rule in 0..RULES {
                let lost = rule == 3 && id % 7 == 0;
                tx.execute(
                    "INSERT INTO rule_deliveries (session_ref, boundary_idx, rule_id, status, line_no, checked_at)
                     VALUES (?1, ?2, 'R' || ?3, ?4, ?5, '')",
                    params![id, idx, rule, if lost { "lost" } else { "reached" }, seq + 2],
                )
                .unwrap();
            }
            if note {
                tx.execute(
                    "INSERT INTO handoffs (mark, project_path, from_tool, from_session_id, to_tool,
                         created_at, note, rules, decisions, checked_size, lost)
                     VALUES (?1, '/projects/1', 'claude_code', 's1', 'codex', ?2, '',
                         '[{\"id\":\"R1\",\"text\":\"\",\"loads\":true}]', '[]', 1, '[]')",
                    params![id.to_string(), at(0)],
                )
                .unwrap();
            }
        }
        tx.execute(
            "INSERT INTO check_progress VALUES (?1, ?2, '{}')",
            [id, EVENTS],
        )
        .unwrap();
        if id % 5 == 0 {
            tx.execute(
                "INSERT INTO incidents (id, project_path, session_ref, session_id, source_file, rule_id, rule_text, opened_at, tool)
                 SELECT ?1, ?2, ?1, session_id, source_file, 'R1', '', '', tool FROM sessions WHERE id = ?1",
                params![id, format!("/projects/{}", id % PROJECTS + 1)],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO breaks (incident_id, found_by, seq, line_no, turn, ts, verdict, verdict_json, recorded_at)
                 VALUES (?1, 'check', 802, 803, 41, ?2, '', '{}', '')",
                params![id, at(802)],
            )
            .unwrap();
        }
    }
    tx.commit().unwrap();

    let board = scoreboard::scoreboard(&store, &Scope::default(), now).unwrap();
    assert_eq!(board.sessions.len(), SESSIONS as usize);
    let handoffs: u64 = board.tools.iter().map(|row| row.score.lost.all.total).sum();
    assert_eq!(handoffs, HANDOFFS as u64);
    let sent = serde_json::to_string(&board).unwrap().len();

    let whole = middle(|| {
        scoreboard::scoreboard(&store, &Scope::default(), now).unwrap();
    });
    let project = Scope {
        project: Some("/projects/1".into()),
        ..Scope::default()
    };
    let one = middle(|| {
        scoreboard::scoreboard(&store, &project, now).unwrap();
    });
    let yours = middle(|| {
        for tool in [ToolId::ClaudeCode, ToolId::Codex] {
            scoreboard::record(&store, tool, now).unwrap();
        }
    });
    println!(
        "{SESSIONS} sessions, {} events, {} MB: the whole Scoreboard {whole:.0} ms ({} comparisons, {} KB), \
         one project {one:.0} ms, From your projects {yours:.0} ms",
        SESSIONS * EVENTS,
        fs::metadata(&path).unwrap().len() / 1_000_000,
        board.comparisons.len(),
        sent / 1_000,
    );
    assert!(whole <= 1_000.0, "the Scoreboard took {whole:.0} ms");
    assert!(yours <= 250.0, "From your projects took {yours:.0} ms");
}
