//! `grace why`, `grace flag`, `grace incidents` and `grace test`: the rules
//! your AIs broke, why, and the tests that keep them fixed (spec §8.3). The
//! app's Problems screen is the main way in.

use crate::output;
use crate::rules::{canonical, comparable, find_session, scanned_store};
use anyhow::{Context, Result};
use grace_core::briefs;
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::hook::find_project;
use grace_core::hooks::Hooks;
use grace_core::incidents;
use grace_core::regression;
use grace_core::store::Store;
use std::path::{Path, PathBuf};

/// The store, with new session data read, new breaks found and the briefs for
/// new sessions written. Projects and sessions that couldn't be checked are
/// named on stderr.
pub(crate) fn checked_store() -> Result<Store> {
    let (mut store, grace_home) = scanned_store()?;
    let found = incidents::find_breaks(&mut store, &grace_home)?;
    for error in &found.errors {
        eprintln!("Couldn't check for broken rules: {error}");
    }
    briefs::refresh_or_log(&store, &grace_home);
    Ok(store)
}

/// Why `rule` broke in a session: each break's sentence, verdict, confidence
/// and the transcript lines it rests on.
pub fn why(project: &Path, rule: &str, session: Option<String>, json: bool) -> Result<()> {
    let store = checked_store()?;
    let row = find_session(&store, project, session.as_deref())?;
    let detail = match incidents::find(&store, &row.session_id, rule)? {
        Some(id) => incidents::detail(&store, id)?,
        None => None,
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&detail)?);
        return Ok(());
    }
    match detail {
        Some(detail) => print!("{}", output::why(&detail)),
        None => println!(
            "Grace hasn't found {rule} broken in this chat. If it was, say at which message it happened: grace flag {rule} --turn N \"what went wrong\""
        ),
    }
    Ok(())
}

/// Records that a turn broke `rule`, and prints why.
pub fn flag(
    project: &Path,
    rule: &str,
    turn: u32,
    note: Option<&str>,
    session: Option<String>,
) -> Result<()> {
    let (mut store, _) = scanned_store()?;
    let row = find_session(&store, project, session.as_deref())?;
    let id = incidents::flag(&mut store, row.id, turn, rule, note)?;
    let detail = incidents::detail(&store, id)?
        .context("the problem Grace just saved couldn't be read back")?;
    if let Some(one) = detail
        .breaks
        .iter()
        .find(|one| one.found_by == "flag" && one.turn == Some(turn))
    {
        println!("{}", one.verdict.sentence);
        println!(
            "\nVerdict: {}. Run `grace why {rule}` for the evidence.",
            one.verdict.label(detail.row.tool)
        );
    }
    Ok(())
}

/// The problems Grace found, newest first; with `project`, only that folder's.
pub fn list(project: Option<PathBuf>, json: bool) -> Result<()> {
    let store = checked_store()?;
    let mut rows = incidents::list(&store, None)?;
    if let Some(project) = project {
        let wanted = comparable(&canonical(&project));
        rows.retain(|row| comparable(&row.project_path) == wanted);
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else {
        print!(
            "{}",
            output::incidents(&rows, grace_core::timefmt::now_ms())
        );
    }
    Ok(())
}

/// Checks the tests Grace saved with its fixes, in the project's
/// `.grace/tests`, and prints each result. `Ok(false)` when one failed.
pub fn test(folder: &Path) -> Result<bool> {
    let project = find_project(folder).unwrap_or_else(|| folder.to_path_buf());
    let env = DiscoveryEnv::from_system();
    let hooks = Hooks::new(&env, &Config::load(&env.grace_home)?, None);
    let outcomes = regression::run(&project, &hooks)?;
    if outcomes.is_empty() {
        println!("No tests yet. Grace saves one each time it fixes a problem.");
        return Ok(true);
    }
    for outcome in &outcomes {
        let status = if outcome.passed { "passed" } else { "failed" };
        let rule = if outcome.rule_id.is_empty() {
            "?"
        } else {
            &outcome.rule_id
        };
        println!("{status}  {rule:<4}  {}", outcome.file);
        println!("        {}", outcome.message);
    }
    let passed = outcomes.iter().filter(|outcome| outcome.passed).count();
    let tests = if outcomes.len() == 1 { "test" } else { "tests" };
    println!("{passed} of {} {tests} passed.", outcomes.len());
    Ok(passed == outcomes.len())
}
