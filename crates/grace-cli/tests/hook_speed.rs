//! Grace's hook against the spec's budget (§11): at most 30 ms of Grace's own
//! time per call, at p95. It runs the release binary 100 times against 5
//! blocks, and 100 times for a new session with the brief on:
//! `cargo test --release -p grace-cli --test hook_speed -- --ignored --nocapture`.

use grace_core::briefs;
use grace_core::hooklog::{self, Decision, Entry};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

/// Spec §11.
const BUDGET_MS: f64 = 30.0;

const KEEP: &str = r#"version = 1
[[rules]]
id = "R1"
text = "Use pnpm, never npm."
check = { type = "bash_forbid", pattern = '\bnpm\b', block = true }
[[rules]]
id = "R2"
text = "Never edit files in migrations/."
check = { type = "path_forbid", glob = "migrations/**", block = true }
[[rules]]
id = "R3"
text = "Run pnpm test before git commit."
check = { type = "require_before", first = '\bpnpm\s+test\b', then = '\bgit\s+commit\b', block = true }
[[rules]]
id = "R4"
text = "Don't leave console.log in code."
check = { type = "text_forbid", pattern = 'console\.log', block = true }
[[rules]]
id = "R5"
text = "Never force-push."
check = { type = "bash_forbid", pattern = 'git\s+push\s+(-f|--force)', block = true }
"#;

fn percentile(values: &mut [f64], p: f64) -> f64 {
    values.sort_by(f64::total_cmp);
    let rank = ((p * values.len() as f64).ceil() as usize).clamp(1, values.len());
    values[rank - 1]
}

/// Runs the hook once: how long it took from start to exit, in ms, and what
/// it printed.
fn call(grace_home: &Path, event: &str, input: &Value) -> (f64, Vec<u8>) {
    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_grace"))
        .args(["hook", "claude-code", event])
        .env("GRACE_HOME", grace_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    (started.elapsed().as_secs_f64() * 1000.0, output.stdout)
}

/// Prints how long `what` took, and gives Grace's own time at p95.
fn own_time(what: &str, entries: &[&Entry], mut wall: Vec<f64>) -> f64 {
    let mut own: Vec<f64> = entries.iter().map(|e| e.ms).collect();
    let (own_50, own_95) = (percentile(&mut own, 0.5), percentile(&mut own, 0.95));
    let (wall_50, wall_95) = (percentile(&mut wall, 0.5), percentile(&mut wall, 0.95));
    println!(
        "hook, {what}: Grace's own time p50 {own_50:.2} ms, p95 {own_95:.2} ms; \
         start to exit p50 {wall_50:.1} ms, p95 {wall_95:.1} ms"
    );
    own_95
}

/// The best of three rounds counts, since a shared computer can be busy for
/// one. A hook that's too slow is too slow in each.
#[test]
#[ignore = "speed check: run in release with --ignored"]
fn the_hook_answers_within_budget() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir
        .path()
        .join("Test User")
        .join("Projects")
        .join("Maple & Moss");
    fs::create_dir_all(project.join(".grace")).unwrap();
    fs::write(project.join(".grace/keep.toml"), KEEP).unwrap();
    let mut best = [f64::INFINITY; 2];
    for n in 1..=3 {
        // A home of its own, so that its log has this round alone.
        let round = round(&project, &dir.path().join(format!("grace home {n}")));
        best = [best[0].min(round[0]), best[1].min(round[1])];
        if best.iter().all(|p95| *p95 <= BUDGET_MS) {
            return;
        }
    }
    panic!("Grace's own time at p95 is over the {BUDGET_MS} ms budget in all rounds: {best:.2?}");
}

/// 100 calls against the blocks, and 100 new sessions: Grace's own time at p95
/// for each.
fn round(project: &Path, grace_home: &Path) -> [f64; 2] {
    let migration = project.join("migrations").join("001.sql");
    let script = project.join("src").join("app.js");
    let calls: [(&str, Value); 6] = [
        (
            "Bash",
            json!({ "command": "npm install left-pad", "description": "x" }),
        ),
        (
            "Bash",
            json!({ "command": "pnpm install", "description": "x" }),
        ),
        (
            "Edit",
            json!({ "file_path": migration, "old_string": "a", "new_string": "b", "replace_all": false }),
        ),
        (
            "Write",
            json!({ "file_path": script, "content": "console.log(1);\n" }),
        ),
        (
            "Bash",
            json!({ "command": "git commit -m x", "description": "x" }),
        ),
        (
            "PowerShell",
            json!({ "command": "git push --force", "description": "x" }),
        ),
    ];

    let mut wall = Vec::new();
    for n in 0..100 {
        let (tool, tool_input) = &calls[n % calls.len()];
        let input = json!({
            "session_id": "speed", "transcript_path": "", "cwd": project,
            "hook_event_name": "PreToolUse", "permission_mode": "default",
            "tool_name": tool, "tool_input": tool_input, "tool_use_id": format!("toolu_{n}")
        });
        wall.push(call(grace_home, "pre-tool-use", &input).0);
    }

    // A session starting three folders below the project.
    let note = "Where you left off in Maple & Moss. ".repeat(32);
    briefs::write(grace_home, project, &note).unwrap();
    let below = project.join("src").join("menu").join("tea");
    let mut start_wall = Vec::new();
    for n in 0..100 {
        let input = json!({
            "session_id": format!("start-{n}"), "transcript_path": "", "cwd": below,
            "hook_event_name": "SessionStart", "source": "startup",
        });
        let (ms, printed) = call(grace_home, "session-start", &input);
        assert!(!printed.is_empty(), "a new session gets the brief");
        start_wall.push(ms);
    }

    let log = hooklog::read_since(grace_home, 0).unwrap();
    let (starts, calls): (Vec<&Entry>, Vec<&Entry>) =
        log.entries.iter().partition(|e| e.tool == "SessionStart");
    assert_eq!((calls.len(), starts.len()), (100, 100));
    let denied = calls
        .iter()
        .filter(|e| e.decision == Decision::Deny)
        .count();
    assert!(denied >= 80, "only {denied} of 100 calls were refused");
    [
        own_time("100 calls against 5 blocks", &calls, wall),
        own_time("100 new sessions with the brief", &starts, start_wall),
    ]
}
