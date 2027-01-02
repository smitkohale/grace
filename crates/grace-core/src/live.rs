//! Live mode (spec §8.2): the desktop app watches session folders, re-reads
//! what changed, re-checks rules, and alerts once when a pinned rule is lost
//! after a context change, or any rule in a hand-off. Nothing here needs an AI.

use crate::config::Config;
use crate::discover::DiscoveryEnv;
use crate::incidents::{self, NewIncident};
use crate::keep::Rule;
use crate::manifest::{self, Check, Status};
use crate::store::{Store, project_name};
use crate::{
    BoundaryKind, Redactor, ToolId, briefs, handoff, listed, memory_watch, pages, saved_tests,
    scan, timefmt,
};
use anyhow::{Context, Result, bail};
use notify::RecursiveMode;
use rusqlite::params;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// A pinned rule lost after a context change, or all that a hand-off lost:
/// worth one notification.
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
        let (what, was) = match self.rules.as_slice() {
            [rule] => (rule.id.clone(), "was"),
            rules => (format!("{} rules", rules.len()), "were"),
        };
        match self.kind.as_str() {
            "compaction" => format!("{what} {was} lost after a compaction"),
            "resume" => format!("{what} {was} lost when the session resumed"),
            "model_switch" => format!("{what} {was} lost after a model switch"),
            "instructions_changed" => format!("{what} {was} lost when AGENTS.md changed"),
            "handoff" => format!("{what} {was} lost in a hand-off"),
            _ => format!("{what} didn't load when the session started"),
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
    /// Tests saved with a fix that no longer hold.
    pub tests: Vec<saved_tests::NewFailure>,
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
    saved_tests::check_or_log(store, config, env);
    found.tests = saved_tests::untold(store)?;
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

type Notifier = Box<dyn notify::Watcher + Send>;

/// Watches folders; dropping it stops that.
pub struct Watcher {
    start: Box<dyn Fn() -> notify::Result<Notifier> + Send>,
    /// None until the computer lets Grace have one.
    inner: Option<Notifier>,
    watched: Vec<PathBuf>,
    /// What went wrong since, such as a new folder that was one too many.
    missed: Receiver<notify::Error>,
}

impl Watcher {
    /// Watches these folders from here on, and no others. Folders that don't
    /// exist yet are skipped. A computer only has room for so many, for all its
    /// programs together: this goes on without one that doesn't fit, and then
    /// fails. So call it again now and then.
    pub fn follow(&mut self, folders: &[PathBuf]) -> Result<()> {
        let inner = match &mut self.inner {
            Some(inner) => inner,
            none => none.insert((self.start)().context("couldn't start watching")?),
        };
        let mut failed: Vec<String> = self.missed.try_iter().map(|err| err.to_string()).collect();
        // Nothing says in which of them, so begin again.
        let again = !failed.is_empty();
        let there: Vec<&PathBuf> = folders.iter().filter(|folder| folder.is_dir()).collect();
        let (still, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.watched)
            .into_iter()
            .partition(|folder| !again && there.contains(&folder));
        self.watched = still;
        for folder in gone {
            // One that was deleted isn't watched any more anyway.
            let _ = inner.unwatch(&folder);
        }
        for folder in there {
            if self.watched.contains(folder) {
                continue;
            }
            match inner.watch(folder, RecursiveMode::Recursive) {
                Ok(()) => self.watched.push(folder.clone()),
                Err(err) => {
                    failed.push(format!("{}: {err}", folder.display()));
                    // The part that did fit takes room from the others.
                    let _ = inner.unwatch(folder);
                }
            }
        }
        if !failed.is_empty() {
            bail!("couldn't watch everything: {}", failed.join("; "));
        }
        Ok(())
    }
}

/// Calls `on_change` when something changed in the folders that the watcher
/// follows: once they've been quiet for `quiet`, so a burst of writes is
/// reported once, but no later than `longest` after the first change.
pub fn watch(
    quiet: Duration,
    longest: Duration,
    mut on_change: impl FnMut() + Send + 'static,
) -> Result<Watcher> {
    let (change, changes) = channel::<()>();
    let (miss, missed) = channel();
    std::thread::Builder::new()
        .name("grace-watch".into())
        .spawn(move || {
            // Each burst: wait for the first change, then for a quiet moment.
            while changes.recv().is_ok() {
                let latest = Instant::now() + longest;
                loop {
                    let left = latest.saturating_duration_since(Instant::now());
                    match changes.recv_timeout(quiet.min(left)) {
                        Ok(()) if !left.is_zero() => continue,
                        Ok(()) | Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                }
                // A check that crashes doesn't stop the watching: the next
                // change is checked again. The crash is printed as it happens.
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut on_change));
            }
        })
        .context("couldn't start the watcher thread")?;
    let start = move || {
        let (change, miss) = (change.clone(), miss.clone());
        let inner = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            match event {
                Ok(event) if event.kind.is_access() => {}
                // Sending only fails once the watcher is dropped.
                Ok(_) => drop(change.send(())),
                Err(err) => drop(miss.send(err)),
            }
        })?;
        Ok(Box::new(inner) as Notifier)
    };
    Ok(Watcher {
        start: Box::new(start),
        inner: None,
        watched: Vec::new(),
        missed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::Path;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};

    /// Stands in for a computer, as Linux does it: each folder takes a place,
    /// and so does each one in it.
    #[derive(Clone, Default)]
    struct Computer(Arc<Mutex<Places>>);

    #[derive(Default)]
    struct Places {
        most: usize,
        taken: BTreeMap<PathBuf, usize>,
    }

    impl Computer {
        fn has_room_for(&self, most: usize) {
            self.0.lock().unwrap().most = most;
        }

        fn watches(&self) -> Vec<PathBuf> {
            self.0.lock().unwrap().taken.keys().cloned().collect()
        }

        fn watcher(&self) -> (Watcher, Sender<notify::Error>) {
            let (miss, missed) = channel();
            let computer = self.clone();
            let start = move || match computer.0.lock().unwrap().most {
                0 => Err(notify::Error::generic("no room for a watcher")),
                _ => Ok(Box::new(computer.clone()) as Notifier),
            };
            let watcher = Watcher {
                start: Box::new(start),
                inner: None,
                watched: Vec::new(),
                missed,
            };
            (watcher, miss)
        }
    }

    impl notify::Watcher for Computer {
        fn new<F: notify::EventHandler>(_: F, _: notify::Config) -> notify::Result<Self> {
            Ok(Computer::default())
        }

        fn watch(&mut self, path: &Path, _: RecursiveMode) -> notify::Result<()> {
            let mut places = self.0.lock().unwrap();
            let needed = 1 + fs::read_dir(path)?.count();
            let free = places.most.saturating_sub(places.taken.values().sum());
            if free > 0 {
                places.taken.insert(path.to_path_buf(), needed.min(free));
            }
            match needed > free {
                true => Err(notify::Error::new(notify::ErrorKind::MaxFilesWatch)),
                false => Ok(()),
            }
        }

        fn unwatch(&mut self, path: &Path) -> notify::Result<()> {
            let taken = self.0.lock().unwrap().taken.remove(path);
            taken.map(drop).ok_or_else(notify::Error::watch_not_found)
        }

        fn kind() -> notify::WatcherKind {
            notify::WatcherKind::NullWatcher
        }
    }

    /// Claude Code's sessions take four places, and Codex's take one.
    fn two_tools(dir: &Path) -> [PathBuf; 2] {
        for folder in ["claude/maple", "claude/moss", "claude/tea", "codex"] {
            fs::create_dir_all(dir.join(folder)).unwrap();
        }
        ["claude", "codex"].map(|name| dir.join(name))
    }

    #[test]
    fn a_folder_that_does_not_fit_leaves_the_others_watched() {
        let dir = tempfile::tempdir().unwrap();
        let both = two_tools(dir.path());
        let [claude, codex] = both.each_ref().map(|folder| folder.display().to_string());
        let computer = Computer::default();
        let (mut watcher, _miss) = computer.watcher();
        assert!(watcher.follow(&both).is_err(), "no watcher at all");

        computer.has_room_for(2);
        let err = format!("{:#}", watcher.follow(&both).unwrap_err());
        assert!(err.contains(&claude) && !err.contains(&codex), "{err}");
        assert_eq!(computer.watches(), both[1..]);

        // Another program ended, so there's room.
        computer.has_room_for(5);
        watcher.follow(&both).unwrap();
        assert_eq!(computer.watches(), both);
    }

    #[test]
    fn a_new_folder_that_did_not_fit_is_not_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let both = two_tools(dir.path());
        let computer = Computer::default();
        computer.has_room_for(5);
        let (mut watcher, miss) = computer.watcher();
        watcher.follow(&both).unwrap();

        // Claude Code makes a folder, and nothing in it is watched.
        fs::create_dir(both[0].join("cake")).unwrap();
        miss.send(notify::Error::new(notify::ErrorKind::MaxFilesWatch))
            .unwrap();
        assert!(watcher.follow(&both).is_err());
        assert!(watcher.follow(&both).is_err(), "still no room for it");

        computer.has_room_for(6);
        watcher.follow(&both).unwrap();
        assert_eq!(computer.watches(), both);
    }
}
