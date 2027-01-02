//! `grace resume`: where you left off in a project, from the terminal
//! (spec §8.4). The app's Home screen is the main way in.

use crate::output;
use crate::problems::checked_store;
use crate::rules::{canonical, comparable, open_store};
use anyhow::{Context, Result, bail};
use grace_core::config::Config;
use grace_core::discover::{self, DiscoveryEnv};
use grace_core::store::ProjectRow;
use grace_core::timefmt;
use grace_core::{resume, tasks};
use std::path::Path;

/// Prints a project's card, with its uncommitted changes from git.
pub fn resume(project: Option<String>, json: bool, no_scan: bool) -> Result<()> {
    let store = store(no_scan)?;
    let found = project_for(&store, project)?;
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

/// `grace tasks`: one project's tasks, the agents' and yours.
pub fn list_tasks(project: Option<String>, json: bool, no_scan: bool) -> Result<()> {
    let store = store(no_scan)?;
    let found = project_for(&store, project)?;
    let list = tasks::list(&store, &found.path)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else {
        print!("{}", output::tasks(&found.name, &list, timefmt::now_ms()));
    }
    Ok(())
}

/// `grace tasks add`.
pub fn add_task(text: &str, project: Option<String>, no_scan: bool) -> Result<()> {
    let store = store(no_scan)?;
    let found = project_for(&store, project)?;
    let task = tasks::add(&store, &found.path, text)?;
    println!("Added task {} to {}: {}", task.id, found.name, task.text);
    Ok(())
}

/// `grace tasks done`, or with `--undo`, not done.
pub fn finish_task(id: i64, undo: bool, no_scan: bool) -> Result<()> {
    let store = store(no_scan)?;
    let Some(task) = tasks::set_done(&store, id, !undo)? else {
        bail!("There's no task {id}. `grace tasks` lists them with their numbers.");
    };
    match undo {
        false => println!("Done: {}", task.text),
        true => println!("Not done: {}", task.text),
    }
    Ok(())
}

pub fn store(no_scan: bool) -> Result<grace_core::store::Store> {
    Ok(match no_scan {
        true => open_store()?.0,
        false => checked_store()?,
    })
}

/// The project named, the one this folder is in, or the latest.
pub fn project_for(
    store: &grace_core::store::Store,
    project: Option<String>,
) -> Result<ProjectRow> {
    let projects = store.list_projects()?;
    let here = std::env::current_dir()?;
    match pick(&projects, project.as_deref(), &here) {
        Some(found) => Ok(found.clone()),
        None => match project {
            Some(name) => bail!(
                "Grace hasn't seen an AI session in a project called “{name}”. `grace sessions` lists the sessions it has."
            ),
            None => bail!("Grace hasn't seen any AI sessions yet. {}", how_to_start()?),
        },
    }
}

/// What to do when there's nothing to show yet, naming the AIs that Grace
/// reads: the ones on this computer, if there are any.
pub fn how_to_start() -> Result<String> {
    let env = DiscoveryEnv::from_system();
    let readers = discover::readers(&env, &Config::load(&env.grace_home)?);
    let on: Vec<_> = readers.iter().filter(|reader| reader.on).collect();
    let anywhere = !on.iter().any(|reader| reader.found);
    let names: Vec<&str> = on
        .iter()
        .filter(|reader| reader.found || anywhere)
        .map(|reader| reader.name.as_str())
        .collect();
    Ok(match names.is_empty() {
        true => "Grace isn't reading any AI's sessions. Turn one on in the app, under Connections."
            .to_string(),
        false => format!(
            "Start a chat in {} and Grace will pick it up.",
            names.join(" or ")
        ),
    })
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
    let around = |path: String| {
        let path = comparable(&path);
        here == path || here.starts_with(&format!("{path}/"))
    };
    let named = projects.iter().filter(|one| around(one.path.clone()));
    // The AI can have named it otherwise: through a link, or on Windows with
    // short names. Without this, the command would go to another project.
    let really = || {
        let found = projects.iter();
        let found = found.filter(|one| around(canonical(Path::new(&one.path))));
        found.max_by_key(|one| one.path.len())
    };
    named
        .max_by_key(|one| one.path.len())
        .or_else(really)
        .or_else(|| projects.first())
}
