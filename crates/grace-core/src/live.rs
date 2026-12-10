//! Live mode (spec §8.2): the desktop app watches session folders, re-reads
//! what changed, re-checks rules, and alerts once when a pinned rule is lost
//! after a context change. Nothing here needs an AI.

use crate::keep::Keep;
use crate::manifest::{self, Status};
use crate::store::{SessionQuery, Store};
use crate::timefmt;
use anyhow::{Context, Result};
use notify::{RecursiveMode, Watcher as _};
use rusqlite::params;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

/// A pinned rule lost after a context change, worth one notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alert {
    pub project_id: i64,
    pub project: String,
    pub session_ref: i64,
    pub boundary_idx: i64,
    /// `compaction`, `resume`, `model_switch`, `session_start`, `handoff`.
    pub kind: String,
    pub rule_id: String,
    pub rule_text: String,
}

impl Alert {
    /// One short line, saying what happened (DESIGN §4: no blame).
    pub fn title(&self) -> String {
        let id = &self.rule_id;
        match self.kind.as_str() {
            "compaction" => format!("{id} was lost after a compaction"),
            "resume" => format!("{id} was lost when the session resumed"),
            "model_switch" => format!("{id} was lost after a model switch"),
            "handoff" => format!("{id} was lost in a hand-off"),
            _ => format!("{id} didn't load when the session started"),
        }
    }

    pub fn body(&self) -> String {
        format!(
            "{}: “{}” Open Grace to see why.",
            self.project, self.rule_text
        )
    }
}

/// Re-checks every project with rules against its latest session and returns
/// the lost pinned rules not alerted before, remembering them.
pub fn new_alerts(store: &Store) -> Result<Vec<Alert>> {
    let mut alerts = Vec::new();
    for project in store.list_projects()? {
        let folder = PathBuf::from(&project.path);
        let Some(keep) = Keep::load(&folder).ok().flatten() else {
            continue;
        };
        let Ok(rules) = keep.rules() else {
            continue;
        };
        if !rules.iter().any(|rule| rule.pinned) {
            continue;
        }
        let Some(session) = store
            .list_sessions(&SessionQuery {
                project: Some(project.path.clone()),
                limit: 1,
                ..SessionQuery::default()
            })?
            .into_iter()
            .next()
        else {
            continue;
        };
        let found = manifest::check_session(store, session.id, &rules, Some(&folder))?;
        manifest::save(store, &found)?;
        let Some(check) = found
            .checks
            .iter()
            .rev()
            .find(|check| check.request_line.is_some())
        else {
            continue;
        };
        for delivery in &check.deliveries {
            if !delivery.pinned || delivery.status != Status::Lost {
                continue;
            }
            let inserted = store.conn().execute(
                "INSERT OR IGNORE INTO alerts (session_ref, boundary_idx, rule_id, notified_at) VALUES (?1, ?2, ?3, ?4)",
                params![session.id, check.boundary_idx, delivery.rule_id, timefmt::now_rfc3339()],
            )?;
            if inserted == 0 {
                continue;
            }
            let rule_text = rules
                .iter()
                .find(|rule| rule.id == delivery.rule_id)
                .map(|rule| rule.text.clone())
                .unwrap_or_default();
            alerts.push(Alert {
                project_id: project.id,
                project: project.name.clone(),
                session_ref: session.id,
                boundary_idx: check.boundary_idx,
                kind: check.kind.clone(),
                rule_id: delivery.rule_id.clone(),
                rule_text,
            });
        }
    }
    Ok(alerts)
}

/// Keeps a watcher alive while held; dropping it stops watching.
pub struct Watcher {
    _inner: notify::RecommendedWatcher,
}

/// Watches folders (recursively) and calls `on_change` once things have been
/// quiet for `quiet`, so a burst of writes is reported once. Folders that
/// don't exist yet are skipped.
pub fn watch(
    folders: &[PathBuf],
    quiet: Duration,
    mut on_change: impl FnMut() + Send + 'static,
) -> Result<Watcher> {
    let (sender, receiver) = channel::<()>();
    let mut inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && !event.kind.is_access()
        {
            let _ = sender.send(());
        }
    })
    .context("couldn't start watching for new sessions")?;
    for folder in folders.iter().filter(|folder| folder.is_dir()) {
        inner
            .watch(folder, RecursiveMode::Recursive)
            .with_context(|| format!("couldn't watch {}", folder.display()))?;
    }
    std::thread::Builder::new()
        .name("grace-watch".into())
        .spawn(move || {
            // Each burst: wait for the first change, then for a quiet moment.
            while receiver.recv().is_ok() {
                loop {
                    match receiver.recv_timeout(quiet) {
                        Ok(()) => continue,
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                // A check that crashes doesn't stop the watching: the next
                // change is checked again. The crash is printed as it happens.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut on_change));
            }
        })
        .context("couldn't start the watcher thread")?;
    Ok(Watcher { _inner: inner })
}
