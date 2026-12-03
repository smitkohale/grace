//! `grace init`, `grace keep …` and `grace decide`: project rules from the
//! command line (spec §8.1). The app is the main way in; these are for power
//! users and automation.

use anyhow::{Context, Result, bail};
use grace_core::changes;
use grace_core::keep::{self, Keep};
use grace_core::store::Store;
use std::path::{Path, PathBuf};

/// The project folder: `--project`, or where the command runs.
pub fn project_dir(project: Option<PathBuf>) -> Result<PathBuf> {
    match project {
        Some(path) => Ok(path),
        None => std::env::current_dir().context("couldn't tell which folder this is"),
    }
}

fn existing(project: &Path) -> Result<Keep> {
    match Keep::load(project)? {
        Some(keep) => Ok(keep),
        None => bail!(
            "{} has no rules yet. Run `grace init` there first.",
            project.display()
        ),
    }
}

/// Creates `.grace/keep.toml`, importing the rules already written in AGENTS.md
/// and CLAUDE.md. Rules keep their IDs unless another file used the same one.
pub fn init(project: &Path) -> Result<()> {
    if let Some(keep) = Keep::load(project)? {
        println!("This project already has rules: {}", keep.path().display());
        return Ok(());
    }
    let name = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf())
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".to_string());
    let mut keep = Keep::create(project, &name);
    let mut sources = Vec::new();
    for file in ["AGENTS.md", "CLAUDE.md"] {
        let Ok(text) = std::fs::read_to_string(project.join(file)) else {
            continue;
        };
        let found = keep::import_rules(&text);
        if found.is_empty() {
            continue;
        }
        sources.push(file);
        for rule in found {
            if keep.rules()?.iter().any(|known| known.text == rule.text) {
                continue;
            }
            match &rule.id {
                Some(id) if !keep.rules()?.iter().any(|known| &known.id == id) => {
                    keep.add_rule_with_id(id, &rule.text, false)?;
                }
                _ => {
                    keep.add_rule(&rule.text, false)?;
                }
            }
        }
    }
    keep.save()?;
    let rules = keep.rules()?;
    if rules.is_empty() {
        println!(
            "Created {}. No rules found yet: add one with `grace keep add \"…\"`.",
            keep.path().display()
        );
    } else {
        println!(
            "Created {} with {} {} from {}:",
            keep.path().display(),
            rules.len(),
            if rules.len() == 1 { "rule" } else { "rules" },
            sources.join(" and ")
        );
        for rule in &rules {
            println!("  {}  {}", rule.id, rule.text);
        }
    }
    Ok(())
}

pub fn add(project: &Path, text: &str, pin: bool) -> Result<()> {
    let mut keep = existing(project)?;
    let id = keep.add_rule(text, pin)?;
    keep.save()?;
    let rule = keep.rules()?.into_iter().find(|rule| rule.id == id);
    println!(
        "Added {id}: {}",
        rule.map(|rule| rule.text).unwrap_or_default()
    );
    Ok(())
}

pub fn decide(project: &Path, text: &str) -> Result<()> {
    let mut keep = existing(project)?;
    let today = &grace_core::timefmt::now_rfc3339()[..10];
    let id = keep.add_decision(text, today)?;
    keep.save()?;
    let decision = keep.decisions()?.into_iter().find(|d| d.id == id);
    println!(
        "Recorded {id}: {}",
        decision.map(|d| d.text).unwrap_or_default()
    );
    Ok(())
}

pub fn list(project: &Path, json: bool) -> Result<()> {
    let rules = existing(project)?.rules()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&rules)?);
    } else if rules.is_empty() {
        println!("No rules yet. Add one with `grace keep add \"…\"`.");
    } else {
        for rule in &rules {
            let pin = if rule.pinned { " (pinned)" } else { "" };
            println!("{}  {}{pin}", rule.id, rule.text);
        }
    }
    Ok(())
}

/// Shows the block Grace would write into AGENTS.md, and with `yes` writes it,
/// keeping a backup that `grace undo` restores.
pub fn sync(project: &Path, yes: bool) -> Result<()> {
    let rules = existing(project)?.rules()?;
    let path = project.join("AGENTS.md");
    let current = std::fs::read_to_string(&path).ok();
    let updated = keep::apply_block(current.as_deref(), &rules)?;
    if current.as_deref() == Some(updated.as_str()) {
        println!("AGENTS.md already has these rules.");
        return Ok(());
    }
    if !yes {
        println!(
            "Grace would set this block in {}:
",
            path.display()
        );
        println!(
            "{}
",
            keep::render_block(&rules)
        );
        println!("Nothing was changed. Run again with --yes to write it; you can undo it later.");
        return Ok(());
    }
    let (mut store, grace_home) = open_store()?;
    let summary = if current.is_some() {
        "Updated the rules block in AGENTS.md"
    } else {
        "Created AGENTS.md with a rules block"
    };
    if let Some(change) = changes::write_file(&mut store, &grace_home, &path, &updated, summary)? {
        println!(
            "{summary} ({} rules). Undo with `grace undo {}`.",
            rules.len(),
            change.id
        );
    }
    Ok(())
}

/// What Grace changed outside its own folder, newest first.
pub fn list_changes() -> Result<()> {
    let (store, _) = open_store()?;
    let all = changes::list(&store)?;
    if all.is_empty() {
        println!("Grace hasn't changed any of your files.");
    }
    for change in all {
        let state = if change.undone_at.is_some() {
            "  (undone)"
        } else {
            ""
        };
        println!(
            "{}  {}  {}  {}{state}",
            change.id,
            &change.made_at[..10.min(change.made_at.len())],
            change.summary,
            change.path
        );
    }
    Ok(())
}

pub fn undo(id: i64) -> Result<()> {
    let (mut store, _) = open_store()?;
    let change = changes::undo(&mut store, id)?;
    println!("Undid change {id}: {} is back the way it was.", change.path);
    Ok(())
}

fn open_store() -> Result<(Store, PathBuf)> {
    let grace_home = grace_core::paths::grace_home();
    let store = Store::open(&grace_home.join("grace.db"))?;
    Ok((store, grace_home))
}
