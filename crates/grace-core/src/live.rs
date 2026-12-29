//! Live mode (spec §8.2): the desktop app watches session folders, re-reads
//! what changed, re-checks rules, and alerts once when a pinned rule is lost
//! after a context change. Nothing here needs an AI.

use crate::config::Config;
use crate::discover::DiscoveryEnv;
use crate::incidents::{self, NewIncident};
use crate::manifest::{self, Status};
use crate::store::Store;
use crate::{Redactor, briefs, scan, timefmt};
use anyhow::{Context, Result, bail};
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
    /// The change it was lost at: a `BoundaryKind`, such as `compaction`.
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
            "instructions_changed" => format!("{id} was lost when AGENTS.md changed"),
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

/// What a live check turned up to notify about.
#[derive(Debug, Default)]
pub struct Found {
    pub alerts: Vec<Alert>,
    /// Incidents opened for rules it found broken.
    pub incidents: Vec<NewIncident>,
}

/// Reads new session data, re-checks rules and looks for broken ones, adding
/// what it finds to `found` as it goes. Notify about that even if this fails:
/// Grace remembers each finding, so no later check brings it up again.
pub fn check(
    store: &mut Store,
    config: &Config,
    env: &DiscoveryEnv,
    found: &mut Found,
) -> Result<()> {
    let adapters = scan::adapters_for(config, env);
    let redactor = Redactor::new(config.redact_emails);
    let report = scan::scan(store, &adapters, &redactor, &mut |_| {})?;
    found.alerts = new_alerts(store)?;
    let broken = incidents::find_breaks(store, &env.grace_home)?;
    found.incidents = broken.new_incidents;
    for err in &broken.errors {
        eprintln!("Grace couldn't look for broken rules in {err}");
    }
    briefs::refresh_or_log(store, &env.grace_home);
    if !report.unread.is_empty() {
        let unread: Vec<String> = report.unread.iter().map(ToString::to_string).collect();
        bail!("couldn't read {}", unread.join("; "));
    }
    Ok(())
}

/// Re-checks every project with rules against its latest session and returns
/// the lost pinned rules not alerted before, remembering them.
pub fn new_alerts(store: &Store) -> Result<Vec<Alert>> {
    let mut alerts = Vec::new();
    let checks = manifest::check_latest(store)?;
    // All or none: an alert saved before one that fails would never be shown.
    let tx = store.conn().unchecked_transaction()?;
    for latest in checks {
        let (project, found) = (&latest.project, &latest.manifest);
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
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO alerts (session_ref, boundary_idx, rule_id, notified_at) VALUES (?1, ?2, ?3, ?4)",
                params![found.session_ref, check.boundary_idx, delivery.rule_id, timefmt::now_rfc3339()],
            )?;
            if inserted == 0 {
                continue;
            }
            let rule_text = latest
                .rules
                .iter()
                .find(|rule| rule.id == delivery.rule_id)
                .map(|rule| rule.text.clone())
                .unwrap_or_default();
            alerts.push(Alert {
                project_id: project.id,
                project: project.name.clone(),
                session_ref: found.session_ref,
                boundary_idx: check.boundary_idx,
                kind: check.kind.clone(),
                rule_id: delivery.rule_id.clone(),
                rule_text,
            });
        }
    }
    tx.commit()?;
    Ok(alerts)
}

/// Keeps a watcher alive while held; dropping it stops watching.
pub struct Watcher {
    inner: notify::RecommendedWatcher,
    watched: Vec<PathBuf>,
}

impl Watcher {
    /// Watches these folders from here on, and no others. Folders that don't
    /// exist yet are skipped, so call this again now and then.
    pub fn follow(&mut self, folders: &[PathBuf]) -> Result<()> {
        let there: Vec<&PathBuf> = folders.iter().filter(|folder| folder.is_dir()).collect();
        let (still, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.watched)
            .into_iter()
            .partition(|folder| there.contains(&folder));
        self.watched = still;
        for folder in gone {
            // One that was deleted isn't watched any more anyway.
            let _ = self.inner.unwatch(&folder);
        }
        for folder in there {
            if !self.watched.contains(folder) {
                self.inner
                    .watch(folder, RecursiveMode::Recursive)
                    .with_context(|| format!("couldn't watch {}", folder.display()))?;
                self.watched.push(folder.clone());
            }
        }
        Ok(())
    }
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
    let inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && !event.kind.is_access()
        {
            let _ = sender.send(());
        }
    })
    .context("couldn't start watching for new sessions")?;
    let mut watcher = Watcher {
        inner,
        watched: Vec::new(),
    };
    watcher.follow(folders)?;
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
    Ok(watcher)
}
