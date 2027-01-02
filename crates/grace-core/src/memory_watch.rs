//! The Memory check, connected: [`check_all`] runs it after each scan, and
//! [`look`] lists what it finds in a project. The database remembers which
//! entries were compared, and which findings the person dismissed or took
//! out. It holds no words from a memory: those are read again each time.

use crate::config::Config;
use crate::discover::DiscoveryEnv;
use crate::fingerprint::fnv1a64;
use crate::keep::Keep;
use crate::memory_check::{
    self as memory, Entry, Finding, Places, Removed, Source, Sureness, Unread,
};
use crate::store::{Store, project_name};
use crate::{ToolId, listed, pages, panics, timefmt, verdict};
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

/// How Grace compares. Raise it when that changes, so she compares every
/// entry again.
const COMPARES: u32 = 1;

/// Which findings Home names and a notification tells of. The others wait on
/// the project's Rules tab.
pub const WORTH_A_LOOK: &[Sureness] = &[Sureness::Sure];

/// A finding, with what Grace remembers about it.
#[derive(Debug, Clone, Serialize)]
pub struct Found {
    #[serde(flatten)]
    pub finding: Finding,
    pub found_at: String,
    /// The person said it's fine.
    pub dismissed: bool,
    /// Grace took it out, and the AI wrote it down again.
    pub came_back: bool,
    #[serde(skip)]
    new: bool,
}

/// What the Memory check finds in a project now.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Look {
    /// The surest first.
    pub findings: Vec<Found>,
    pub unread: Vec<Unread>,
}

/// A finding that wasn't there at the last check.
#[derive(Debug, Clone)]
pub struct NewFinding {
    pub project: String,
    pub project_id: i64,
    pub finding: Finding,
}

#[derive(Debug, Default)]
pub struct Checked {
    pub new: Vec<NewFinding>,
    /// One for each project that couldn't be checked: its name, and why.
    pub errors: Vec<String>,
}

/// Where the memories are, for the tools that are switched on. claude-mem is
/// an add-on that writes down Claude Code's sessions, so it goes with that.
pub fn places(env: &DiscoveryEnv, config: &Config) -> Places {
    let mut places = Places::new(env);
    places.sources.retain(|source| {
        config.tool_enabled(match source {
            Source::ClaudeCode | Source::ClaudeMem => ToolId::ClaudeCode,
            Source::Codex => ToolId::Codex,
        })
    });
    places
}

/// The folders to watch besides the ones with sessions. Claude Code's memory
/// is among its sessions. claude-mem's database changes with every step of a
/// session, so that waits for the next scan.
pub fn folders(config: &Config, env: &DiscoveryEnv) -> Vec<PathBuf> {
    match config.tool_enabled(ToolId::Codex) {
        true => ["memories", "memories_v2"]
            .map(|name| env.codex_home.join(name))
            .to_vec(),
        false => Vec::new(),
    }
}

/// Checks every project's memories, and remembers what it finds, so each
/// finding is new once. A project that can't be checked never stops the rest.
pub fn check_all(store: &Store, config: &Config, env: &DiscoveryEnv) -> Checked {
    let mut checked = Checked::default();
    let projects = match store.list_projects() {
        Ok(projects) => projects,
        Err(err) => {
            checked.errors.push(format!("{err:#}"));
            return checked;
        }
    };
    let places = places(env, config);
    for project in projects {
        match panics::caught(|| look(store, &places, Path::new(&project.path))) {
            Ok(look) => {
                let new = look.findings.into_iter().filter(|found| found.new);
                checked.new.extend(new.map(|found| NewFinding {
                    project: project_name(&project.path),
                    project_id: project.id,
                    finding: found.finding,
                }));
            }
            Err(err) => checked.errors.push(format!("{}: {err:#}", project.name)),
        }
    }
    checked
}

/// [`check_all`] after a scan: what goes wrong is logged, and stops nothing.
pub fn check_or_log(store: &Store, config: &Config, env: &DiscoveryEnv) -> Vec<NewFinding> {
    let checked = check_all(store, config, env);
    for err in &checked.errors {
        eprintln!("Grace couldn't check the AIs' memories for {err}");
    }
    checked.new
}

/// What the database holds about one finding.
struct Row {
    rule: String,
    found_at: String,
    dismissed: bool,
    group: Option<i64>,
}

/// Compares the project's memories with its rules, and brings what Grace
/// remembers up to date. Entries she compared before are compared again only
/// when a rule changed or something was found in them.
pub fn look(store: &Store, places: &Places, project: &Path) -> Result<Look> {
    let path = project.to_string_lossy();
    let keep = Keep::load(project)?;
    let (memories, rules, words) = match &keep {
        Some(keep) => {
            let mut words = HashMap::new();
            for rule in keep.rules()? {
                words.insert(rule.id, fnv1a64(rule.text.as_bytes()));
            }
            for decision in keep.decisions()? {
                words.insert(decision.id, fnv1a64(decision.text.as_bytes()));
            }
            let rules = fnv1a64(format!("{COMPARES}\n{}", keep.to_text()).as_bytes());
            (memory::read(places, project), rules, words)
        }
        // Without rules, nothing can go against them.
        None => Default::default(),
    };

    // Immediate, so two checks at once take turns.
    let tx = store.conn().unchecked_transaction()?;
    let same_rules = tx
        .query_row(
            "SELECT rules FROM memory_checks WHERE project_path = ?1",
            [&path],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .is_some_and(|before| before == rules);
    let seen = seen(&tx, &path)?;
    let mut rows = rows(&tx, &path)?;
    let to_compare: Vec<Entry> = memories
        .entries
        .iter()
        .filter(|entry| {
            let known = rows.keys().any(|(key, _)| *key == entry.key);
            !same_rules || known || !seen.contains(&entry.key)
        })
        .cloned()
        .collect();
    let findings = match &keep {
        Some(keep) => memory::compare(&to_compare, keep, project)?,
        None => Vec::new(),
    };

    let now = timefmt::now_rfc3339();
    let mut found = Vec::new();
    for finding in findings {
        let rule = words.get(&finding.rule_id).cloned().unwrap_or_default();
        let before = rows.remove(&(finding.key.clone(), finding.rule_id.clone()));
        // For a rule that says something else now, it's another finding.
        let before = before.filter(|row| row.rule == rule);
        let new = before.is_none();
        let (found_at, dismissed, group) = match before {
            Some(row) => (row.found_at, row.dismissed, row.group),
            None => (now.clone(), false, None),
        };
        let group = match group {
            Some(group) if !undone(&tx, group)? => Some(group),
            _ => None,
        };
        tx.execute(
            "INSERT INTO memory_findings (project_path, key, rule_id, rule, sureness, found_at, group_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT DO UPDATE SET rule = ?4, sureness = ?5, found_at = ?6, group_id = ?7,
                 dismissed_at = CASE WHEN rule = ?4 THEN dismissed_at END",
            params![
                path,
                finding.key,
                finding.rule_id,
                rule,
                serde_json::to_value(finding.sureness)?.as_str(),
                found_at,
                group
            ],
        )?;
        found.push(Found {
            finding,
            found_at,
            dismissed,
            came_back: group.is_some(),
            new,
        });
    }

    // What's left was found before, and isn't there now.
    let here: BTreeSet<&str> = memories
        .entries
        .iter()
        .map(|one| one.key.as_str())
        .collect();
    let all_read = memories.unread.is_empty();
    for ((key, rule_id), row) in rows {
        // It could come back: by Undo, by the AI, or once it can be read.
        let could_return = row.dismissed || row.group.is_some() || !all_read;
        if !could_return {
            tx.execute(
                "DELETE FROM memory_findings WHERE project_path = ?1 AND key = ?2 AND rule_id = ?3",
                params![path, key, rule_id],
            )?;
        }
    }
    for key in &seen {
        // With other rules, one that can't be read now must be compared later.
        if !here.contains(key.as_str()) && (all_read || !same_rules) {
            tx.execute(
                "DELETE FROM memory_entries WHERE project_path = ?1 AND key = ?2",
                params![path, key],
            )?;
        }
    }
    for entry in memories
        .entries
        .iter()
        .filter(|one| !seen.contains(&one.key))
    {
        tx.execute(
            "INSERT OR IGNORE INTO memory_entries (project_path, key, source, first_seen)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                path,
                entry.key,
                serde_json::to_value(entry.source)?.as_str(),
                now
            ],
        )?;
    }
    if !same_rules {
        tx.execute(
            "INSERT OR REPLACE INTO memory_checks (project_path, rules, checked_at)
             VALUES (?1, ?2, ?3)",
            params![path, rules, now],
        )?;
    }
    tx.commit()?;
    Ok(Look {
        findings: found,
        unread: memories.unread,
    })
}

fn seen(db: &Connection, project: &str) -> Result<BTreeSet<String>> {
    let mut statement = db.prepare("SELECT key FROM memory_entries WHERE project_path = ?1")?;
    let keys = statement.query_map([project], |row| row.get(0))?;
    Ok(keys.collect::<rusqlite::Result<_>>()?)
}

/// The findings by their entry's key and their rule.
fn rows(db: &Connection, project: &str) -> Result<BTreeMap<(String, String), Row>> {
    let mut statement = db.prepare(
        "SELECT key, rule_id, rule, found_at, dismissed_at IS NOT NULL, group_id
         FROM memory_findings WHERE project_path = ?1",
    )?;
    let rows = statement.query_map([project], |row| {
        Ok((
            (row.get(0)?, row.get(1)?),
            Row {
                rule: row.get(2)?,
                found_at: row.get(3)?,
                dismissed: row.get(4)?,
                group: row.get(5)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn undone(db: &Connection, group: i64) -> Result<bool> {
    let open: Option<bool> = db
        .query_row(
            "SELECT undone_at IS NULL FROM change_groups WHERE id = ?1",
            [group],
            |row| row.get(0),
        )
        .optional()?;
    Ok(open != Some(true))
}

/// "It's fine": hides a finding, or shows it again. False when there's no
/// such finding.
pub fn dismiss(
    store: &Store,
    project: &Path,
    key: &str,
    rule_id: &str,
    dismissed: bool,
) -> Result<bool> {
    let when = dismissed.then(timefmt::now_rfc3339);
    let changed = store.conn().execute(
        "UPDATE memory_findings SET dismissed_at = ?4
         WHERE project_path = ?1 AND key = ?2 AND rule_id = ?3",
        params![project.to_string_lossy(), key, rule_id, when],
    )?;
    Ok(changed > 0)
}

/// Takes an entry out ([`memory::remove`]), and remembers which findings went
/// with it, so they aren't news when Undo or the AI brings them back.
pub fn take_out(
    store: &mut Store,
    grace_home: &Path,
    places: &Places,
    project: &Path,
    key: &str,
    agreed: &str,
) -> Result<Removed> {
    let keys = || -> BTreeSet<String> {
        let entries = memory::read(places, project).entries.into_iter();
        entries.map(|entry| entry.key).collect()
    };
    look(store, places, project)?;
    let before = keys();
    let removed = memory::remove(store, grace_home, places, project, key, agreed)?;
    let after = keys();
    for gone in before.difference(&after) {
        // In every project, since some memories are shared.
        store.conn().execute(
            "UPDATE memory_findings SET group_id = ?2 WHERE key = ?1",
            params![gone, removed.group_id],
        )?;
        store
            .conn()
            .execute("DELETE FROM memory_entries WHERE key = ?1", [gone])?;
    }
    Ok(removed)
}

/// The open findings of [`WORTH_A_LOOK`] in a project, as of the last check:
/// whose memory it is, and the rules it goes against. Reads no memory.
pub fn worth_a_look(store: &Store, project: &str) -> Result<Vec<(Source, Vec<String>)>> {
    // A finding can outlive its entry, in case it comes back.
    let mut statement = store.conn().prepare(
        "SELECT DISTINCT entry.source, finding.rule_id, finding.sureness
         FROM memory_findings finding
         JOIN memory_entries entry USING (project_path, key)
         WHERE project_path = ?1 AND finding.dismissed_at IS NULL
         ORDER BY finding.rule_id",
    )?;
    let rows = statement.query_map([project], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
    let rows: Vec<(String, String, String)> = rows.collect::<rusqlite::Result<_>>()?;
    let mut worth = Vec::new();
    for source in Source::ALL {
        let mut rules: Vec<String> = Vec::new();
        for (whose, rule, sureness) in &rows {
            let sure = WORTH_A_LOOK.iter().any(|one| *sureness == name(one));
            if sure && *whose == name(&source) && !rules.contains(rule) {
                rules.push(rule.clone());
            }
        }
        if !rules.is_empty() {
            worth.push((source, rules));
        }
    }
    Ok(worth)
}

/// How the database writes it.
fn name(one: &impl Serialize) -> String {
    let name = serde_json::to_value(one).unwrap_or_default();
    name.as_str().unwrap_or_default().to_string()
}

/// Where that notification leads: to the rules of the project, or to Home when
/// it's about several.
pub fn page(new: &[NewFinding]) -> String {
    let worth = new
        .iter()
        .filter(|one| WORTH_A_LOOK.contains(&one.finding.sureness));
    let projects: BTreeSet<i64> = worth.map(|one| one.project_id).collect();
    match Vec::from_iter(projects)[..] {
        [one] => pages::project(one),
        _ => pages::HOME.into(),
    }
}

/// One notification for what a check found: whose memory and which rule, or
/// how many. `None` when nothing of [`WORTH_A_LOOK`] is new.
pub fn notification(new: &[NewFinding]) -> Option<(String, String)> {
    let worth = new
        .iter()
        .filter(|one| WORTH_A_LOOK.contains(&one.finding.sureness));
    let worth: Vec<&NewFinding> = worth.collect();
    let first = worth.first()?;
    let (mut memories, mut projects) = (BTreeSet::new(), BTreeSet::new());
    let mut rules: Vec<&str> = Vec::new();
    for one in &worth {
        memories.insert((&one.project, &one.finding.key));
        projects.insert(one.project.as_str());
        rules.push(&one.finding.rule_id);
    }
    if memories.len() == 1 {
        return Some((
            format!(
                "{}'s memory goes against {}",
                first.finding.source.display_name(),
                listed(&rules)
            ),
            format!(
                "{}: it says {} Open Grace to see what to do.",
                first.project,
                verdict::quoted(&first.finding.says)
            ),
        ));
    }
    let place = match projects.len() {
        1 => first.project.clone(),
        count => format!("{count} projects"),
    };
    Some((
        format!("{} memories go against your rules", memories.len()),
        format!("In {place}. Open Grace to see what to do."),
    ))
}
