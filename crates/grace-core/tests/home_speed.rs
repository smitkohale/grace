//! How fast Home answers (spec §8.4): its data for a month of sessions in 20
//! projects, and the rule check behind it, which runs after every scan, on a
//! long session:
//! `cargo test --release -p grace-core --test home_speed -- --ignored --nocapture`.

mod common;

use common::{Fixture, NOW, Spec, TODAY, ms};
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::keep::Keep;
use grace_core::manifest::{self, Check, Delivery, Manifest, Status};
use grace_core::scan::scan;
use grace_core::store::Store;
use grace_core::{BoundaryKind, Redactor, TaskStatus, incidents, resume, timefmt};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufWriter, Write};
use std::time::Instant;

const PROJECTS: usize = 20;
const DAYS: i64 = 30;
const SESSIONS_A_DAY: i64 = 2;
const RULES: usize = 16;

/// Sixteen rules people might write, none like another.
fn rule(n: usize) -> String {
    const VERBS: [&str; 4] = ["Never edit", "Always run", "Ask before changing", "Keep"];
    const THINGS: [&str; 4] = [
        "the files in migrations/ by hand",
        "pnpm test before you commit",
        "anything the billing page imports",
        "every price in one table, in pence",
    ];
    format!("{} {}.", VERBS[n % 4], THINGS[(n / 4 + n) % 4])
}

fn elapsed_ms(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1000.0
}

#[test]
#[ignore = "speed check: run in release with --ignored"]
fn home_loads_a_month_of_20_projects_well_under_a_second() {
    const DAY_MS: i64 = 24 * 60 * 60 * 1000;
    let mut f = Fixture::new();
    let texts: Vec<String> = (0..30).map(|n| format!("Step {n} of the menu")).collect();
    let files: Vec<String> = (0..20).map(|n| format!("src/menu/part{n}.ts")).collect();
    let prompts: Vec<(&str, u64)> = (1u64..)
        .map(|n| n * 40)
        .zip(&texts)
        .map(|(line, text)| (text.as_str(), line))
        .collect();
    let edits: Vec<(&str, u64)> = (1u64..)
        .map(|n| n * 50)
        .zip(&files)
        .map(|(line, file)| (file.as_str(), line))
        .collect();
    let tasks: Vec<(&str, TaskStatus, u64)> = texts
        .iter()
        .take(8)
        .enumerate()
        .map(|(n, text)| {
            let status = match n {
                0..=4 => TaskStatus::Completed,
                5 => TaskStatus::InProgress,
                _ => TaskStatus::Pending,
            };
            (text.as_str(), status, 900 + n as u64)
        })
        .collect();
    for p in 0..PROJECTS {
        let folder = f.project(&format!("Project {p}"));
        let mut keep = Keep::create(&folder, &format!("Project {p}"));
        for n in 0..RULES {
            keep.add_rule(&rule(n), n % 2 == 0).unwrap();
        }
        keep.save().unwrap();
        let mut latest = 0;
        // Oldest first, so the last one written is the project's latest.
        for nth in (0..DAYS * SESSIONS_A_DAY).rev() {
            let ended = ms(NOW) - nth * DAY_MS / SESSIONS_A_DAY - p as i64 * 60_000;
            let at = |before: i64| timefmt::format_rfc3339_ms(ended - before * 60_000);
            let (started, second, third, ended) = (at(90), at(60), at(30), at(0));
            let id = format!("p{p}-s{nth}");
            let spec = Spec {
                id: &id,
                started: &started,
                ended: &ended,
                prompts: &prompts,
                tasks: &tasks,
                edits: &edits,
                boundaries: &[
                    (BoundaryKind::SessionStart, 1, &started),
                    (BoundaryKind::Compaction, 400, &second),
                    (BoundaryKind::Compaction, 800, &third),
                ],
                ..Spec::default()
            };
            match nth {
                0 => latest = f.session(&folder, spec),
                _ => {
                    f.write(&folder, spec);
                }
            }
        }
        // Every rule reached the latest session, except one lost in some.
        let checks = (0..3).map(|change| Check {
            boundary_idx: change,
            kind: "compaction".into(),
            line_no: 1 + 400 * change as u64,
            request_line: Some(2 + 400 * change as u64),
            files_loaded: Vec::new(),
            deliveries: (0..RULES)
                .map(|n| Delivery {
                    rule_id: format!("R{}", n + 1),
                    rule_text: rule(n),
                    pinned: n % 2 == 0,
                    status: match change == 2 && n == 0 && p % 4 == 0 {
                        true => Status::Lost,
                        false => Status::Reached,
                    },
                    line_no: 2 + 400 * change as u64,
                })
                .collect(),
            missing: None,
        });
        let manifest = Manifest {
            session_ref: latest,
            checks: checks.collect(),
            shadowing: None,
        };
        manifest::save(&f.store, &manifest).unwrap();
        if p % 5 == 0 {
            incidents::flag(&mut f.store, latest, 3, "R2", None).unwrap();
        }
    }

    let db = f.dir.path().join("grace home").join("grace.db");
    let mut times = Vec::new();
    for _ in 0..20 {
        let started = Instant::now();
        let store = Store::open(&db).unwrap();
        let home = resume::home(&store, ms(NOW), ms(TODAY)).unwrap();
        let sent = serde_json::to_string(&home).unwrap();
        times.push(elapsed_ms(started));
        assert_eq!(home.cards.len(), PROJECTS);
        assert_eq!(home.needs_a_look.len(), 9, "{sent}");
    }
    times.sort_by(f64::total_cmp);
    let (middle, slowest) = (times[times.len() / 2], times[times.len() - 1]);
    println!(
        "Home, {PROJECTS} projects and {} sessions: {middle:.1} ms, slowest of {} {slowest:.1} ms",
        PROJECTS as i64 * DAYS * SESSIONS_A_DAY,
        times.len()
    );
    assert!(slowest <= 250.0, "Home's data took {slowest:.0} ms");
}

/// A session written as Claude Code writes it: a JSON object per line, its
/// type first.
struct Transcript {
    file: BufWriter<fs::File>,
    bytes: usize,
    entries: i64,
    cwd: String,
}

impl Transcript {
    fn line(&mut self, kind: &str, rest: &Value) {
        let rest = rest.to_string();
        let line = format!(r#"{{"type":"{kind}","sessionId":"long",{}"#, &rest[1..]);
        self.bytes += line.len() + 1;
        writeln!(self.file, "{line}").unwrap();
    }

    fn push(&mut self, kind: &str, mut entry: Value) {
        self.entries += 1;
        let at = ms("2026-12-17T01:00:00.000Z") + self.entries * 1000;
        entry["timestamp"] = json!(timefmt::format_rfc3339_ms(at));
        entry["cwd"] = json!(self.cwd);
        entry["uuid"] = json!(format!("e{}", self.entries));
        self.line(kind, &entry);
    }

    fn message(&mut self, role: &str, content: &Value) {
        let message = json!({ "role": role, "content": content });
        self.push(role, json!({ "message": message }));
    }

    fn blob(&mut self, hash: &str, role: &str, content: &Value) {
        let message = json!({ "role": role, "content": content });
        let blob = json!({ "hash": hash, "message": message });
        self.line("api-request-blob", &blob);
    }

    /// A request that sends the first `keep` messages of `base`, then `tail`.
    fn request(&mut self, id: &str, base: Option<String>, keep: usize, tail: [&str; 2]) {
        let mut request = json!({
            "id": id,
            "querySource": "sdk",
            "params": { "model": "claude-opus-5-5" },
            "keep": keep,
            "tail": tail,
        });
        if let Some(base) = base {
            request["base"] = json!(base);
        }
        self.push("api-request", request);
    }

    /// What follows a context change: the notes are loaded and sent again.
    fn context(&mut self, change: usize, agents: &str, notes: &str) {
        if change > 0 {
            let compacted = json!({ "trigger": "auto", "preTokens": 160_000 });
            self.push(
                "system",
                json!({ "subtype": "compact_boundary", "compactMetadata": compacted }),
            );
        }
        let file = json!({ "path": agents, "type": "Project", "content": notes });
        self.push(
            "attachment",
            json!({ "attachment": { "type": "instructions", "files": [file] } }),
        );
        self.message("user", &json!("Go on"));
        let (sent, asked) = (format!("notes{change}"), format!("prompt{change}"));
        let reminder = format!("<system-reminder>\n{notes}\n</system-reminder>");
        self.blob(&sent, "user", &json!(reminder));
        self.blob(&asked, "user", &json!("Go on"));
        self.request(&format!("request{change}"), None, 0, [&sent, &asked]);
    }

    /// A tool call and its 40 KB result, then the request that carries them.
    fn step(&mut self, change: usize, step: usize) {
        let id = format!("{change}-{step}");
        let input = json!({ "file_path": "src/menu.ts" });
        let call = json!([{ "type": "tool_use", "id": id, "name": "Read", "input": input }]);
        let read = format!("line {id} of the menu\n").repeat(1_800);
        let result = json!([{ "type": "tool_result", "tool_use_id": id, "content": read }]);
        self.message("assistant", &call);
        self.message("user", &result);
        let (called, got) = (format!("call{id}"), format!("result{id}"));
        self.blob(&called, "assistant", &call);
        self.blob(&got, "user", &result);
        let base = match step {
            0 => format!("request{change}"),
            _ => format!("request{change}-{}", step - 1),
        };
        let keep = 2 + 2 * step;
        self.request(&format!("request{id}"), Some(base), keep, [&called, &got]);
    }
}

#[test]
#[ignore = "speed check: run in release with --ignored"]
fn a_long_sessions_rules_are_checked_as_fast_as_it_grows() {
    const CHANGES: usize = 20;
    const STEPS: usize = 45;
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Projects").join("Maple & Moss");
    let transcripts = dir.path().join("projects");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(transcripts.join("maple")).unwrap();
    let mut keep = Keep::create(&project, "Maple & Moss");
    for n in 0..RULES {
        keep.add_rule(&rule(n), true).unwrap();
    }
    keep.save().unwrap();

    // Half the rules arrive each time, among 600 lines of other notes.
    let mut notes: Vec<String> = (0..600)
        .map(|n| format!("- Tea {n}: where its leaves grow, and how long to steep them."))
        .collect();
    notes.extend((0..RULES / 2).map(|n| format!("- [R{}] {}", n + 1, rule(n))));
    let notes = notes.join("\n");
    let agents = project.join("AGENTS.md").display().to_string();
    let path = transcripts.join("maple").join("long.jsonl");
    let mut session = Transcript {
        file: BufWriter::new(fs::File::create(&path).unwrap()),
        bytes: 0,
        entries: 0,
        cwd: project.display().to_string(),
    };
    for change in 0..CHANGES {
        session.context(change, &agents, &notes);
        for step in 0..STEPS {
            session.step(change, step);
        }
    }
    session.file.flush().unwrap();

    let mut store = Store::open(&dir.path().join("grace.db")).unwrap();
    let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(transcripts))];
    let mut read_and_check = || {
        let started = Instant::now();
        scan(&mut store, &adapters, &Redactor::default(), &mut |_| {}).unwrap();
        let read = elapsed_ms(started);
        let started = Instant::now();
        let checked = manifest::check_latest(&store).unwrap().remove(0).manifest;
        (read, elapsed_ms(started), checked)
    };
    let (read, first, checked) = read_and_check();
    assert_eq!(checked.checks.len(), CHANGES);
    for one in &checked.checks {
        let reached = one
            .deliveries
            .iter()
            .filter(|d| d.status == Status::Reached);
        assert_eq!((one.deliveries.len(), reached.count()), (RULES, RULES / 2));
    }
    // The session goes on while Grace watches it. The middle one of five steps
    // counts: a virus scanner can hold up a single one.
    let mut steps: Vec<(f64, f64)> = (0..5)
        .map(|step| {
            session.step(CHANGES - 1, STEPS + step);
            session.file.flush().unwrap();
            let (read, checked, _) = read_and_check();
            (read, checked)
        })
        .collect();
    steps.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (read_more, again) = steps[2];
    println!(
        "{} MB with {CHANGES} context changes and {RULES} rules: read in {read:.0} ms and checked in {first:.0} ms; \
         a step later, {read_more:.0} ms and {again:.0} ms",
        session.bytes / 1_000_000
    );
    assert!(first <= 1_500.0, "the first check took {first:.0} ms");
    assert!(again <= 250.0, "checking again took {again:.0} ms");
}
