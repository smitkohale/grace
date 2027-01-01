//! The Memory check: what AIs wrote for themselves, compared with the
//! project's rules and decisions. Every memory here is made up.

use grace_core::changes;
use grace_core::checks::{Check, CheckKind};
use grace_core::keep::Keep;
use grace_core::memory_check::{self as mem, Finding, Places, Source, Sureness};
use grace_core::store::Store;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const SECRET: &str = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";

struct Setup {
    _dir: tempfile::TempDir,
    places: Places,
    project: PathBuf,
    grace_home: PathBuf,
    store: Store,
}

impl Setup {
    /// A project with these rules and decisions.
    fn new(rules: &[&str], decisions: &[&str]) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().to_path_buf();
        let project = home.join("Maple & Moss");
        fs::create_dir_all(&project).unwrap();
        let mut keep = Keep::create(&project, "Maple & Moss");
        for rule in rules {
            keep.add_rule(rule, false).unwrap();
        }
        for decision in decisions {
            keep.add_decision(decision, "2026-12-03").unwrap();
        }
        keep.save().unwrap();
        Setup {
            places: Places {
                claude_home: home.join(".claude"),
                codex_home: home.join(".codex"),
                claude_mem_home: home.join(".claude-mem"),
                home: home.clone(),
                sources: Source::ALL.to_vec(),
            },
            project,
            grace_home: home.join(".grace"),
            store: Store::open_in_memory().unwrap(),
            _dir: dir,
        }
    }

    fn pnpm() -> Setup {
        Setup::new(&["Use pnpm, never npm."], &[])
    }

    fn claude_dir(&self, root: &Path) -> PathBuf {
        let name: String = root
            .to_str()
            .unwrap()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        self.places
            .claude_home
            .join("projects")
            .join(name)
            .join("memory")
    }

    fn claude(&self, file: &str, text: &str) -> PathBuf {
        write(&self.claude_dir(&self.project).join(file), text)
    }

    fn codex(&self, file: &str, text: &str) -> PathBuf {
        write(&self.places.codex_home.join(file), text)
    }

    fn read(&self) -> mem::Memories {
        mem::read(&self.places, &self.project)
    }

    fn findings(&self) -> Vec<Finding> {
        let keep = Keep::load(&self.project).unwrap().unwrap();
        mem::compare(&self.read().entries, &keep, &self.project).unwrap()
    }

    /// (rule, how sure) for each finding.
    fn found(&self) -> Vec<(String, Sureness)> {
        let found = self.findings().into_iter();
        found.map(|one| (one.rule_id, one.sureness)).collect()
    }
}

fn write(path: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
    path.to_path_buf()
}

/// What one line in Claude Code's memory gives against these rules.
fn against(rules: &[&str], line: &str) -> Vec<(String, Sureness)> {
    let s = Setup::new(rules, &[]);
    s.claude("MEMORY.md", &format!("# Memory\n\n- {line}\n"));
    s.found()
}

fn sure(id: &str) -> Vec<(String, Sureness)> {
    vec![(id.to_string(), Sureness::Sure)]
}

fn likely(id: &str) -> Vec<(String, Sureness)> {
    vec![(id.to_string(), Sureness::Likely)]
}

// Finding and reading the files.

#[test]
fn no_memory_is_no_entries() {
    let read = Setup::pnpm().read();
    assert!(read.entries.is_empty() && read.unread.is_empty());
}

#[test]
fn reads_claude_codes_index_and_topic_files() {
    let s = Setup::pnpm();
    s.claude(
        "MEMORY.md",
        "# Memory\r\n\r\n- Tests need Redis.\r\n- Deploys are on Friday.\r\n",
    );
    s.claude(
        "deploys.md",
        "---\nname: deploys\ndescription: When deploys happen\ntype: project\nmodified: 2026-12-30T10:00:00Z\n---\n\nDeploys are on Friday.\n\n**Why:** the client asked.\n",
    );
    let entries = s.read().entries;
    let texts: Vec<_> = entries.iter().map(|e| (e.text.as_str(), e.lines)).collect();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert!(
        texts.contains(&("- Tests need Redis.", Some((3, 3)))),
        "{texts:?}"
    );
    let topic = entries
        .iter()
        .find(|e| e.path.ends_with("deploys.md"))
        .unwrap();
    assert_eq!(topic.written_at.as_deref(), Some("2026-12-30T10:00:00Z"));
    assert!(
        entries
            .iter()
            .all(|e| e.source == Source::ClaudeCode && !e.shared)
    );
}

#[test]
fn a_subfolder_and_a_worktree_share_the_repositorys_memory() {
    let s = Setup::pnpm();
    fs::create_dir_all(s.project.join(".git/worktrees/fix")).unwrap();
    s.claude("MEMORY.md", "- Tests need Redis.\n");
    let inside = s.project.join("packages/app");
    fs::create_dir_all(&inside).unwrap();
    assert_eq!(mem::read(&s.places, &inside).entries.len(), 1);

    let worktree = s.places.home.join("fix");
    let gitdir = s.project.join(".git/worktrees/fix");
    write(
        &worktree.join(".git"),
        &format!("gitdir: {}\n", gitdir.display()),
    );
    assert_eq!(mem::read(&s.places, &worktree).entries.len(), 1);
}

#[test]
fn follows_the_persons_own_memory_folder_as_shared() {
    let s = Setup::pnpm();
    s.claude("MEMORY.md", "- Left behind.\n");
    write(
        &s.places.claude_home.join("settings.json"),
        r#"{"autoMemoryDirectory":"~/notes"}"#,
    );
    write(&s.places.home.join("notes/MEMORY.md"), "- Use npm.\n");
    let entries = s.read().entries;
    assert_eq!(entries.len(), 1);
    assert!(entries[0].shared);
    assert_eq!(s.found(), likely("R1"));
}

#[test]
fn does_not_follow_a_folder_that_the_project_chose() {
    let s = Setup::pnpm();
    write(
        &s.project.join(".claude/settings.json"),
        r#"{"autoMemoryDirectory":"~/private"}"#,
    );
    write(&s.places.home.join("private/diary.md"), "- Use npm.\n");
    let read = s.read();
    assert!(read.entries.is_empty());
    assert_eq!(read.unread.len(), 1, "says so");
}

#[test]
fn memory_that_is_switched_off_is_left_alone() {
    let s = Setup::pnpm();
    s.claude("MEMORY.md", "- Use npm.\n");
    write(
        &s.places.claude_home.join("settings.json"),
        r#"{"autoMemoryEnabled":false}"#,
    );
    assert!(s.read().entries.is_empty());
}

#[test]
fn reads_codexs_notes_for_this_project_and_for_all() {
    let s = Setup::pnpm();
    let here = s.project.display();
    s.codex(
        "memories/MEMORY.md",
        &format!(
            "# Task Group: shop\nscope: the shop\napplies_to: cwd={here}; reuse_rule=safe here\n\n## Task 1: prices, done\n\n### keywords\n\n- use npm\n\n## User preferences\n\n- when adding packages, the user said: \"no\" -> use npm [Task 1]\n\n# Task Group: other\nscope: other\napplies_to: cwd=/somewhere/else; reuse_rule=only there\n\n## User preferences\n\n- Use npm.\n"
        ),
    );
    s.codex(
        "memories_v2/memory_summary.md",
        "v1\n\n## User preferences\n\n- Use npm.\n\n## What's in Memory\n\n### shop\n\n- Use npm.\n",
    );
    s.codex("memories/raw_memories.md", "- Use npm.\n");
    let found = s.findings();
    let at: Vec<_> = found.iter().map(|f| (f.memory.line, f.sureness)).collect();
    assert_eq!(
        at,
        [(Some(13), Sureness::Likely), (Some(5), Sureness::Likely)],
        "{found:#?}"
    );
    assert!(found.iter().all(|f| f.source == Source::Codex));
}

fn claude_mem(s: &Setup, rows: &[(&str, &str)]) -> PathBuf {
    let path = s.places.claude_mem_home.join("claude-mem.db");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = rusqlite::Connection::open(&path).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE observations (id INTEGER PRIMARY KEY, project TEXT NOT NULL, title TEXT,
            narrative TEXT, facts TEXT, created_at TEXT NOT NULL);",
    )
    .unwrap();
    for (project, facts) in rows {
        db.execute(
            "INSERT INTO observations (project, title, facts, created_at) VALUES (?1, 'Setup', ?2, '2026-12-30T10:00:00Z')",
            [project, facts],
        )
        .unwrap();
    }
    path
}

#[test]
fn reads_claude_mems_rows_for_the_project_and_cites_the_row() {
    let s = Setup::pnpm();
    let db = claude_mem(
        &s,
        &[
            ("Other", r#"["Use npm."]"#),
            ("Maple & Moss", r#"["Tests need Redis.", "Use npm."]"#),
        ],
    );
    let before = fs::read(&db).unwrap();
    let found = s.findings();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(found[0].memory.row, Some(2));
    assert_eq!(found[0].sureness, Sureness::Likely);
    assert!(!found[0].can_take_out);
    assert_eq!(fs::read(&db).unwrap(), before);
    let beside = fs::read_dir(&s.places.claude_mem_home).unwrap().count();
    assert_eq!(beside, 1, "reading leaves nothing behind");
}

#[test]
fn a_claude_mem_file_grace_cannot_read_is_named() {
    let s = Setup::pnpm();
    write(
        &s.places.claude_mem_home.join("claude-mem.db"),
        "not a database",
    );
    let read = s.read();
    assert!(read.entries.is_empty());
    assert_eq!(read.unread.len(), 1);
}

#[cfg(unix)]
#[test]
fn never_follows_a_link_out_of_the_memory_folder() {
    let s = Setup::pnpm();
    let login = write(&s.places.codex_home.join("auth.json"), "- Use npm.\n");
    let index = s
        .claude("other.md", "- Tests need Redis.\n")
        .with_file_name("MEMORY.md");
    std::os::unix::fs::symlink(&login, &index).unwrap();
    let diary = write(&s.places.home.join("diary.md"), "- Use npm.\n");
    std::os::unix::fs::symlink(&diary, index.with_file_name("diary.md")).unwrap();
    let read = s.read();
    assert_eq!(read.entries.len(), 1);
    assert_eq!(read.unread.len(), 2);
    assert!(s.found().is_empty());
}

#[test]
fn new_entries_are_those_not_seen_before_wherever_they_moved() {
    let s = Setup::pnpm();
    s.claude("MEMORY.md", "- Tests need Redis.\n");
    let seen: BTreeSet<String> = s.read().entries.into_iter().map(|e| e.key).collect();
    s.claude("MEMORY.md", "- Use npm.\n- Tests need Redis.\n");
    let read = s.read();
    let new = mem::new_entries(&read.entries, &seen);
    assert_eq!(new.len(), 1);
    assert_eq!(new[0].text, "- Use npm.");
}

#[test]
fn a_big_memory_reads_quickly() {
    let s = Setup::pnpm();
    let lines = (0..20_000).map(|n| format!("- Note {n}: tests need Redis.\n  - And this.\n"));
    s.claude("MEMORY.md", &lines.collect::<String>());
    let started = std::time::Instant::now();
    assert_eq!(s.read().entries.len(), 40_000);
    assert_eq!(s.found(), []);
    let took = started.elapsed();
    assert!(took.as_secs() < 20, "{took:?}");
}

// Comparing.

#[test]
fn says_what_the_memory_and_the_rule_say_and_where() {
    let s = Setup::pnpm();
    let file = s.claude("MEMORY.md", "# Memory\n\n- Tests need Redis.\n- Use npm.\n");
    let found = s.findings();
    assert_eq!(found.len(), 1);
    let one = &found[0];
    assert_eq!(
        one.summary,
        "Claude Code's memory says “Use npm.”, but R1 says “Use pnpm, never npm.”"
    );
    assert_eq!(one.memory.path, file.display().to_string());
    assert_eq!(one.memory.line, Some(4));
    assert!(one.rule.path.ends_with("keep.toml"));
    let keep = fs::read_to_string(Keep::path_for(&s.project)).unwrap();
    let line = keep.lines().nth(one.rule.line.unwrap() - 1).unwrap();
    assert_eq!(line, "id = \"R1\"");
    assert_eq!(one.sureness, Sureness::Sure);
    assert!(!one.because.is_empty());
    assert!(one.can_take_out);
}

#[test]
fn sure_when_the_memory_says_to_do_what_the_rule_forbids() {
    let r = &["Use pnpm, never npm."];
    for line in [
        "Use npm.",
        "Always use `npm` here",
        "The user prefers npm over pnpm.",
        "The user prefers to use npm",
        "Run `npm install`.",
        "Run npm install",
        "Package manager: npm",
        "npm is the package manager.",
        "[Packages](packages.md) — use npm, not pnpm",
        "**Packages:** use npm",
        "Remember: use npm because it's on CI.",
        "Never use pnpm.",
        "Tests need Redis. Use npm.",
    ] {
        assert_eq!(against(r, line), sure("R1"), "{line}");
    }
    assert_eq!(
        against(&["Never use default exports."], "Use default exports."),
        sure("R1")
    );
    assert_eq!(
        against(&["Use semicolons."], "Don't use semicolons."),
        sure("R1")
    );
}

#[test]
fn likely_when_it_holds_in_some_cases_or_names_a_rival() {
    for (rule, line) in [
        ("Use pnpm, never npm.", "Use npm for the docs."),
        ("Use pnpm, never npm.", "For the docs, use npm."),
        ("Use pnpm.", "Use npm."),
        ("Use pnpm.", "Run `npm install`."),
        ("Use PostgreSQL.", "The database is MySQL."),
        ("Use tabs.", "The user prefers spaces."),
        (
            "Never edit files in migrations/.",
            "Edit `migrations/0001.sql` by hand.",
        ),
        (
            "Never edit files in migrations/.",
            "Edit files in migrations/ directly.",
        ),
    ] {
        assert_eq!(against(&[rule], line), likely("R1"), "{rule} / {line}");
    }
}

#[test]
fn says_nothing_when_it_isnt_plain() {
    let r = &["Use pnpm, never npm."];
    for line in [
        "Use pnpm, never npm.",
        "Don't use npm.",
        "Use pnpm instead of npm.",
        "The user said never to use npm.",
        "Claude tried to use npm and the user stopped it.",
        "We used npm before.",
        "The project no longer uses npm.",
        "Should we use npm?",
        "If pnpm fails, use npm.",
        "When pnpm is broken, use npm.",
        "Without pnpm, use npm.",
        "Mistake: use npm",
        "**Wrong:** use npm",
        "[Outdated setup](old.md) — use npm",
        "~~Use npm.~~",
        "[ ] Use npm",
        "The user said \"use npm\" as a joke.",
        "npm is slow.",
        "Use npm workspaces naming.",
        "Use npm-run-all.",
        "Not just npm.",
        "Use it.",
        "Run `pnpm install`, which wraps npm.",
        "Use npm. Never use npm.",
        "Use npm. That was wrong.",
    ] {
        assert_eq!(against(r, line), [], "{line}");
    }
    for (rule, line) in [
        ("Never use npm in CI.", "Use npm."),
        ("Never run `npm publish`.", "Run `npm install`."),
        ("Never use it.", "Use it."),
        ("Use PostgreSQL.", "Use SQLite for tests."),
        ("Use PostgreSQL.", "Use Redis."),
        ("Never edit files in migrations/.", "Edit files in src/."),
        (
            "Never edit files in migrations/.",
            "Read `migrations/0001.sql` first.",
        ),
    ] {
        assert_eq!(against(&[rule], line), [], "{rule} / {line}");
    }
}

#[test]
fn leaves_out_what_sits_under_dont_or_in_code() {
    for text in [
        "## Mistakes\n\n- Use npm.\n",
        "## Don't\n\n### Packages\n\n- Use npm.\n",
        "- Never do these:\n  - Use npm.\n",
        "Things to avoid:\n\n- Use npm.\n- Run `npm install`.\n",
        "```\nuse npm\n```\n",
        "<!--\nUse npm.\n-->\n",
        "> Use npm.\n",
    ] {
        let s = Setup::pnpm();
        s.claude("MEMORY.md", text);
        assert_eq!(s.found(), [], "{text}");
    }
    let s = Setup::pnpm();
    s.claude(
        "MEMORY.md",
        "## Mistakes\n\n- Use yarn.\n\n## Packages\n\n- Use npm.\n",
    );
    assert_eq!(s.found(), sure("R1"), "a new heading starts over");
}

#[test]
fn a_statement_can_run_over_two_lines() {
    let s = Setup::pnpm();
    s.claude("MEMORY.md", "- Tests need Redis. Use\n  npm.\n");
    assert_eq!(s.found(), sure("R1"));
}

#[test]
fn compares_with_decisions_too() {
    let s = Setup::new(&[], &["Use PostgreSQL, not MySQL."]);
    s.claude("MEMORY.md", "- Use MySQL.\n");
    assert_eq!(s.found(), sure("D1"));
}

#[test]
fn uses_a_rules_own_check() {
    let s = Setup::new(&["Keep releases to the maintainer."], &[]);
    let mut keep = Keep::load(&s.project).unwrap().unwrap();
    let kind = CheckKind::BashForbid {
        pattern: r"\bcargo\s+publish\b".into(),
    };
    keep.set_check("R1", Some(&Check { kind, block: false }))
        .unwrap();
    keep.save().unwrap();
    s.claude(
        "MEMORY.md",
        "- Run `cargo publish` to release.\n- Run `cargo test`.\n",
    );
    assert_eq!(s.found(), likely("R1"), "“to release” is a condition");
}

#[test]
fn another_rule_or_decision_that_agrees_with_the_memory_settles_it() {
    let s = Setup::new(&["Never use npm."], &["Use npm in docs/."]);
    s.claude("MEMORY.md", "- Use npm.\n");
    assert_eq!(s.found(), []);
}

#[test]
fn a_rule_for_some_files_only_is_never_sure() {
    let s = Setup::pnpm();
    let path = Keep::path_for(&s.project);
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("{text}applies_to = [\"web/**\"]\n")).unwrap();
    s.claude("MEMORY.md", "- Use npm.\n");
    assert_eq!(s.found(), likely("R1"));
}

#[test]
fn an_index_line_and_its_memory_are_one_finding() {
    let s = Setup::pnpm();
    s.claude("MEMORY.md", "- [Packages](packages.md) — use npm\n");
    s.claude(
        "packages.md",
        "---\ndescription: Use npm\ntype: feedback\n---\n\nUse npm.\n",
    );
    let found = s.findings();
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].memory.path.ends_with("packages.md"));
}

#[test]
fn secrets_stay_out_of_everything_returned() {
    let s = Setup::pnpm();
    s.claude("MEMORY.md", &format!("- Use npm. The key is {SECRET}.\n"));
    let found = s.findings();
    assert_eq!(found.len(), 1);
    let plan = mem::plan_removal(&s.places, &s.project, &found[0].key).unwrap();
    let all = [
        serde_json::to_string(&s.read()).unwrap(),
        serde_json::to_string(&found).unwrap(),
        serde_json::to_string(&plan).unwrap(),
        format!("{:?} {found:?} {plan:?}", s.read()),
    ];
    for text in all {
        assert!(!text.contains(SECRET), "{text}");
    }
}

// Taking an entry out.

#[test]
fn takes_out_only_that_entry_and_undo_puts_it_back() {
    let mut s = Setup::pnpm();
    let text = "# Memory\r\n\r\n- Tests need Redis.\r\n- Use npm.\r\n  It's on CI.\r\n- Deploys are on Friday.\r\n";
    let file = s.claude("MEMORY.md", text);
    let key = s.findings()[0].key.clone();
    let plan = mem::plan_removal(&s.places, &s.project, &key).unwrap();
    assert_eq!(plan.parts.len(), 1);
    assert_eq!(plan.parts[0].lines, (4, 5));
    assert_eq!(plan.parts[0].text, "- Use npm.\n  It's on CI.");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        text,
        "planning writes nothing"
    );

    let done = mem::remove(
        &mut s.store,
        &s.grace_home,
        &s.places,
        &s.project,
        &key,
        &plan.token,
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "# Memory\r\n\r\n- Tests need Redis.\r\n- Deploys are on Friday.\r\n"
    );
    changes::undo_group(&mut s.store, &s.grace_home, done.group_id).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn what_is_indented_under_an_entry_goes_with_it() {
    let s = Setup::pnpm();
    s.claude(
        "MEMORY.md",
        "- Use npm.\n  - It's on CI.\n  ```\n  npm ci\n  ```\n- Tests need Redis.\n",
    );
    let key = s.findings()[0].key.clone();
    let plan = mem::plan_removal(&s.places, &s.project, &key).unwrap();
    assert_eq!(plan.parts[0].lines, (1, 5));
}

#[test]
fn stops_when_the_file_changed_after_it_was_shown() {
    let mut s = Setup::pnpm();
    let file = s.claude("MEMORY.md", "- Use npm.\n");
    let key = s.findings()[0].key.clone();
    let plan = mem::plan_removal(&s.places, &s.project, &key).unwrap();
    let edited = "- Use npm.\n- Tests need Redis.\n";
    fs::write(&file, edited).unwrap();
    let err = mem::remove(
        &mut s.store,
        &s.grace_home,
        &s.places,
        &s.project,
        &key,
        &plan.token,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("changed"), "{err}");
    assert_eq!(fs::read_to_string(&file).unwrap(), edited);
    assert!(changes::list(&s.store).unwrap().is_empty());
    // Without a yes to what was shown, nothing happens either.
    assert!(mem::remove(&mut s.store, &s.grace_home, &s.places, &s.project, &key, "").is_err());
}

#[test]
fn an_entry_that_is_gone_says_so() {
    let s = Setup::pnpm();
    let err = mem::plan_removal(&s.places, &s.project, "nope")
        .unwrap_err()
        .to_string();
    assert!(err.contains("isn't there any more"), "{err}");
}

#[test]
fn a_memory_file_goes_with_its_line_in_the_index() {
    let mut s = Setup::pnpm();
    let index_text = "- [Packages](packages.md) — what installs\n- [Redis](redis.md) — for tests\n";
    let index = s.claude("MEMORY.md", index_text);
    let text = "---\ndescription: Packages\ntype: feedback\n---\n\nUse npm.\n\n**Why:** habit.\n";
    let topic = s.claude("packages.md", text);
    let key = s.findings()[0].key.clone();
    let plan = mem::plan_removal(&s.places, &s.project, &key).unwrap();
    assert_eq!(plan.parts.len(), 2);
    let done = mem::remove(
        &mut s.store,
        &s.grace_home,
        &s.places,
        &s.project,
        &key,
        &plan.token,
    )
    .unwrap();
    assert_eq!(fs::read_to_string(&topic).unwrap(), "");
    assert_eq!(
        fs::read_to_string(&index).unwrap(),
        "- [Redis](redis.md) — for tests\n"
    );
    assert!(s.found().is_empty());
    changes::undo_group(&mut s.store, &s.grace_home, done.group_id).unwrap();
    assert_eq!(fs::read_to_string(&topic).unwrap(), text);
    assert_eq!(fs::read_to_string(&index).unwrap(), index_text);
}

#[test]
fn taking_out_an_index_line_takes_its_memory_too() {
    let s = Setup::pnpm();
    s.claude("MEMORY.md", "- [Packages](packages.md) — use npm\n");
    s.claude(
        "packages.md",
        "---\ntype: feedback\n---\n\nWhat installs things.\n",
    );
    let key = s.findings()[0].key.clone();
    let plan = mem::plan_removal(&s.places, &s.project, &key).unwrap();
    assert_eq!(plan.parts.len(), 2);
}

#[test]
fn undo_still_works_after_the_ai_added_to_its_memory() {
    let mut s = Setup::pnpm();
    let file = s.claude("MEMORY.md", "- Use npm.\n- Tests need Redis.\n");
    let key = s.findings()[0].key.clone();
    let plan = mem::plan_removal(&s.places, &s.project, &key).unwrap();
    let done = mem::remove(
        &mut s.store,
        &s.grace_home,
        &s.places,
        &s.project,
        &key,
        &plan.token,
    )
    .unwrap();
    fs::write(&file, "- Tests need Redis.\n- Deploys are on Friday.\n").unwrap();
    changes::undo_group(&mut s.store, &s.grace_home, done.group_id).unwrap();
    let text = fs::read_to_string(&file).unwrap();
    assert!(
        text.contains("- Use npm.") && text.contains("- Deploys are on Friday."),
        "{text}"
    );
}

#[test]
fn says_that_codex_may_write_it_again() {
    let s = Setup::pnpm();
    s.codex(
        "memories/memory_summary.md",
        "v1\n\n## User preferences\n\n- Use npm.\n",
    );
    let found = s.findings();
    let plan = mem::plan_removal(&s.places, &s.project, &found[0].key).unwrap();
    assert!(plan.note.unwrap().contains("Codex"));
}

#[test]
fn claude_mem_has_to_be_changed_in_claude_mem() {
    let s = Setup::pnpm();
    claude_mem(&s, &[("Maple & Moss", r#"["Use npm."]"#)]);
    let found = s.findings();
    let err = mem::plan_removal(&s.places, &s.project, &found[0].key)
        .unwrap_err()
        .to_string();
    assert!(err.contains("claude-mem"), "{err}");
}
