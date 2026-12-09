//! `grace why`, `grace flag` and `grace incidents`: the rules your AIs broke,
//! and why (spec §8.3). The app's Problems screen is the main way in.

use crate::output;
use crate::rules::{canonical, comparable, find_session, scanned_store};
use anyhow::{Context, Result};
use grace_core::incidents;
use grace_core::store::Store;
use std::path::{Path, PathBuf};

/// The store, with new session data read and new breaks found. Projects and
/// sessions that couldn't be checked are named on stderr.
fn checked_store() -> Result<Store> {
    let (mut store, grace_home) = scanned_store()?;
    let found = incidents::find_breaks(&mut store, &grace_home)?;
    for error in &found.errors {
        eprintln!("Couldn't check for broken rules: {error}");
    }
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
            "Grace hasn't found {rule} broken in this session. If it was, flag the turn where it happened: grace flag {rule} --turn N \"what went wrong\""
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
            one.verdict.label()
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
