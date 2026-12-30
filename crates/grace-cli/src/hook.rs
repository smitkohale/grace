//! `grace hook`: what Claude Code and Codex run before tool calls and when a
//! session starts or is compacted, and a test that it works.

use crate::rules;
use anyhow::{Context, Result, bail};
use grace_core::claude_settings::{self, HookPlan};
use grace_core::hook::{self, HookInput, SelfTestResult, codex};
use grace_core::keep::Keep;
use grace_core::paths;
use grace_core::store::Store;
use grace_core::{ToolId, changes};
use std::ffi::OsStr;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// The AI in `grace hook AI EVENT`.
pub fn ai(name: &OsStr) -> Option<ToolId> {
    match name.to_str()? {
        "claude-code" => Some(ToolId::ClaudeCode),
        "codex" => Some(ToolId::Codex),
        _ => None,
    }
}

/// Answers one hook call of `ai`: `pre-tool-use` or `session-start`.
/// Whatever goes wrong, it says nothing, so the call goes ahead; the reason
/// goes to Grace's hook log.
pub fn answer(ai: ToolId, event: &OsStr) {
    // Read everything first, so the AI never writes into a closed pipe.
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
        .with_context(|| format!("Grace couldn't read what {} sent", ai.display_name()));
    let input = match parsed {
        Ok(input) => input,
        Err(err) => return hook::unreadable(ai, event, err, &grace_home),
    };
    let reply = match (ai, event) {
        (ToolId::Codex, "PreToolUse") => codex::pre_tool_use(&input, &grace_home),
        (ToolId::Codex, _) => codex::session_start(&input, &grace_home),
        (_, "PreToolUse") => hook::pre_tool_use(&input, &grace_home),
        _ => hook::session_start(&input, &grace_home),
    };
    if let Some(json) = hook::reply_json(&reply, event) {
        let _ = writeln!(io::stdout().lock(), "{json}");
    }
}

/// Tests Grace's hook: that each rule with Block on refuses a sample call sent
/// through `command`, by default the hook in the project's Claude Code
/// settings, and that a new session gets the project's brief when it's on.
/// `Ok(false)` when one of them doesn't work or couldn't be tested.
pub fn self_test(project: Option<PathBuf>, command: Vec<String>) -> Result<bool> {
    let folder = rules::project_dir(project)?;
    let grace_home = paths::grace_home();
    let with_rules = hook::find_project(&folder);
    let brief = match command.is_empty() {
        true => claude_settings::test_brief(&nearest_project(&folder), &grace_home),
        false => None,
    };
    let blocks = match &with_rules {
        Some(project) if command.is_empty() => claude_settings::self_test(project, &grace_home)?,
        Some(project) => hook::self_test(project, &command)?,
        // The brief needs no rules.
        None if brief.is_some() => Vec::new(),
        None => bail!(
            "{} has no rules yet. Run `grace init` there first.",
            folder.display()
        ),
    };
    if blocks.is_empty() && brief.is_none() {
        println!("No rule has Block on, so there's nothing to test.");
        return Ok(true);
    }
    let refused = blocks.is_empty() || print_blocks(&blocks);
    match &brief {
        None => {}
        Some(Ok(())) => println!("A new session gets the note on where you left off."),
        Some(Err(why)) => println!(
            "A new session doesn't get the note on where you left off. {why}\nTo repair it, turn it off and on again on the project's Overview tab in Grace."
        ),
    }
    Ok(refused && !matches!(brief, Some(Err(_))))
}

/// The nearest folder at or above `folder` with rules or with Grace's hooks,
/// or else `folder`. The brief can be on in a project without rules, inside
/// one that has them.
fn nearest_project(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .find(|dir| {
            Keep::path_for(dir).is_file()
                || claude_settings::installed_in(dir)
                    .is_ok_and(|hooks| hooks != HookPlan::default())
        })
        .unwrap_or(folder)
        .to_path_buf()
}

/// Prints what each block did with its sample call; whether all refused.
fn print_blocks(results: &[SelfTestResult]) -> bool {
    for result in results {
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
    if !through.is_empty() {
        let ids = grace_core::listed(&through);
        println!("To repair Grace's hook, turn Block off and on again for {ids} in Grace.");
    }
    refused == results.len()
}

/// Takes Grace's hooks out of Claude Code's settings: the project's, or
/// with `all`, every project's that Grace's change history names. Without
/// `yes` it only shows what it would change.
pub fn remove(all: bool, project: Option<PathBuf>, yes: bool) -> Result<()> {
    let files: Vec<PathBuf> = if all {
        // Without Grace's database there's no history to read. Opening it
        // would create it, and the uninstaller runs this for people who never
        // opened Grace too.
        if grace_core::paths::grace_home().join("grace.db").is_file() {
            let (store, _) = rules::open_store()?;
            settings_files(&store)?
        } else {
            Vec::new()
        }
    } else {
        let folder = rules::project_dir(project)?;
        vec![claude_settings::settings_path(&nearest_project(&folder))]
    };
    let mut planned = Vec::new();
    let mut failed = 0;
    for path in files {
        let current = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                eprintln!("Couldn't read {}: {err}", path.display());
                failed += 1;
                continue;
            }
        };
        match claude_settings::without_grace_hooks(&current) {
            Ok(Some(after)) => planned.push((path, after)),
            Ok(None) => {}
            Err(err) => {
                eprintln!("Couldn't change {}: {err}", path.display());
                failed += 1;
            }
        }
    }
    if planned.is_empty() && failed == 0 {
        match all {
            true => println!("Grace's hooks aren't in any project's Claude Code settings."),
            false => println!("Grace's hooks aren't in this project's Claude Code settings."),
        }
        return Ok(());
    }
    if !yes {
        if !planned.is_empty() {
            println!("Grace would take its hooks out of:");
            for (path, _) in &planned {
                println!("  {}", path.display());
            }
            println!(
                "Nothing was changed. Run again with --yes to remove them; you can undo it later."
            );
        }
    } else if !planned.is_empty() {
        let (mut store, grace_home) = rules::open_store()?;
        let summary = "Took Grace's hooks out of Claude Code";
        let group = changes::begin_group(&store, summary)?;
        for (path, after) in &planned {
            let write = changes::Write {
                path,
                contents: after,
                summary,
                group: Some(group),
                structural: None,
            };
            if let Some(change) = changes::write(&mut store, &grace_home, &write)? {
                println!(
                    "Took Grace's hooks out of {}. Undo with `grace undo {}`.",
                    path.display(),
                    change.id
                );
            }
        }
    }
    if failed > 0 {
        bail!("{failed} settings files couldn't be changed; the rest were.");
    }
    Ok(())
}

/// The Claude Code settings files Grace has written to, from its change
/// history, oldest first.
fn settings_files(store: &Store) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = Vec::new();
    for change in changes::list(store)?.into_iter().rev() {
        let path = PathBuf::from(&change.path);
        let is_settings = path
            .file_name()
            .is_some_and(|name| name == "settings.local.json")
            && path
                .parent()
                .and_then(|folder| folder.file_name())
                .is_some_and(|name| name == ".claude");
        if is_settings && !files.contains(&path) {
            files.push(path);
        }
    }
    Ok(files)
}
