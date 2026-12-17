//! `grace resume`: where you left off in a project, from the terminal
//! (spec §8.4). The app's Home screen is the main way in.

use crate::output;
use crate::problems::checked_store;
use crate::rules::{canonical, comparable, open_store};
use anyhow::{Context, Result, bail};
use grace_core::resume;
use grace_core::store::ProjectRow;
use grace_core::timefmt;
use std::path::Path;

/// Prints a project's card, with its uncommitted changes from git.
pub fn resume(project: Option<String>, json: bool, no_scan: bool) -> Result<()> {
    let store = match no_scan {
        true => open_store()?.0,
        false => checked_store()?,
    };
    let projects = store.list_projects()?;
    let here = std::env::current_dir()?;
    let Some(found) = pick(&projects, project.as_deref(), &here) else {
        match project {
            Some(name) => bail!(
                "Grace hasn't seen an AI session in a project called “{name}”. `grace sessions` lists the sessions it has."
            ),
            None => bail!(
                "Grace hasn't seen any AI sessions yet. Start a chat in Claude Code and Grace will pick it up."
            ),
        }
    };
    let mut card = resume::card(&store, found.id)?
        .with_context(|| format!("Grace has no session for {} yet.", found.name))?;
    let uncommitted = resume::uncommitted(Path::new(&card.project.path));
    resume::with_uncommitted(&mut card, uncommitted);
    if json {
        println!("{}", serde_json::to_string_pretty(&card)?);
    } else {
        print!("{}", output::resume(&card, timefmt::now_ms()));
    }
    Ok(())
}

/// The project to show: the one named, by name or folder; otherwise the one
/// this folder is in; otherwise the one worked on last.
fn pick<'a>(
    projects: &'a [ProjectRow],
    wanted: Option<&str>,
    here: &Path,
) -> Option<&'a ProjectRow> {
    if let Some(wanted) = wanted {
        let folder = comparable(&canonical(Path::new(wanted)));
        return projects
            .iter()
            .find(|project| project.name.eq_ignore_ascii_case(wanted.trim()))
            .or_else(|| {
                projects
                    .iter()
                    .find(|project| comparable(&project.path) == folder)
            });
    }
    let here = comparable(&canonical(here));
    projects
        .iter()
        .filter(|project| {
            let path = comparable(&project.path);
            here == path || here.starts_with(&format!("{path}/"))
        })
        .max_by_key(|project| project.path.len())
        .or_else(|| projects.first())
}
