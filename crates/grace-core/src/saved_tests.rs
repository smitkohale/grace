//! The tests Grace saves with her fixes, checked by herself: after a scan that
//! saw something they rest on change, and otherwise once a day. One that fails
//! leads back to the problem it came from, where Fix it is offered again.
//!
//! A project can come from anyone, and so can its `.grace/tests`. Only the
//! tests that Grace wrote on this computer, with a fix that still stands, run
//! here. `grace test` runs them all.

use crate::config::Config;
use crate::discover::DiscoveryEnv;
use crate::fingerprint::fnv1a64;
use crate::hooks::Hooks;
use crate::store::{Store, project_name};
use crate::{claude_settings, codex_settings, files, keep, pages, panics, regression, timefmt};
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::path::{Path, PathBuf};

const DAY_MS: i64 = 86_400_000;

/// A saved test that no longer holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failed {
    /// The problem whose fix saved it.
    pub incident_id: i64,
    pub rule_id: String,
    /// In the project, such as `.grace/tests/2026-12-01-R1.toml`.
    pub file: String,
    /// What no longer holds, in plain words.
    pub message: String,
}

/// One nobody was told of yet.
#[derive(Debug, Clone)]
pub struct NewFailure {
    pub project: String,
    pub failed: Failed,
}

/// A problem whose fix stands, and the test saved with it.
struct Saved {
    incident_id: i64,
    group: i64,
    path: PathBuf,
}

/// [`check`] for every project. What goes wrong is logged, and stops nothing.
pub fn check_or_log(store: &Store, config: &Config, env: &DiscoveryEnv) {
    let hooks = Hooks::new(env, config, None);
    let projects = store.list_projects().unwrap_or_else(|err| {
        eprintln!("Grace couldn't check her saved tests: {err:#}");
        Vec::new()
    });
    for project in projects {
        if let Err(err) = panics::caught(|| check(store, &hooks, &project.path)) {
            eprintln!(
                "Grace couldn't check the tests of {}: {err:#}",
                project.name
            );
        }
    }
}

/// Checks the project's saved tests, if anything they rest on changed or a day
/// went by, and remembers which ones fail.
pub fn check(store: &Store, hooks: &Hooks, project_path: &str) -> Result<()> {
    let saved = saved(store, project_path)?;
    let project = Path::new(project_path);
    // A folder that's away, as on a drive that's unplugged, says nothing.
    if saved.is_empty() || !project.is_dir() {
        return Ok(());
    }
    let around = around(project, hooks);
    let now = timefmt::now_ms();
    let mut tester = regression::Tester::new(project, hooks);
    for one in saved {
        let text = files::readable_up_to(&one.path, regression::MAX_BYTES);
        let place = one.path.symlink_metadata().ok();
        let place = place.map(|place| (place.is_file(), place.len()));
        let inputs = format!("{around}\n{}\n{place:?}\n{text:?}", one.group);
        let inputs = fnv1a64(inputs.as_bytes());
        let before: Option<(String, String)> = store
            .conn()
            .query_row(
                "SELECT inputs, checked_at FROM saved_tests WHERE incident_id = ?1",
                [one.incident_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let fresh = before.is_some_and(|(seen, at)| {
            let age = timefmt::parse_rfc3339_ms(&at).map(|at| now - at);
            seen == inputs && age.is_some_and(|age| (0..DAY_MS).contains(&age))
        });
        if fresh {
            continue;
        }
        // Without its file there's nothing left to check.
        let outcome = place.is_some().then(|| tester.run(&one.path));
        let failed = outcome.filter(|outcome| !outcome.passed);
        store.conn().execute(
            "INSERT INTO saved_tests (incident_id, inputs, checked_at, failed)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (incident_id) DO UPDATE SET inputs = ?2, checked_at = ?3, failed = ?4,
                 told = told AND ?4 IS NOT NULL,
                 fine = fine AND failed IS ?4",
            params![
                one.incident_id,
                inputs,
                timefmt::format_rfc3339_ms(now),
                failed.map(|outcome| outcome.message)
            ],
        )?;
    }
    Ok(())
}

/// The tests that Grace saved in the project, by the fixes that stand.
fn saved(store: &Store, project_path: &str) -> Result<Vec<Saved>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT i.id, g.id, c.path
         FROM incidents i
         JOIN change_groups g ON g.id = i.fix_group AND g.undone_at IS NULL
         JOIN changes c ON c.group_id = g.id AND c.undone_at IS NULL
         WHERE i.project_path = ?1
         ORDER BY i.id",
    )?;
    let rows = statement.query_map([project_path], |row| {
        Ok(Saved {
            incident_id: row.get(0)?,
            group: row.get(1)?,
            path: PathBuf::from(row.get::<_, String>(2)?),
        })
    })?;
    let tests = regression::tests_dir(Path::new(project_path));
    let mut saved: Vec<Saved> = rows.collect::<rusqlite::Result<_>>()?;
    // The fix's other files are in the same group.
    saved.retain(|one| one.path.parent() == Some(tests.as_path()));
    Ok(saved)
}

/// Stands for everything the project's tests rest on, besides themselves: its
/// rules, the AIs' settings, and whether the hooks' program is there.
fn around(project: &Path, hooks: &Hooks) -> String {
    let mut files = vec![
        keep::Keep::path_for(project),
        project.join("AGENTS.md"),
        claude_settings::settings_path(project),
        codex_settings::hooks_path(&hooks.codex_home),
    ];
    files.extend(keep::CLAUDE_FILES.map(|(file, _)| project.join(file)));
    let texts: Vec<_> = files.iter().map(|path| files::readable(path)).collect();
    let (codex, gone) = (hooks.states_in_codex(), hooks.program_is_missing());
    fnv1a64(format!("{texts:?}\n{codex:?}\n{gone}").as_bytes())
}

/// The project's saved tests that failed at the last check, without the ones
/// that the person said are fine.
pub fn failed(store: &Store, project_path: &str) -> Result<Vec<Failed>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT i.rule_id, t.failed FROM saved_tests t JOIN incidents i ON i.id = t.incident_id
         WHERE t.incident_id = ?1 AND t.failed IS NOT NULL AND NOT t.fine",
    )?;
    let mut failed = Vec::new();
    for one in saved(store, project_path)? {
        let found = statement
            .query_row([one.incident_id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .optional()?;
        let name = one.path.file_name().unwrap_or_default().to_string_lossy();
        failed.extend(found.map(|(rule_id, message)| Failed {
            incident_id: one.incident_id,
            rule_id,
            file: format!(".grace/tests/{name}"),
            message,
        }));
    }
    Ok(failed)
}

/// The failed test of this problem's fix, if there's one.
pub fn of(store: &Store, project_path: &str, incident_id: i64) -> Result<Option<Failed>> {
    let mut failed = failed(store, project_path)?.into_iter();
    Ok(failed.find(|one| one.incident_id == incident_id))
}

/// The failed tests nobody was told of, which counts as telling.
pub fn untold(store: &Store) -> Result<Vec<NewFailure>> {
    let tx = store.conn().unchecked_transaction()?;
    let mut new = Vec::new();
    for project in store.list_projects()? {
        for failed in failed(store, &project.path)? {
            let first = tx.execute(
                "UPDATE saved_tests SET told = 1 WHERE incident_id = ?1 AND NOT told",
                [failed.incident_id],
            )?;
            if first == 1 {
                new.push(NewFailure {
                    project: project_name(&project.path),
                    failed,
                });
            }
        }
    }
    tx.commit()?;
    Ok(new)
}

/// "It's fine like this": ends the alert, until something else fails. False
/// when nothing failed there.
pub fn dismiss(store: &Store, incident_id: i64) -> Result<bool> {
    let changed = store.conn().execute(
        "UPDATE saved_tests SET fine = 1 WHERE incident_id = ?1 AND failed IS NOT NULL",
        [incident_id],
    )?;
    Ok(changed == 1)
}

/// One notification for all of them. `None` when there are none.
pub fn notification(new: &[NewFailure]) -> Option<(String, String)> {
    let first = new.first()?;
    if let [one] = new {
        let (project, failed) = (&one.project, &one.failed);
        return Some((
            format!("{} could be broken again", failed.rule_id),
            format!(
                "{project}: what I check in {} isn't so any more. Open Grace to fix it.",
                failed.file
            ),
        ));
    }
    let place = match new.iter().all(|one| one.project == first.project) {
        true => format!("In {}", first.project),
        false => "In several projects".into(),
    };
    Some((
        format!("{} fixes don't hold any more", new.len()),
        format!("{place}. Open Grace to fix them."),
    ))
}

/// Where that notification leads: to the problem, or to Home for several.
pub fn page(new: &[NewFailure]) -> String {
    match new {
        [one] => pages::problem(one.failed.incident_id),
        _ => pages::HOME.into(),
    }
}
