//! `grace memory`: what AIs wrote down that goes against the project's rules
//! (spec §8.8), and taking it out.

use crate::chat::yes;
use crate::rules::{canonical, comparable, existing, open_store, project_dir};
use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::memory_check::{self as memory, Places, Source, Sureness};
use grace_core::memory_watch::{self as watch, Found};
use grace_core::store::Store;
use std::path::{Path, PathBuf};

#[derive(Args)]
pub struct Options {
    #[command(subcommand)]
    action: Option<Action>,
    /// The project folder (default: this folder).
    #[arg(long, global = true)]
    project: Option<PathBuf>,
    /// Print JSON instead of a list.
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
enum Action {
    /// Take one out of the AI's memory. Shows what goes, and asks you; you
    /// can undo it later.
    Remove {
        /// Its key, from `grace memory`.
        key: String,
        /// Don't ask.
        #[arg(long)]
        yes: bool,
    },
    /// Say that one is fine, so it isn't listed any more.
    Dismiss {
        /// Its key, from `grace memory`.
        key: String,
        /// List it again.
        #[arg(long)]
        undo: bool,
    },
}

/// Returns whether all is fine.
pub fn run(options: Options) -> Result<bool> {
    let (store, grace_home) = open_store()?;
    let project = known(&store, &project_dir(options.project)?)?;
    existing(&project)?;
    let env = DiscoveryEnv::from_system();
    let places = watch::places(&env, &Config::load(&grace_home)?);
    match options.action {
        None => list(&store, &places, &project, options.json),
        Some(Action::Remove { key, yes }) => {
            remove(store, &grace_home, &places, &project, &key, yes)?;
            Ok(true)
        }
        Some(Action::Dismiss { key, undo }) => {
            dismiss(&store, &places, &project, &key, undo)?;
            Ok(true)
        }
    }
}

/// The folder as Grace knows it from its sessions, so that the app and this
/// command remember the same things.
fn known(store: &Store, folder: &Path) -> Result<PathBuf> {
    let wanted = comparable(&canonical(folder));
    let mut projects = store.list_projects()?.into_iter();
    let found = projects.find(|project| comparable(&project.path) == wanted);
    Ok(match found {
        Some(project) => PathBuf::from(project.path),
        None => std::path::absolute(folder)?,
    })
}

fn list(store: &Store, places: &Places, project: &Path, json: bool) -> Result<bool> {
    let look = watch::look(store, places, project)?;
    let (fine, open): (Vec<&Found>, Vec<&Found>) =
        look.findings.iter().partition(|found| found.dismissed);
    if json {
        println!("{}", serde_json::to_string_pretty(&look)?);
        return Ok(open.is_empty());
    }
    for unread in &look.unread {
        eprintln!("{}: {}", unread.path, unread.why);
    }
    if open.is_empty() {
        println!("Nothing in your AIs' memories goes against your rules.");
    }
    for (at, found) in open.iter().enumerate() {
        println!("{}{}", if at == 0 { "" } else { "\n" }, card(found));
    }
    if !fine.is_empty() {
        println!(
            "\nNot listed: {} that you said is fine. `--json` shows all.",
            fine.len()
        );
    }
    Ok(open.is_empty())
}

fn card(found: &Found) -> String {
    let finding = &found.finding;
    let sure = match finding.sureness {
        Sureness::Sure => "Sure",
        Sureness::Likely => "Likely",
    };
    let place = match (finding.memory.line, finding.memory.row) {
        (Some(line), _) => format!("{}, line {line}", finding.memory.path),
        (None, Some(row)) => format!("{}, row {row}", finding.memory.path),
        (None, None) => finding.memory.path.clone(),
    };
    let mut lines = vec![
        finding.summary.clone(),
        format!("  {sure}: {}", finding.because),
        format!("  {place}"),
    ];
    if found.came_back {
        let app = finding.source.display_name();
        lines.push(format!(
            "  You took this out before, and {app} wrote it down again. Tell {app} to forget it."
        ));
    }
    lines.push(match finding.source {
        Source::ClaudeMem => "  Delete it in claude-mem.".to_string(),
        _ => format!("  Take it out: grace memory remove {}", finding.key),
    });
    lines.push(format!(
        "  It's fine:   grace memory dismiss {}",
        finding.key
    ));
    lines.join("\n")
}

fn remove(
    mut store: Store,
    grace_home: &Path,
    places: &Places,
    project: &Path,
    key: &str,
    agreed: bool,
) -> Result<()> {
    let plan = memory::plan_removal(places, project, key)?;
    println!("{}", plan.summary);
    for part in &plan.parts {
        println!("\n  {}, line {}", part.path, part.lines.0);
        for line in part.text.lines() {
            println!("  - {line}");
        }
    }
    if let Some(note) = &plan.note {
        println!("\n{note}");
    }
    if !agreed && !yes("\nTake it out? [y/N] ")? {
        println!("Nothing was changed.");
        return Ok(());
    }
    let removed = watch::take_out(&mut store, grace_home, places, project, key, &plan.token)?;
    let undo: Vec<String> = removed
        .changes
        .iter()
        .map(|change| format!("`grace undo {}`", change.id))
        .collect();
    println!(
        "It's out. To put it back: {}, or Undo in the app, on Connections.",
        undo.join(" and ")
    );
    Ok(())
}

fn dismiss(store: &Store, places: &Places, project: &Path, key: &str, undo: bool) -> Result<()> {
    let look = watch::look(store, places, project)?;
    let found = look.findings.iter().filter(|one| one.finding.key == key);
    let mut any = false;
    for one in found {
        any |= watch::dismiss(store, project, key, &one.finding.rule_id, !undo)?;
    }
    match (any, undo) {
        (false, _) => {
            bail!("There's nothing with the key {key}. `grace memory` lists what there is.")
        }
        (true, false) => println!(
            "Fine. It isn't listed any more. To list it again: grace memory dismiss {key} --undo"
        ),
        (true, true) => println!("It's listed again."),
    }
    Ok(())
}
