//! Live mode (spec §8.2): the desktop app watches session folders, re-reads
//! what changed, re-checks rules, and alerts once when a pinned rule is lost
//! at a context change, or any rule in a hand-off. Nothing here needs an AI.

use crate::config::Config;
use crate::discover::DiscoveryEnv;
use crate::incidents::{self, NewIncident};
use crate::keep::{Rule, rule_name};
use crate::manifest::{self, Check, Status};
use crate::store::{Store, project_name};
use crate::verdict::changed_how;
use crate::{
    BoundaryKind, Redactor, ToolId, briefs, handoff, listed, memory_watch, pages, scan, timefmt,
};
use anyhow::{Context, Result, bail};
use notify::{RecursiveMode, Watcher as _};
use rusqlite::params;
use std::path::PathBuf;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

/// An important (pinned) rule lost when a chat changed, or all that got lost
/// when the person moved to another AI: worth one notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub project: String,
    /// The AI that doesn't have them.
    pub tool: ToolId,
    /// The change they were lost at: a `BoundaryKind`, such as `compaction`.
    pub kind: String,
    pub rules: Vec<Rule>,
    /// Where Grace's window shows it.
    pub page: String,
}

impl Alert {
    /// One short line, saying what happened (DESIGN §4: no blame).
    pub fn title(&self) -> String {
        match self.rules.as_slice() {
            [rule] => format!("{} {}", rule.id, self.happened("")),
            rules => format!("{} rules {}", rules.len(), self.happened("")),
        }
    }

    /// The same for the tray, as Home says it: a rule's own words first, and
    /// the project.
    pub fn line(&self) -> String {
        let happened = self.happened(&format!(" in {}", self.project));
        match self.rules.as_slice() {
            [rule] => format!("{} {happened}", rule_name(&rule.id, &rule.text)),
            rules => format!("{} rules {happened}", rules.len()),
        }
    }

    /// What happened to the rules, `place` being where.
    fn happened(&self, place: &str) -> String {
        let was = if self.rules.len() == 1 { "was" } else { "were" };
        match self.kind.as_str() {
            "handoff" => {
                let tool = self.tool.display_name();
                format!("{was} lost{place} when you moved to {tool}")
            }
            kind => match changed_how(kind) {
                Some(how) => format!("{was} lost{place} when the chat {how}"),
                None => format!("didn't reach the AI{place} when the chat started"),
            },
        }
    }

    pub fn body(&self) -> String {
        let what = match self.rules.as_slice() {
            [rule] => format!("“{}”", rule.text),
            rules => {
                let ids: Vec<&str> = rules.iter().map(|rule| rule.id.as_str()).collect();
                let tool = self.tool.display_name();
                format!("{} didn't reach {tool}.", listed(&ids))
            }
        };
        format!("{}: {what} Open Grace to see why.", self.project)
    }
}

/// What a live check turned up to notify about.
#[derive(Debug, Default)]
pub struct Found {
    pub alerts: Vec<Alert>,
    /// Incidents opened for rules it found broken.
    pub incidents: Vec<NewIncident>,
    /// Memories that go against a rule or a decision.
    pub memories: Vec<memory_watch::NewFinding>,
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
    found.memories = memory_watch::check_or_log(store, config, env);
    briefs::refresh_or_log(store, &env.grace_home);
    if !report.unread.is_empty() {
        let unread: Vec<String> = report.unread.iter().map(ToString::to_string).collect();
        bail!("couldn't read {}", unread.join("; "));
    }
    Ok(())
}

/// Re-checks every project with rules against its latest session, and every
/// hand-off with something new in its chats. Returns what was lost and not
/// alerted before, remembering it.
pub fn new_alerts(store: &Store) -> Result<Vec<Alert>> {
    let mut alerts = Vec::new();
    let checks = manifest::check_latest(store)?;
    handoff::look_for_lost(store)?;
    // All or none: an alert saved before one that fails would never be shown.
    let tx = store.conn().unchecked_transaction()?;
    for latest in checks {
        let session_ref = latest.manifest.session_ref;
        let mut checks = latest.manifest.checks.iter().rev();
        let Some(check) = checks.find(|check| check.request_line.is_some()) else {
            continue;
        };
        // A hand-off of Grace's own comes below. A note from elsewhere took
        // nothing away, so what isn't there was lost before it.
        let took_nothing = |check: &Check| check.kind == BoundaryKind::Handoff.as_str();
        let handed_over = took_nothing(check);
        if handed_over && handoff::is_known(store, session_ref, check.boundary_idx)? {
            continue;
        }
        let at = match handed_over {
            true => checks.find(|check| !took_nothing(check)).unwrap_or(check),
            false => check,
        };
        for delivery in &check.deliveries {
            if !delivery.pinned || delivery.status != Status::Lost {
                continue;
            }
            if handoff::left_behind(store, session_ref, delivery)? {
                continue;
            }
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO alerts (session_ref, boundary_idx, rule_id, notified_at) VALUES (?1, ?2, ?3, ?4)",
                params![session_ref, at.boundary_idx, delivery.rule_id, timefmt::now_rfc3339()],
            )?;
            if inserted == 0 {
                continue;
            }
            let mut rules = latest.rules.iter();
            alerts.push(Alert {
                project: latest.project.name.clone(),
                tool: latest.tool,
                kind: at.kind.clone(),
                rules: Vec::from_iter(rules.find(|rule| rule.id == delivery.rule_id).cloned()),
                page: pages::project(latest.project.id),
            });
        }
    }
    alerts.extend(lost_in_handoffs(store)?);
    tx.commit()?;
    Ok(alerts)
}

/// One for each hand-off with rules that didn't arrive, in whichever chat the
/// note was sent. Not for a rule the person has reworded or removed since, nor
/// for one they knew wouldn't load.
fn lost_in_handoffs(store: &Store) -> Result<Vec<Alert>> {
    let mut alerts = Vec::new();
    for lost in handoff::untold(store)? {
        // Rules that can't be read now can be next time.
        let Ok(rules) = lost.rules() else {
            continue;
        };
        handoff::told(store, &lost.mark)?;
        if !rules.is_empty() {
            alerts.push(Alert {
                project: project_name(&lost.project_path),
                tool: lost.tool,
                kind: BoundaryKind::Handoff.to_string(),
                rules,
                page: pages::handoff(&lost.mark),
            });
        }
    }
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
    .context("couldn't start watching for new chats")?;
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
