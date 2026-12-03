//! `grace hook`: what Claude Code runs before tool calls and after a
//! compaction, and a test that each block works.

use crate::rules;
use anyhow::{Context, Result, anyhow};
use grace_core::hook::{self, HookInput};
use grace_core::paths;
use std::ffi::OsStr;
use std::io::{self, Read, Write};
use std::path::PathBuf;

/// Answers one Claude Code hook call: `pre-tool-use` or `session-start`.
/// Whatever goes wrong, it says nothing, so the call goes ahead; the reason
/// goes to Grace's hook log.
pub fn claude_code(event: &OsStr) {
    // Read everything first, so Claude Code never writes into a closed pipe.
    let mut input = Vec::new();
    let read = io::stdin().read_to_end(&mut input);
    let event = match event.to_str() {
        Some("pre-tool-use") => "PreToolUse",
        Some("session-start") => "SessionStart",
        _ => return,
    };
    let grace_home = paths::grace_home();
    let parsed = read
        .map_err(anyhow::Error::from)
        .and_then(|_| Ok(serde_json::from_slice::<HookInput>(&input)?))
        .context("Grace couldn't read what Claude Code sent");
    let reply = match parsed {
        Ok(input) if event == "PreToolUse" => hook::pre_tool_use(&input, &grace_home),
        Ok(input) => hook::session_start(&input, &grace_home),
        Err(err) => return hook::unreadable(event, err, &grace_home),
    };
    if let Some(json) = hook::reply_json(&reply, event) {
        let _ = writeln!(io::stdout().lock(), "{json}");
    }
}

/// Sends a sample call for each rule with Block on through `command` (by
/// default this grace's own hook) and prints what happened. `Ok(false)` when
/// a block let its call through or couldn't be tested.
pub fn self_test(project: Option<PathBuf>, command: Vec<String>) -> Result<bool> {
    let folder = rules::project_dir(project)?;
    let project = hook::find_project(&folder).ok_or_else(|| {
        anyhow!(
            "{} has no rules yet. Run `grace init` there first.",
            folder.display()
        )
    })?;
    let command = if command.is_empty() {
        let grace = std::env::current_exe().context("couldn't tell where grace is")?;
        vec![
            grace.to_string_lossy().into_owned(),
            "hook".into(),
            "claude-code".into(),
            "pre-tool-use".into(),
        ]
    } else {
        command
    };
    let results = hook::self_test(&project, &command)?;
    if results.is_empty() {
        println!("No rule has Block on, so there's nothing to test.");
        return Ok(true);
    }
    for result in &results {
        let status = match (result.refused, result.sample.is_empty()) {
            (true, _) => "refused",
            (false, false) => "let through",
            (false, true) => "not tested",
        };
        let line = format!("{}  {status:<11}  {}", result.rule_id, result.sample);
        println!("{}", line.trim_end());
        if !result.refused {
            println!("    {}", result.message);
        }
    }
    let refused = results.iter().filter(|result| result.refused).count();
    let (blocks, their) = match results.len() {
        1 => ("block", "its"),
        _ => ("blocks", "their"),
    };
    println!(
        "{refused} of {} {blocks} refused {their} sample call.",
        results.len()
    );
    let through: Vec<&str> = results
        .iter()
        .filter(|result| !result.refused && !result.sample.is_empty())
        .map(|result| result.rule_id.as_str())
        .collect();
    if let Some((last, rest)) = through.split_last() {
        let ids = match rest {
            [] => last.to_string(),
            _ => format!("{} and {last}", rest.join(", ")),
        };
        println!("To repair Grace's hook, turn Block off and on again for {ids} in Grace.");
    }
    Ok(refused == results.len())
}
