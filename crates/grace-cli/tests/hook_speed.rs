//! Grace's hook against the spec's budget (§11): at most 30 ms of Grace's own
//! time per call, at p95. It runs the release binary 100 times against 5
//! blocks: `cargo test --release -p grace-cli --test hook_speed -- --ignored --nocapture`.

use grace_core::hooklog::{self, Decision};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Instant;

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
    let grace_home = dir.path().join("grace home");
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
        let started = Instant::now();
        let mut child = Command::new(env!("CARGO_BIN_EXE_grace"))
            .args(["hook", "claude-code", "pre-tool-use"])
            .env("GRACE_HOME", &grace_home)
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
        wall.push(started.elapsed().as_secs_f64() * 1000.0);
        assert!(output.status.success());
    }

    let log = hooklog::read_since(&grace_home, 0).unwrap();
    assert_eq!(log.entries.len(), 100);
    let denied = log
        .entries
        .iter()
        .filter(|e| e.decision == Decision::Deny)
        .count();
    assert!(denied >= 80, "only {denied} of 100 calls were refused");
    let mut own: Vec<f64> = log.entries.iter().map(|e| e.ms).collect();
    let (own_50, own_95) = (percentile(&mut own, 0.5), percentile(&mut own, 0.95));
    let (wall_50, wall_95) = (percentile(&mut wall, 0.5), percentile(&mut wall, 0.95));
    println!(
        "hook, 100 calls against 5 blocks: Grace's own time p50 {own_50:.2} ms, p95 {own_95:.2} ms; \
         start to exit p50 {wall_50:.1} ms, p95 {wall_95:.1} ms"
    );
    assert!(
        own_95 <= 30.0,
        "Grace's own time is {own_95:.2} ms at p95, over the 30 ms budget"
    );
}
