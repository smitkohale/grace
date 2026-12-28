//! The brief on start (spec §8.4): a short "where you left off" for each new
//! Claude Code session, in the projects where the person turned it on. Grace
//! writes it to `~/.grace/briefs` after every scan. Its hook only reads that
//! file, so the hook never opens the database, and the brief says when it was
//! written.

use crate::claude_settings::{self, HookPlan};
use crate::fingerprint::fnv1a64;
use crate::fixes::{self, AppliedSwitch, SwitchPlan};
use crate::paths;
use crate::resume;
use crate::store::{ProjectRow, Store};
use crate::timefmt;
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// One [`refresh`] at a time: the app's live check and a scan can end together.
static REFRESHING: Mutex<()> = Mutex::new(());

fn dir(grace_home: &Path) -> PathBuf {
    grace_home.join("briefs")
}

/// Where the brief for `folder` is kept.
fn file(grace_home: &Path, folder: &Path) -> PathBuf {
    let key = paths::folder_key(&folder.to_string_lossy());
    dir(grace_home).join(format!("{}.md", fnv1a64(key.as_bytes())))
}

/// Whether new sessions in `project` get a brief.
pub fn is_on(project: &Path) -> bool {
    claude_settings::installed_in(project).is_ok_and(|hooks| hooks.session_start_brief)
}

/// The brief a session starting now would get; `None` before the project's
/// first session.
pub fn text(store: &Store, project_id: i64, now_ms: i64) -> Result<Option<String>> {
    Ok(resume::card(store, project_id)?.map(|card| resume::brief(&card, now_ms)))
}

/// What turning a project's brief on or off would change: Grace's hooks in
/// its Claude Code settings. Turning it on is refused when Grace's hook
/// couldn't run.
pub fn plan(
    grace_home: &Path,
    cli: Option<&Path>,
    project: &ProjectRow,
    on: bool,
) -> Result<SwitchPlan> {
    if on {
        fixes::hook_ready(grace_home, cli)?;
    }
    let folder = Path::new(&project.path);
    let hooks = HookPlan {
        session_start_brief: on,
        ..claude_settings::installed_in(folder)?
    };
    let summary = match on {
        true => format!(
            "Tell each new Claude Code session in {} where you left off.",
            project.name
        ),
        false => format!(
            "Stop telling new Claude Code sessions in {} where you left off.",
            project.name
        ),
    };
    Ok(SwitchPlan {
        on,
        summary,
        changes: fixes::hook_settings(folder, grace_home, &hooks)?,
    })
}

/// Turns a project's brief on or off as one change group, and writes the
/// brief, so it works at once. Optional changes are made only when `files`
/// names them.
pub fn apply(
    store: &mut Store,
    grace_home: &Path,
    cli: Option<&Path>,
    project: &ProjectRow,
    on: bool,
    files: &[String],
    now_ms: i64,
) -> Result<AppliedSwitch> {
    let plan = plan(grace_home, cli, project, on)?;
    let applied = fixes::apply_switch(store, grace_home, cli, &project.path, plan, files)?;
    // The switch is made; if this fails, the next scan writes the brief.
    if let Err(err) = refresh(store, grace_home, now_ms) {
        log(&err);
    }
    Ok(applied)
}

/// [`refresh`] after a scan or an undo, neither of which fails with it: a
/// session gets the last brief written, which says when that was.
pub fn refresh_or_log(store: &Store, grace_home: &Path) {
    if let Err(err) = refresh(store, grace_home, timefmt::now_ms()) {
        log(&err);
    }
}

fn log(err: &anyhow::Error) {
    eprintln!("Grace couldn't write where you left off for new sessions: {err:#}");
}

/// Writes the brief of every project where it's on, as of now, and removes
/// the rest.
pub fn refresh(store: &Store, grace_home: &Path, now_ms: i64) -> Result<()> {
    let _one_at_a_time = REFRESHING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut kept = HashSet::new();
    for project in store.list_projects()? {
        let folder = Path::new(&project.path);
        if !is_on(folder) {
            continue;
        }
        if let Some(text) = text(store, project.id, now_ms)? {
            kept.insert(write(grace_home, folder, &text)?);
        }
    }
    let Ok(found) = fs::read_dir(dir(grace_home)) else {
        return Ok(());
    };
    for path in found.flatten().map(|entry| entry.path()) {
        if !kept.contains(&path) {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

/// The brief for a session in `folder`: that of the nearest project at or
/// above it that has one.
pub fn read(grace_home: &Path, folder: &Path) -> Result<Option<String>> {
    for folder in folder.ancestors() {
        let path = file(grace_home, folder);
        match fs::read_to_string(&path) {
            Ok(text) => return Ok(Some(text)),
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("couldn't read {}", path.display()));
            }
        }
    }
    Ok(None)
}

/// Written whole, then renamed into place, so a session starting at the same
/// moment never gets half a brief.
pub fn write(grace_home: &Path, folder: &Path, text: &str) -> Result<PathBuf> {
    let path = file(grace_home, folder);
    let dir = dir(grace_home);
    fs::create_dir_all(&dir).with_context(|| format!("couldn't create {}", dir.display()))?;
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, text)
        .and_then(|()| fs::rename(&temp, &path))
        .with_context(|| format!("couldn't write {}", path.display()))?;
    Ok(path)
}
