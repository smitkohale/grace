//! Live mode: alerts for lost pinned rules, once per problem, and the file
//! watcher that triggers them.

use grace_core::Redactor;
use grace_core::adapters::{Adapter, ClaudeCode};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::keep::Keep;
use grace_core::scan::scan;
use grace_core::store::{SessionQuery, Store};
use grace_core::{live, manifest};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct Setup {
    _dir: tempfile::TempDir,
    root: PathBuf,
    project: PathBuf,
    store: Store,
}

/// The delivery fixture (R2 lost at compaction) for a real temp project.
fn setup(pin_r2: bool) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("projects");
    let project = dir.path().join("Maple & Moss");
    let folder = root.join("maple");
    fs::create_dir_all(&folder).unwrap();
    fs::create_dir_all(&project).unwrap();
    let fixture = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/claude_code/delivery.jsonl"),
    )
    .unwrap()
    .replace("\r\n", "\n");
    let original = serde_json::to_string(r"C:\Users\Test User\Projects\Maple & Moss").unwrap();
    let real = serde_json::to_string(&project.display().to_string()).unwrap();
    fs::write(
        folder.join("session.jsonl"),
        fixture.replace(&original, &real),
    )
    .unwrap();

    let mut keep = Keep::create(&project, "Maple & Moss");
    keep.add_rule_with_id("R1", "Use pnpm, never npm.", false)
        .unwrap();
    keep.add_rule_with_id("R2", "Never edit files in migrations/.", pin_r2)
        .unwrap();
    keep.save().unwrap();

    let store = Store::open(&dir.path().join("grace.db")).unwrap();
    Setup {
        _dir: dir,
        root,
        project,
        store,
    }
}

impl Setup {
    fn scan(&mut self) {
        let adapters: Vec<Box<dyn Adapter>> = vec![Box::new(ClaudeCode::new(self.root.clone()))];
        let report = scan(
            &mut self.store,
            &adapters,
            &Redactor::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }
}

#[test]
fn alerts_once_for_a_lost_pinned_rule() {
    let mut s = setup(true);
    s.scan();
    let alerts = live::new_alerts(&s.store).unwrap();
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    let alert = &alerts[0];
    assert_eq!(
        (alert.rules[0].id.as_str(), alert.project.as_str()),
        ("R2", "Maple & Moss")
    );
    assert_eq!(alert.title(), "R2 was lost after a compaction");
    assert_eq!(
        alert.body(),
        "Maple & Moss: “Never edit files in migrations/.” Open Grace to see why."
    );

    let projects = s.store.list_projects().unwrap();
    assert_eq!(alert.page, format!("/projects/{}", projects[0].id));

    // Once per problem: the same loss doesn't alert again.
    assert!(live::new_alerts(&s.store).unwrap().is_empty());
}

/// The same fixture for a second project, checked before Maple & Moss
/// because it was worked on later.
#[test]
fn a_transcript_that_cannot_be_read_hides_no_other_alert() {
    let mut s = setup(true);
    let fern = s.project.with_file_name("Fern");
    fs::create_dir_all(fern.join(".grace")).unwrap();
    fs::copy(Keep::path_for(&s.project), Keep::path_for(&fern)).unwrap();
    let maple_cwd = serde_json::to_string(&s.project.display().to_string()).unwrap();
    let fern_cwd = serde_json::to_string(&fern.display().to_string()).unwrap();
    let text = fs::read_to_string(s.root.join("maple").join("session.jsonl"))
        .unwrap()
        .replace(&maple_cwd, &fern_cwd)
        .replace("33333333-3333", "44444444-3333")
        .replace("\"2026-", "\"2027-");
    fs::create_dir_all(s.root.join("fern")).unwrap();
    let transcript = s.root.join("fern").join("session.jsonl");
    fs::write(&transcript, text).unwrap();
    s.scan();
    let projects = s.store.list_projects().unwrap();
    assert_eq!(projects[0].name, "Fern", "checked first");

    fs::remove_file(&transcript).unwrap();
    let alerts = live::new_alerts(&s.store).unwrap();
    let projects: Vec<&str> = alerts.iter().map(|alert| alert.project.as_str()).collect();
    assert_eq!(projects, ["Maple & Moss"]);
}

/// Grace's and Claude Code's folders, as [`setup`] lays them out.
fn environment(s: &Setup) -> DiscoveryEnv {
    let home = s.root.parent().unwrap().to_path_buf();
    DiscoveryEnv {
        grace_home: home.join("grace"),
        claude_home: home.clone(),
        path_dirs: vec![],
        local_app_data: None,
        codex_home: home.join("codex"),
        gemini_home: home.join("gemini"),
        ollama_addr: ([127, 0, 0, 1], 9).into(),
        opens_links: |_| false,
        home,
    }
}

#[test]
fn a_check_reads_sessions_and_finds_lost_rules_once() {
    let mut s = setup(true);
    let env = environment(&s);
    let mut found = live::Found::default();
    live::check(&mut s.store, &Config::default(), &env, &mut found).unwrap();
    assert_eq!(found.alerts.len(), 1, "{found:?}");
    assert!(found.incidents.is_empty(), "{found:?}");

    let mut again = live::Found::default();
    live::check(&mut s.store, &Config::default(), &env, &mut again).unwrap();
    assert!(again.alerts.is_empty(), "{again:?}");
}

#[test]
fn a_check_that_fails_keeps_what_it_found_first() {
    let mut s = setup(true);
    let env = environment(&s);
    // Looking for broken rules comes after looking for lost ones.
    let db = env.home.join("grace.db");
    rusqlite::Connection::open(db)
        .and_then(|conn| conn.execute_batch("DROP TABLE check_periods"))
        .unwrap();
    let mut found = live::Found::default();
    let failed = live::check(&mut s.store, &Config::default(), &env, &mut found);
    assert!(failed.is_err());
    // No later check reports it again, so this one has to.
    assert_eq!(found.alerts.len(), 1, "{found:?}");
    assert!(live::new_alerts(&s.store).unwrap().is_empty());
}

#[test]
fn a_check_that_fails_after_reading_every_session_loses_no_alert() {
    let mut s = setup(true);
    let env = environment(&s);
    // Removing projects without sessions is the last thing a scan does.
    let db = rusqlite::Connection::open(env.home.join("grace.db")).unwrap();
    db.execute_batch(
        "INSERT INTO projects (path, name) VALUES ('gone', 'Gone');
         CREATE TRIGGER stuck BEFORE DELETE ON projects
         BEGIN SELECT RAISE(ABORT, 'stuck'); END",
    )
    .unwrap();
    let mut found = live::Found::default();
    let failed = live::check(&mut s.store, &Config::default(), &env, &mut found);
    assert!(format!("{:#}", failed.unwrap_err()).contains("stuck"));
    assert!(found.alerts.is_empty(), "{found:?}");
    let sessions = s.store.list_sessions(&SessionQuery::default()).unwrap();
    assert_eq!(sessions.len(), 1, "it was read before the check failed");

    // The next check has nothing new to read, and still finds the lost rule.
    db.execute_batch("DROP TRIGGER stuck").unwrap();
    live::check(&mut s.store, &Config::default(), &env, &mut found).unwrap();
    assert_eq!(found.alerts.len(), 1, "{found:?}");
}

#[test]
fn an_alert_that_cannot_be_saved_loses_no_other() {
    let mut s = setup(true);
    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    keep.add_rule_with_id("R3", "Ask before adding a package.", true)
        .unwrap();
    keep.save().unwrap();
    s.scan();
    // R2's alert is saved first, then R3's fails, as on a full disk.
    let db = rusqlite::Connection::open(s.root.with_file_name("grace.db")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER disk_full BEFORE INSERT ON alerts WHEN NEW.rule_id = 'R3'
         BEGIN SELECT RAISE(ABORT, 'disk full'); END",
    )
    .unwrap();
    assert!(live::new_alerts(&s.store).is_err());

    db.execute_batch("DROP TRIGGER disk_full").unwrap();
    let alerts = live::new_alerts(&s.store).unwrap();
    let rules: Vec<&str> = alerts.iter().map(|one| one.rules[0].id.as_str()).collect();
    assert_eq!(rules, ["R2", "R3"]);
}

#[test]
fn a_check_that_cannot_list_a_tool_fails() {
    let mut s = setup(true);
    fs::remove_dir_all(&s.root).unwrap();
    fs::write(&s.root, "not a folder").unwrap();
    let env = environment(&s);
    let mut found = live::Found::default();
    let err = live::check(&mut s.store, &Config::default(), &env, &mut found).unwrap_err();
    let text = format!("{err:#}");
    assert!(text.contains("Claude Code's sessions"), "{text}");
    assert!(text.contains("couldn't list"), "{text}");
}

#[test]
fn unpinned_rules_and_projects_without_rules_stay_quiet() {
    let mut s = setup(false);
    s.scan();
    assert!(live::new_alerts(&s.store).unwrap().is_empty());

    fs::remove_file(Keep::path_for(&s.project)).unwrap();
    assert!(live::new_alerts(&s.store).unwrap().is_empty());
}

#[test]
fn the_watcher_reports_changes_after_a_quiet_moment() {
    let dir = tempfile::tempdir().unwrap();
    let watched = dir.path().join("projects");
    fs::create_dir_all(watched.join("maple")).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let _watcher = live::watch(
        std::slice::from_ref(&watched),
        Duration::from_millis(300),
        move || {
            let _ = sender.send(());
        },
    )
    .unwrap();

    let file = watched.join("maple").join("session.jsonl");
    for line in 0..5 {
        fs::write(&file, "x\n".repeat(line + 1)).unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("a burst of writes should be reported");
    // The burst is reported once, not once per write.
    assert!(receiver.recv_timeout(Duration::from_millis(800)).is_err());
}

#[test]
fn the_watcher_follows_a_change_of_folders() {
    let dir = tempfile::tempdir().unwrap();
    let [claude, codex] = ["projects", "sessions"].map(|name| dir.path().join(name));
    fs::create_dir_all(&claude).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let both = [claude.clone(), codex.clone()];
    let mut watcher = live::watch(&both, Duration::from_millis(200), move || {
        let _ = sender.send(());
    })
    .unwrap();
    let changed = |folder: &Path, wait: u64| {
        fs::write(folder.join("session.jsonl"), "x\n").unwrap();
        receiver.recv_timeout(Duration::from_millis(wait)).is_ok()
    };
    assert!(changed(&claude, 10_000));

    // Codex was used for the first time after Grace started.
    fs::create_dir_all(&codex).unwrap();
    assert!(!changed(&codex, 800));
    watcher.follow(&both).unwrap();
    assert!(changed(&codex, 10_000));

    // Switched off again.
    watcher.follow(&both[..1]).unwrap();
    assert!(!changed(&codex, 800));
    assert!(changed(&claude, 10_000));
}

#[test]
fn the_watcher_keeps_going_after_a_check_crashes() {
    let dir = tempfile::tempdir().unwrap();
    let watched = dir.path().join("projects");
    fs::create_dir_all(watched.join("maple")).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut checks = 0;
    let _watcher = live::watch(
        std::slice::from_ref(&watched),
        Duration::from_millis(300),
        move || {
            checks += 1;
            let _ = sender.send(checks);
            assert!(checks > 1, "the first check crashes");
        },
    )
    .unwrap();

    let file = watched.join("maple").join("session.jsonl");
    fs::write(&file, "x\n").unwrap();
    assert_eq!(receiver.recv_timeout(Duration::from_secs(10)), Ok(1));
    std::thread::sleep(Duration::from_millis(200));
    fs::write(&file, "x\nx\n").unwrap();
    assert_eq!(
        receiver.recv_timeout(Duration::from_secs(10)),
        Ok(2),
        "the next change is still checked"
    );
}

#[test]
fn a_project_whose_rules_are_gone_has_no_lost_rule() {
    let mut s = setup(true);
    s.scan();
    assert_eq!(live::new_alerts(&s.store).unwrap().len(), 1);
    let session = s.store.list_sessions(&SessionQuery::default()).unwrap()[0].id;
    let saved = |s: &Setup| manifest::saved(&s.store, session).unwrap().len();
    assert!(saved(&s) > 0);

    // A rules file that can't be read says nothing about the rules.
    let keep = Keep::path_for(&s.project);
    fs::write(&keep, "not toml [").unwrap();
    live::new_alerts(&s.store).unwrap();
    assert!(saved(&s) > 0);

    fs::remove_file(&keep).unwrap();
    live::new_alerts(&s.store).unwrap();
    assert_eq!(saved(&s), 0, "Home would keep saying a rule was lost");
}

/// Leaves only R1 in the project.
fn only_r1(s: &Setup) {
    fs::remove_file(Keep::path_for(&s.project)).unwrap();
    let mut keep = Keep::create(&s.project, "Maple & Moss");
    keep.add_rule_with_id("R1", "Use pnpm, never npm.", false)
        .unwrap();
    keep.save().unwrap();
}

/// Home's promise covers every chat from today, not only the newest.
#[test]
fn every_chat_from_today_is_checked_before_home_says_all_arrived() {
    let mut s = setup(false);
    let now = grace_core::timefmt::now_ms();
    let transcript = s.root.join("maple").join("session.jsonl");
    let text = fs::read_to_string(&transcript).unwrap();
    // The same lines, minutes ago: from `minutes` on, one second each.
    let today = |id: &str, minutes: i64, text: &str| {
        let mut ms = now - minutes * 60_000;
        let lines = text.lines().map(|line| {
            let mut line: serde_json::Value = serde_json::from_str(line).unwrap();
            if line["timestamp"].is_string() {
                ms += 1_000;
                line["timestamp"] = grace_core::timefmt::format_rfc3339_ms(ms).into();
            }
            if line["sessionId"].is_string() {
                line["sessionId"] = id.into();
            }
            format!("{line}\n")
        });
        lines.collect::<String>()
    };
    // R2 was lost in the older one. The newer one stopped before that.
    fs::write(&transcript, today("older", 50, &text)).unwrap();
    let cut = text
        .lines()
        .position(|line| line.contains("compact_boundary"));
    let whole: Vec<&str> = text.lines().take(cut.unwrap()).collect();
    let newer = s.root.join("maple").join("newer.jsonl");
    fs::write(&newer, today("newer", 20, &whole.join("\n"))).unwrap();
    s.scan();

    let home = |s: &Setup| {
        manifest::check_latest(&s.store).unwrap();
        grace_core::resume::home(&s.store, now, now - 3_600_000).unwrap()
    };
    assert!(!home(&s).all_reached_today, "R2 was lost in the older one");

    // Without that loss, every rule arrived.
    only_r1(&s);
    assert!(home(&s).all_reached_today);

    // One that can't be checked has no result.
    let gone = s.root.join("maple").join("gone.jsonl");
    fs::write(&gone, today("gone", 40, &whole.join("\n"))).unwrap();
    s.scan();
    fs::remove_file(&gone).unwrap();
    assert!(!home(&s).all_reached_today, "one has no result");
}

#[test]
fn a_project_whose_rules_cannot_be_read_is_no_all_clear() {
    let mut s = setup(false);
    s.scan();
    manifest::check_latest(&s.store).unwrap();
    let last = s.store.list_projects().unwrap()[0].last_active_at.clone();
    let last = grace_core::timefmt::parse_rfc3339_ms(&last.unwrap()).unwrap();
    only_r1(&s);
    manifest::check_latest(&s.store).unwrap();
    let home = || grace_core::resume::home(&s.store, last, last - 86_400_000).unwrap();
    assert!(home().all_reached_today);
    fs::write(Keep::path_for(&s.project), "version = [").unwrap();
    assert!(!home().all_reached_today);
}
