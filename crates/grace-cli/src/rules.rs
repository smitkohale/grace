//! `grace init`, `grace keep …` and `grace decide`: project rules from the
//! command line (spec §8.1). The app is the main way in; these are for power
//! users and automation.

use anyhow::{Context, Result, anyhow, bail};
use grace_core::changes;
use grace_core::checks::{Check, CheckKind, Compiled};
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
    let sources: Vec<&str> = ["AGENTS.md", "CLAUDE.md"]
        .into_iter()
        .filter(|file| {
            std::fs::read_to_string(project.join(file))
                .is_ok_and(|text| !keep::import_rules(&text).is_empty())
        })
        .collect();
    let suggested: Vec<(Option<String>, String, bool)> = keep::suggested_rules(project)
        .into_iter()
        .map(|rule| (rule.id, rule.text, false))
        .collect();
    let keep = keep::create_with(project, &name, &suggested)?;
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

/// Adds a rule, with a watched check when `check` is given (`KIND=VALUE`).
/// Nothing is saved unless both the rule and its check are good.
pub fn add(project: &Path, text: &str, pin: bool, check: Option<&str>) -> Result<()> {
    let check = check.map(parse_check).transpose()?;
    let mut keep = existing(project)?;
    let id = keep.add_rule(text, pin)?;
    if let Some(check) = &check {
        keep.set_check(&id, Some(check))?;
    }
    keep.save()?;
    let rule = keep.rules()?.into_iter().find(|rule| rule.id == id);
    println!(
        "Added {id}: {}",
        rule.map(|rule| rule.text).unwrap_or_default()
    );
    if check.is_some() {
        println!(
            "Grace will look for breaks of {id} in every scan. To block them before they run, turn on Block in the Grace app."
        );
    }
    Ok(())
}

const CHECK_FORMS: &str = "A check looks like bash_forbid=PATTERN, path_forbid=GLOB, text_forbid=PATTERN or require_before=FIRST => THEN.";

/// `KIND=VALUE` from the command line, as a watched check.
fn parse_check(text: &str) -> Result<Check> {
    let Some((kind, value)) = text.split_once('=') else {
        bail!("{text:?} isn't a check. {CHECK_FORMS}");
    };
    let value = value.trim().to_string();
    let kind = match kind.trim() {
        "bash_forbid" => CheckKind::BashForbid { pattern: value },
        "path_forbid" => CheckKind::PathForbid { glob: value },
        "text_forbid" => CheckKind::TextForbid { pattern: value },
        "require_before" => {
            let Some((first, then)) = value.split_once("=>") else {
                bail!(
                    "require_before needs both commands, like require_before=pnpm test => git commit."
                );
            };
            CheckKind::RequireBefore {
                first: first.trim().to_string(),
                then: then.trim().to_string(),
            }
        }
        other => bail!("{other:?} isn't a kind of check. {CHECK_FORMS}"),
    };
    let check = Check { kind, block: false };
    Compiled::new(&check, &[]).map_err(|err| {
        anyhow!("That check has a pattern Grace can't read: {err}. Nothing was added.")
    })?;
    Ok(check)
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
    let keep = existing(project)?;
    let rules = keep.rules()?;
    let decisions = keep.decisions()?;
    let path = project.join("AGENTS.md");
    let current = std::fs::read_to_string(&path).ok();
    let updated = keep::apply_block(current.as_deref(), &rules, &decisions)?;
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
            keep::render_block(&rules, &decisions)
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
    let (mut store, grace_home) = open_store()?;
    let change = changes::undo(&mut store, &grace_home, id)?;
    println!("Undid change {id}: {} is back the way it was.", change.path);
    Ok(())
}

pub(crate) fn open_store() -> Result<(Store, PathBuf)> {
    let grace_home = grace_core::paths::grace_home();
    let store = Store::open(&grace_home.join("grace.db"))?;
    Ok((store, grace_home))
}

/// Checks a session against the project's rules (spec §8.2). Returns whether a
/// pinned rule was lost after the latest context change, for the exit code.
pub fn manifest(project: &Path, session: Option<String>, json: bool) -> Result<bool> {
    use grace_core::ToolId;
    use grace_core::manifest::{self as check, Status};

    let keep = existing(project)?;
    let rules = keep.rules()?;
    let (store, _) = scanned_store()?;
    let row = find_session(&store, project, session.as_deref())?;
    let found = check::check_session(&store, row.id, &rules, Some(project))?;
    check::save(&store, &found)?;
    let lost: Vec<String> = found
        .pinned_lost()
        .iter()
        .map(|d| d.rule_id.clone())
        .collect();

    if json {
        println!("{}", serde_json::to_string_pretty(&found)?);
        return Ok(!lost.is_empty());
    }
    let title = row.title.as_deref().unwrap_or("Untitled session");
    println!(
        "{title}: {} context {}, checked against {} {}",
        found.checks.len(),
        if found.checks.len() == 1 {
            "change"
        } else {
            "changes"
        },
        rules.len(),
        if rules.len() == 1 { "rule" } else { "rules" },
    );
    if let Some(note) = &found.shadowing {
        println!("{note}");
    }
    // Codex keeps no requests. What its model had shows in its answers.
    let sent = match row.tool {
        ToolId::Codex => "answer",
        _ => "request",
    };
    let place = row.tool.place();
    // Antigravity keeps the last request only, not the first after a change.
    let which = match row.tool {
        ToolId::Antigravity => "last request on record",
        ToolId::Codex => "first answer",
        _ => "first request",
    };
    for c in &found.checks {
        let label = match c.kind.as_str() {
            "session_start" => "Session started",
            "compaction" => "Context compacted",
            "resume" => "Continued from an earlier session",
            "model_switch" => "Model changed",
            "instructions_changed" => "AGENTS.md changed",
            "handoff" => "Handed off",
            other => other,
        };
        match c.request_line {
            None => println!(
                "\n{label} ({place} {}): not checked yet, no {sent} after it",
                c.line_no
            ),
            Some(request) => {
                let loaded = if c.files_loaded.is_empty() {
                    String::new()
                } else {
                    format!("; loaded {}", c.files_loaded.join(", "))
                };
                let which = match &c.missing {
                    Some(_) if row.tool == ToolId::Antigravity => "first answer",
                    _ => which,
                };
                println!(
                    "\n{label} ({place} {}): {which} at {place} {request}{loaded}",
                    c.line_no
                );
            }
        }
        if let Some(why) = &c.missing {
            println!("  {why}");
        }
        for d in &c.deliveries {
            let status = match d.status {
                Status::Reached => "reached",
                Status::CutShort => "cut short",
                Status::Changed => "changed",
                Status::Lost => "lost",
                Status::NotOnRecord => "couldn't check",
            };
            let pin = if d.pinned { " (pinned)" } else { "" };
            println!("  {}  {status}{pin}", d.rule_id);
        }
    }
    if !lost.is_empty() {
        println!(
            "\nPinned {} lost after the latest context change: {}.",
            if lost.len() == 1 { "rule" } else { "rules" },
            lost.join(", ")
        );
    }
    Ok(!lost.is_empty())
}

/// The store, with new session data read first. What couldn't be read is named
/// on stderr.
pub(crate) fn scanned_store() -> Result<(Store, PathBuf)> {
    use grace_core::Redactor;
    use grace_core::config::Config;
    use grace_core::discover::DiscoveryEnv;
    use grace_core::scan;

    let env = DiscoveryEnv::from_system();
    let config = Config::load(&env.grace_home)?;
    let mut store = Store::open(&env.grace_home.join("grace.db"))?;
    let adapters = scan::adapters_for(&config, &env);
    let redactor = Redactor::new(config.redact_emails);
    let report = scan::scan(&mut store, &adapters, &redactor, &mut |_| {})?;
    for unread in &report.unread {
        eprintln!("Couldn't read {unread}");
    }
    for error in &report.errors {
        eprintln!("Couldn't read a session: {error}");
    }
    Ok((store, env.grace_home))
}

/// The session `--session` names (by its ID or Grace's number), or else the
/// project's most recent one.
pub(crate) fn find_session(
    store: &Store,
    project: &Path,
    session: Option<&str>,
) -> Result<grace_core::store::SessionRow> {
    use grace_core::store::SessionQuery;

    let row = match session {
        Some(wanted) => {
            let rows = store.list_sessions(&SessionQuery {
                limit: 10_000,
                ..SessionQuery::default()
            })?;
            match rows.into_iter().find(|row| row.session_id == wanted) {
                Some(row) => Some(row),
                None => match wanted.parse() {
                    Ok(number) => store.session(number)?,
                    Err(_) => None,
                },
            }
        }
        None => {
            let wanted = comparable(&canonical(project));
            let mut projects = store.list_projects()?.into_iter();
            match projects.find(|row| comparable(&row.path) == wanted) {
                // Asked by project: a session that moved elsewhere since is
                // still this project's here.
                Some(row) => store
                    .list_sessions(&SessionQuery {
                        project: Some(row.path),
                        limit: 1,
                        ..SessionQuery::default()
                    })?
                    .pop(),
                None => None,
            }
        }
    };
    row.ok_or_else(|| {
        anyhow!(
            "No session found{}. Pass --session with an ID from `grace sessions`.",
            if session.is_some() {
                " with that ID"
            } else {
                " for this project"
            }
        )
    })
}

/// The folder's full name, when it exists.
pub(crate) fn canonical(folder: &Path) -> String {
    folder
        .canonicalize()
        .unwrap_or_else(|_| folder.to_path_buf())
        .display()
        .to_string()
}

/// A path written for comparing: forward slashes, lowercase, no trailing slash.
pub(crate) fn comparable(path: &str) -> String {
    path.trim_start_matches(r"\\?\")
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}
