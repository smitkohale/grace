//! Safe stop's checkpoints (spec §8.8), on throwaway repositories only.

mod common;

use common::{Fixture, Spec, ms};
use grace_core::checkpoints::{self, Moment, Reason, Stop, What, Why};
use grace_core::keep::Keep;
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

const NOW: i64 = 1_798_786_800_000;
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

/// A repository of its own, which is gone after the test.
struct Repo {
    _temp: TempDir,
    dir: PathBuf,
}

/// Everything of the person's that a checkpoint must leave alone.
#[derive(Debug, PartialEq)]
struct Everything {
    files: BTreeMap<String, Vec<u8>>,
    index: Vec<u8>,
    head: String,
    refs: String,
}

impl Repo {
    /// Without a commit.
    fn empty() -> Repo {
        let temp = tempfile::tempdir().unwrap();
        // A space and a letter that isn't English, as people's folders have.
        let dir = temp.path().join("Café menü");
        fs::create_dir(&dir).unwrap();
        let repo = Repo { _temp: temp, dir };
        repo.git(&["init", "-q", "-b", "main"]);
        // Claude Code adds its settings file to what a person's git ignores.
        repo.git(&["config", "core.excludesFile", ""]);
        repo
    }

    /// With `menu.txt` and `src/app.js` committed.
    fn new() -> Repo {
        let repo = Repo::empty();
        repo.write("menu.txt", "tea\n");
        repo.write("src/app.js", "one\n");
        repo.commit("Start");
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        git_in(&self.dir, args)
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn path(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.dir.clone(), |at, part| at.join(part))
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.path(name)).unwrap();
    }

    fn has(&self, name: &str) -> bool {
        fs::symlink_metadata(self.path(name)).is_ok()
    }

    /// "XY path" for each file that isn't as committed.
    fn status(&self) -> Vec<String> {
        let text = self.git(&["status", "--porcelain=v1", "-z", "--untracked-files=all"]);
        let lines = text.split('\0').filter(|line| !line.is_empty());
        lines.map(String::from).collect()
    }

    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        let mut files = BTreeMap::new();
        gather(&self.dir, "", &mut files);
        files
    }

    fn everything(&self) -> Everything {
        let git_dir = PathBuf::from(self.git(&["rev-parse", "--absolute-git-dir"]).trim());
        let refs = self.git(&["for-each-ref"]);
        let refs = refs.lines().filter(|line| !line.contains("refs/grace/"));
        Everything {
            files: self.files(),
            index: fs::read(git_dir.join("index")).unwrap_or_default(),
            head: fs::read_to_string(git_dir.join("HEAD")).unwrap(),
            refs: refs.collect::<Vec<_>>().join("\n"),
        }
    }

    fn make(&self) -> checkpoints::Checkpoint {
        checkpoints::make(&self.dir, Reason::Asked, NOW).unwrap()
    }

    /// A file as a checkpoint holds it.
    fn held(&self, commit: &str, name: &str) -> String {
        self.git(&["cat-file", "blob", &format!("{commit}:{name}")])
    }

    /// What a checkpoint holds in `part`.
    fn names(&self, commit: &str, part: &str) -> Vec<String> {
        let text = self.git(&["ls-tree", "-r", "-z", "--name-only", "--full-tree", commit]);
        let inside = format!("{part}/");
        text.split('\0')
            .filter_map(|name| name.strip_prefix(&inside))
            .map(String::from)
            .collect()
    }
}

fn gather(dir: &Path, prefix: &str, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if name == ".git" {
            continue;
        }
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            gather(&entry.path(), &format!("{name}/"), files);
        } else if kind.is_symlink() {
            let to = fs::read_link(entry.path()).unwrap();
            files.insert(name, format!("-> {}", to.display()).into_bytes());
        } else {
            files.insert(name, fs::read(entry.path()).unwrap());
        }
    }
}

/// The person's own git, away from this computer's settings.
fn git_in(dir: &Path, args: &[&str]) -> String {
    let (ok, out, err) = try_git(dir, args);
    assert!(ok, "git {args:?}: {err}");
    out
}

fn try_git(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Sam", "-c", "user.email=sam@example.com"])
        .args(["-c", "core.autocrlf=false", "-c", "commit.gpgsign=false"])
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join("no-such-settings"))
        .env("GIT_EDITOR", "true")
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        output.status.success(),
        text(&output.stdout),
        text(&output.stderr),
    )
}

/// Why Grace stopped.
fn stop<T: std::fmt::Debug>(result: anyhow::Result<T>) -> Stop {
    let err = result.unwrap_err();
    match err.downcast::<Stop>() {
        Ok(stop) => stop,
        Err(err) => panic!("not one of the expected reasons: {err:#}"),
    }
}

// ---- Making one ----

#[test]
fn a_checkpoint_holds_staged_unstaged_and_untracked_work() {
    let repo = Repo::new();
    repo.write("menu.txt", "tea\nstaged\n");
    repo.git(&["add", "menu.txt"]);
    repo.write("menu.txt", "tea\nstaged\nnot staged\n");
    repo.write("new file ü.txt", "mine\n");
    let before = repo.everything();

    let made = repo.make();

    assert_eq!(
        repo.held(&made.commit, "files/menu.txt"),
        "tea\nstaged\nnot staged\n"
    );
    assert_eq!(repo.held(&made.commit, "index/menu.txt"), "tea\nstaged\n");
    assert_eq!(repo.held(&made.commit, "files/new file ü.txt"), "mine\n");
    assert_eq!(
        repo.names(&made.commit, "index"),
        ["menu.txt", "src/app.js"]
    );
    assert_eq!(made.branch.as_deref(), Some("main"));
    assert_eq!(
        made.head.as_deref(),
        Some(repo.git(&["rev-parse", "HEAD"]).trim())
    );
    assert_eq!(
        repo.everything(),
        before,
        "the person's own things stay as they are"
    );
}

#[test]
fn a_checkpoint_leaves_the_stash_alone() {
    let repo = Repo::new();
    repo.write("menu.txt", "stashed\n");
    repo.git(&["stash"]);
    repo.write("menu.txt", "now\n");
    let before = repo.git(&["stash", "list"]);
    repo.make();
    assert_eq!(repo.git(&["stash", "list"]), before);
}

#[test]
fn deleted_and_renamed_files_are_kept_as_they_are() {
    let repo = Repo::new();
    repo.remove("menu.txt");
    repo.git(&["mv", "src/app.js", "src/main.js"]);
    let made = repo.make();
    assert_eq!(repo.names(&made.commit, "files"), ["src/main.js"]);
    assert_eq!(
        repo.names(&made.commit, "index"),
        ["menu.txt", "src/main.js"]
    );
}

#[test]
fn credential_files_are_never_in_a_checkpoint_and_are_named() {
    let repo = Repo::new();
    let secret = "TOKEN=do-not-keep-this-one";
    for name in [
        ".env",
        "api/.env.local",
        "auth.json",
        "keys/id_rsa",
        "site.pem",
        ".npmrc",
    ] {
        repo.write(name, secret);
    }
    // One of them was even staged.
    repo.git(&["add", "-f", "auth.json"]);
    repo.write("auth.json", "TOKEN=changed-since");

    let made = repo.make();

    let mut kept = repo.names(&made.commit, "files");
    kept.extend(repo.names(&made.commit, "index"));
    assert_eq!(kept, ["menu.txt", "src/app.js", "menu.txt", "src/app.js"]);
    let skipped: Vec<_> = made
        .skipped
        .iter()
        .map(|one| (one.path.as_str(), one.why))
        .collect();
    assert_eq!(
        skipped,
        [
            (".env", Why::Credentials),
            (".npmrc", Why::Credentials),
            ("api/.env.local", Why::Credentials),
            ("auth.json", Why::Credentials),
            ("keys/id_rsa", Why::Credentials),
            ("site.pem", Why::Credentials),
        ]
    );
    // Nor did Grace store the text anywhere else in git.
    let all = repo.git(&["cat-file", "--batch-all-objects", "--batch"]);
    assert!(!all.contains("changed-since"));
}

#[test]
fn ignored_files_are_left_out_and_counted() {
    let repo = Repo::new();
    repo.write(".gitignore", "build/\n*.log\n");
    repo.write("build/out.js", "made\n");
    repo.write("src/debug.log", "noise\n");
    let made = repo.make();
    assert_eq!(
        repo.names(&made.commit, "files"),
        [".gitignore", "menu.txt", "src/app.js"]
    );
    assert_eq!(made.ignored, 2);
}

#[test]
fn a_repository_without_a_commit_gets_a_checkpoint() {
    let repo = Repo::empty();
    repo.write("staged.txt", "a\n");
    repo.git(&["add", "staged.txt"]);
    repo.write("loose.txt", "b\n");
    let made = repo.make();
    assert_eq!(made.head, None);
    assert_eq!(made.branch.as_deref(), Some("main"));
    assert_eq!(
        repo.names(&made.commit, "files"),
        ["loose.txt", "staged.txt"]
    );
    assert_eq!(repo.names(&made.commit, "index"), ["staged.txt"]);

    // Nor does an empty folder stop her.
    let bare = Repo::empty();
    assert!(bare.names(&bare.make().commit, "files").is_empty());
}

#[test]
fn line_endings_are_kept_as_they_are_on_disk() {
    let repo = Repo::empty();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write(".gitattributes", "*.txt text\n");
    repo.write("mixed.txt", "one\r\ntwo\nthree\r\n");
    let made = repo.make();
    assert_eq!(
        repo.held(&made.commit, "files/mixed.txt"),
        "one\r\ntwo\nthree\r\n"
    );
}

#[test]
fn nothing_the_repository_names_is_run() {
    let repo = Repo::new();
    let mark = repo.dir.parent().unwrap().join("it-ran");
    let run = format!("touch '{}'; cat", mark.display());
    repo.write(".gitattributes", "*.txt filter=evil\n");
    repo.git(&["config", "filter.evil.clean", &run]);
    repo.git(&["config", "filter.evil.smudge", &run]);
    repo.git(&["config", "core.fsmonitor", &run]);
    for hook in ["reference-transaction", "post-index-change"] {
        let path = repo.dir.join(".git/hooks").join(hook);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    repo.write("menu.txt", "changed\n");
    repo.make();
    assert!(!mark.exists());
}

#[test]
fn a_merge_under_way_is_kept_with_its_conflicts() {
    let repo = conflicted();
    let before = repo.everything();
    let made = repo.make();
    assert!(
        repo.held(&made.commit, "files/menu.txt")
            .contains("<<<<<<<")
    );
    assert_eq!(made.under_way.as_deref(), Some("merge"));
    assert_eq!(repo.everything(), before);
}

/// On `main`, with a merge of `other` that changes the same line.
fn conflicted() -> Repo {
    let repo = Repo::new();
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("menu.txt", "coffee\n");
    repo.commit("Coffee");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("menu.txt", "juice\n");
    repo.commit("Juice");
    assert!(!try_git(&repo.dir, &["merge", "other"]).0);
    repo
}

#[test]
fn a_rebase_under_way_is_kept_with_its_branch() {
    let repo = Repo::new();
    repo.git(&["checkout", "-q", "-b", "other"]);
    repo.write("menu.txt", "coffee\n");
    repo.commit("Coffee");
    repo.git(&["checkout", "-q", "main"]);
    repo.write("menu.txt", "juice\n");
    repo.commit("Juice");
    assert!(!try_git(&repo.dir, &["rebase", "other"]).0);
    let made = repo.make();
    assert_eq!(made.under_way.as_deref(), Some("rebase"));
    assert_eq!(made.branch.as_deref(), Some("main"));
}

#[test]
fn a_detached_head_has_no_branch() {
    let repo = Repo::new();
    repo.git(&["checkout", "-q", "--detach"]);
    let made = repo.make();
    assert_eq!(made.branch, None);
    assert!(made.head.is_some());
}

#[test]
fn a_repository_inside_the_project_is_left_out_and_named() {
    let repo = Repo::new();
    let inner = repo.path("vendor/inner");
    fs::create_dir_all(&inner).unwrap();
    git_in(&inner, &["init", "-q"]);
    fs::write(inner.join("theirs.txt"), "x").unwrap();
    git_in(&inner, &["add", "-A"]);
    git_in(&inner, &["commit", "-q", "-m", "Theirs"]);

    let made = repo.make();
    assert_eq!(
        repo.names(&made.commit, "files"),
        ["menu.txt", "src/app.js"]
    );
    assert_eq!(made.skipped.len(), 1);
    assert_eq!(made.skipped[0].path, "vendor/inner");
    assert_eq!(made.skipped[0].why, Why::OtherRepository);
}

#[cfg(unix)]
#[test]
fn a_link_is_kept_as_a_link_and_never_followed() {
    let repo = Repo::new();
    let outside = repo.dir.parent().unwrap().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("app.js"), "not the project's\n").unwrap();
    std::os::unix::fs::symlink("menu.txt", repo.path("link")).unwrap();
    // A tracked folder that someone swapped for a link.
    fs::remove_dir_all(repo.path("src")).unwrap();
    std::os::unix::fs::symlink(&outside, repo.path("src")).unwrap();

    let made = repo.make();
    assert_eq!(
        repo.names(&made.commit, "files"),
        ["link", "menu.txt", "src"]
    );
    assert_eq!(repo.held(&made.commit, "files/link"), "menu.txt");
}

#[test]
fn a_folder_of_a_bigger_repository_is_all_that_is_kept() {
    let repo = Repo::new();
    repo.write("menu.txt", "changed\n");
    repo.write("src/new.js", "new\n");
    let made = checkpoints::make(&repo.path("src"), Reason::Asked, NOW).unwrap();
    assert_eq!(repo.names(&made.commit, "files"), ["app.js", "new.js"]);
    assert_eq!(checkpoints::list(&repo.path("src")).unwrap().len(), 1);
    assert!(checkpoints::list(&repo.dir).unwrap().is_empty());
}

#[test]
fn a_folder_without_a_repository_is_said_plainly() {
    let temp = tempfile::tempdir().unwrap();
    let made = checkpoints::make(temp.path(), Reason::Asked, NOW);
    assert_eq!(stop(made), Stop::NotARepository);
    // Inside git's own folder there's nothing to keep either.
    let repo = Repo::new();
    let made = checkpoints::make(&repo.dir.join(".git"), Reason::Asked, NOW);
    assert_eq!(stop(made), Stop::NotARepository);
}

#[test]
fn a_folder_that_its_repository_ignores_gets_no_empty_checkpoint() {
    let repo = Repo::new();
    repo.write(".gitignore", "drafts/\n");
    repo.write("drafts/work.txt", "mine\n");
    let made = checkpoints::make(&repo.path("drafts"), Reason::Asked, NOW);
    assert_eq!(stop(made), Stop::NotARepository);
}

/// Runs one test of this file on its own, in an environment without git.
#[test]
fn without_git_grace_says_so() {
    let repo = Repo::new();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "helper_without_git", "--ignored"])
        .env("PATH", "")
        .env("GRACE_TEST_REPO", &repo.dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
}

#[test]
#[ignore = "run by without_git_grace_says_so"]
fn helper_without_git() {
    let dir = PathBuf::from(std::env::var_os("GRACE_TEST_REPO").unwrap());
    assert_eq!(
        stop(checkpoints::make(&dir, Reason::Asked, NOW)),
        Stop::NoGit
    );
    assert_eq!(stop(checkpoints::list(&dir)), Stop::NoGit);
}

/// A git command can start Grace with its own variables set.
#[test]
fn another_repository_in_the_environment_changes_nothing() {
    let (repo, other) = (Repo::new(), Repo::empty());
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "helper_make_one", "--ignored"])
        .env("GIT_DIR", other.dir.join(".git"))
        .env("GIT_INDEX_FILE", other.dir.join("their-index"))
        .env("GRACE_TEST_REPO", &repo.dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert_eq!(checkpoints::list(&repo.dir).unwrap().len(), 1);
}

#[test]
#[ignore = "run by another_repository_in_the_environment_changes_nothing"]
fn helper_make_one() {
    let dir = PathBuf::from(std::env::var_os("GRACE_TEST_REPO").unwrap());
    checkpoints::make(&dir, Reason::Asked, NOW).unwrap();
}

#[cfg(unix)]
#[test]
fn odd_names_are_kept_too() {
    let repo = Repo::new();
    let names = [
        "a\nb",
        "back\\slash",
        "ends\r",
        "\"quoted\"",
        "-dash",
        "日本語.txt",
    ];
    for name in names {
        repo.write(name, name);
    }
    let made = repo.make();
    for name in names {
        assert_eq!(repo.held(&made.commit, &format!("files/{name}")), name);
    }
}

#[test]
fn a_huge_file_is_left_out_and_named() {
    let repo = Repo::new();
    let file = fs::File::create(repo.path("film.mov")).unwrap();
    file.set_len(checkpoints::MAX_FILE_BYTES + 1).unwrap();
    let made = repo.make();
    assert_eq!(
        repo.names(&made.commit, "files"),
        ["menu.txt", "src/app.js"]
    );
    assert_eq!(made.skipped[0].path, "film.mov");
    assert_eq!(made.skipped[0].why, Why::TooBig);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_read_is_named() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    repo.write("private/notes.txt", "mine\n");
    let folder = repo.path("private");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    // Root may read it anyway.
    let may = fs::read_dir(&folder).is_ok();
    let made = repo.make();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    if !may {
        assert_eq!(made.skipped.len(), 1);
        assert_eq!(made.skipped[0].path, "private");
        assert_eq!(made.skipped[0].why, Why::Unreadable);
        // So going back doesn't take it for something new.
        repo.write("menu.txt", "broken\n");
        go_back(&repo, &made.id);
        assert_eq!(repo.read("private/notes.txt"), "mine\n");
    }
}

#[test]
fn a_repository_with_long_hashes_works_the_same() {
    let repo = Repo::empty();
    fs::remove_dir_all(repo.dir.join(".git")).unwrap();
    repo.git(&["init", "-q", "-b", "main", "--object-format=sha256"]);
    repo.write("menu.txt", "tea\n");
    repo.commit("Start");
    assert_eq!(repo.held(&repo.make().commit, "files/menu.txt"), "tea\n");
}

// ---- Listing and removing ----

#[test]
fn checkpoints_are_listed_newest_first() {
    let repo = Repo::new();
    let first = checkpoints::make(&repo.dir, Reason::SessionStart, NOW).unwrap();
    repo.write("menu.txt", "two\n");
    let second = checkpoints::make(&repo.dir, Reason::RiskyCommand, NOW + MINUTE).unwrap();
    let listed = checkpoints::list(&repo.dir).unwrap();
    assert_eq!(listed, [second, first]);
    assert_eq!(listed[1].reason, Reason::SessionStart);
    assert_eq!(listed[1].made_ms, NOW);
}

#[test]
fn nothing_new_makes_no_new_checkpoint() {
    let repo = Repo::new();
    let first = checkpoints::make(&repo.dir, Reason::SessionStart, NOW).unwrap();
    let again = checkpoints::make(&repo.dir, Reason::RiskyCommand, NOW + MINUTE).unwrap();
    assert_eq!(again, first);
    // Staging alone is something new.
    repo.write("menu.txt", "two\n");
    let edited = checkpoints::make(&repo.dir, Reason::RiskyCommand, NOW + MINUTE).unwrap();
    repo.git(&["add", "menu.txt"]);
    let staged = checkpoints::make(&repo.dir, Reason::RiskyCommand, NOW + MINUTE).unwrap();
    assert_ne!(edited.id, staged.id);
}

#[test]
fn each_worktree_has_its_own_checkpoints() {
    let repo = Repo::new();
    let side = repo.dir.parent().unwrap().join("side");
    repo.git(&[
        "worktree",
        "add",
        "-q",
        side.to_str().unwrap(),
        "-b",
        "side",
    ]);
    fs::write(side.join("menu.txt"), "side\n").unwrap();
    let here = repo.make();
    let there = checkpoints::make(&side, Reason::Asked, NOW).unwrap();
    assert_eq!(checkpoints::list(&repo.dir).unwrap(), [here]);
    assert_eq!(checkpoints::list(&side).unwrap(), [there]);
}

#[test]
fn old_checkpoints_go_and_everything_else_stays() {
    let repo = Repo::new();
    for n in 0..checkpoints::KEEP as i64 + 2 {
        repo.write("menu.txt", format!("{n}\n"));
        checkpoints::make(&repo.dir, Reason::RiskyCommand, NOW + n * MINUTE).unwrap();
    }
    // Others' refs, one of them in Grace's own corner.
    repo.git(&["update-ref", "refs/grace/other", "HEAD"]);
    repo.git(&["update-ref", "refs/grace/checkpoints/not-hers", "HEAD"]);
    repo.git(&["tag", "v1"]);
    let before = repo.everything();

    // A busy AI makes that many in an hour, so they stay for a week at least.
    assert_eq!(checkpoints::prune(&repo.dir, NOW + 6 * DAY).unwrap(), 0);
    let later = NOW + (checkpoints::KEEP_DAYS + 1) * DAY;
    // Left by one that was cut off, and one that's at work.
    repo.write(".git/grace/index-1-0", "");
    make_old(&repo.path(".git/grace/index-1-0"));
    repo.write(".git/grace/index-2-0", "");
    assert_eq!(checkpoints::prune(&repo.dir, later).unwrap(), 2);
    assert!(!repo.has(".git/grace/index-1-0") && repo.has(".git/grace/index-2-0"));

    let left = checkpoints::list(&repo.dir).unwrap();
    assert_eq!(left.len(), checkpoints::KEEP);
    assert_eq!(left.last().unwrap().made_ms, NOW + 2 * MINUTE);
    assert_eq!(repo.everything(), before);
    repo.git(&["rev-parse", "--verify", "refs/grace/other"]);
    repo.git(&["rev-parse", "--verify", "refs/grace/checkpoints/not-hers"]);
    assert_eq!(checkpoints::prune(&repo.dir, later).unwrap(), 0);
}

// ---- What going back would change ----

/// The files a preview shows, as "changes menu.txt".
fn shown(preview: &checkpoints::Preview) -> Vec<String> {
    let word = |what| match what {
        What::Changes => "changes",
        What::Appears => "appears",
        What::Goes => "goes",
    };
    let files = preview.files.iter();
    files
        .map(|file| format!("{} {}", word(file.what), file.path))
        .collect()
}

#[test]
fn a_preview_names_each_file_that_would_change_appear_or_go() {
    let repo = Repo::new();
    repo.write("old name.txt", "same\n");
    repo.commit("More");
    let made = repo.make();

    repo.write("menu.txt", "coffee\n");
    repo.remove("src/app.js");
    repo.write("new ü.txt", "new\n");
    repo.git(&["mv", "old name.txt", "new name.txt"]);
    let before = repo.everything();

    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert_eq!(
        shown(&preview),
        [
            "changes menu.txt",
            "goes new name.txt",
            "goes new ü.txt",
            "appears old name.txt",
            "appears src/app.js",
        ]
    );
    assert_eq!(preview.staged, ["new name.txt", "old name.txt"]);
    assert_eq!(repo.everything(), before);
}

#[test]
fn a_preview_of_nothing_is_empty() {
    let repo = Repo::new();
    let made = repo.make();
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert!(preview.files.is_empty() && preview.staged.is_empty());
}

#[test]
fn a_preview_says_which_commits_stay() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "two\n");
    repo.commit("Two");
    repo.write("menu.txt", "three\n");
    repo.commit("Three");
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert!(preview.head_moved);
    assert_eq!(preview.commits_since, 2);
}

#[test]
fn a_checkpoint_that_is_gone_is_said_plainly() {
    let repo = Repo::new();
    repo.make();
    let none = checkpoints::preview(&repo.dir, "1-00000000");
    assert_eq!(stop(none), Stop::Gone);
}

// ---- Going back ----

/// What the person does: looks, says yes, and goes back.
fn go_back(repo: &Repo, id: &str) -> checkpoints::Restored {
    try_back(repo, id).unwrap()
}

fn try_back(repo: &Repo, id: &str) -> anyhow::Result<checkpoints::Restored> {
    let preview = checkpoints::preview(&repo.dir, id)?;
    checkpoints::restore(&repo.dir, id, &preview.seen, true, NOW + MINUTE)
}

/// Goes back to `id` and then undoes it, which has to bring back everything.
fn there_and_back(repo: &Repo, id: &str) {
    let before = (repo.files(), repo.status(), repo.git(&["ls-files", "-s"]));
    let restored = go_back(repo, id);
    go_back(repo, &restored.undo.unwrap().id);
    let after = (repo.files(), repo.status(), repo.git(&["ls-files", "-s"]));
    assert_eq!(after, before);
    nothing_left_behind(repo);
}

/// Grace's work folder and temporary index are gone. Her lock stays, and the
/// list of files she knows.
fn nothing_left_behind(repo: &Repo) {
    let left = fs::read_dir(repo.dir.join(".git/grace")).unwrap();
    let mut left: Vec<_> = left.map(|entry| entry.unwrap().file_name()).collect();
    left.retain(|name| name != "going-back.lock" && !name.to_string_lossy().starts_with("known-"));
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn safe_stop_keeps_uncommitted_work_safe() {
    let repo = Repo::new();
    repo.write("menu.txt", "tea\nmine\n");
    repo.write("notes.txt", "my notes\n");
    let made = repo.make();

    // The AI makes a mess, and the person adds something meanwhile.
    repo.write("menu.txt", "broken\n");
    repo.remove("notes.txt");
    repo.write("src/app.js", "broken too\n");
    repo.write("person.txt", "only copy\n");

    let restored = go_back(&repo, &made.id);
    assert_eq!(repo.read("menu.txt"), "tea\nmine\n");
    assert_eq!(repo.read("notes.txt"), "my notes\n");
    assert_eq!(repo.read("src/app.js"), "one\n");
    assert!(!repo.has("person.txt"));

    // None of it is lost.
    let undo = restored.undo.unwrap();
    assert_eq!(undo.reason, Reason::BeforeRestore);
    go_back(&repo, &undo.id);
    assert_eq!(repo.read("person.txt"), "only copy\n");
    assert_eq!(repo.read("menu.txt"), "broken\n");
    assert!(!repo.has("notes.txt"));
    nothing_left_behind(&repo);
}

#[test]
fn staged_and_unstaged_edits_to_one_file_come_back_apart() {
    let repo = Repo::new();
    repo.write("menu.txt", "tea\nstaged\n");
    repo.git(&["add", "menu.txt"]);
    repo.write("menu.txt", "tea\nstaged\nloose\n");
    let made = repo.make();
    repo.git(&["reset", "-q", "--hard"]);
    assert_eq!(repo.read("menu.txt"), "tea\n");

    go_back(&repo, &made.id);
    assert_eq!(repo.read("menu.txt"), "tea\nstaged\nloose\n");
    assert_eq!(repo.git(&["show", ":menu.txt"]), "tea\nstaged\n");
    assert_eq!(repo.status(), ["MM menu.txt"]);
}

#[test]
fn every_kind_of_change_can_be_undone() {
    let repo = Repo::new();
    repo.write("to delete.txt", "x\n");
    repo.write("to rename.txt", "a longer text to rename\n");
    repo.write("becomes a folder", "file\n");
    repo.write("becomes a file/inside.txt", "inside\n");
    repo.commit("More");
    repo.write("öffnen.txt", "untracked\n");
    let made = repo.make();

    repo.write("menu.txt", "staged\n");
    repo.git(&["add", "menu.txt"]);
    repo.write("menu.txt", "staged and more\n");
    repo.git(&["rm", "-q", "to delete.txt"]);
    repo.git(&["mv", "to rename.txt", "renamed.txt"]);
    repo.remove("öffnen.txt");
    repo.remove("becomes a folder");
    repo.write("becomes a folder/now.txt", "now\n");
    fs::remove_dir_all(repo.path("becomes a file")).unwrap();
    repo.write("becomes a file", "now a file\n");
    repo.write("deep/er/new.txt", "new\n");

    there_and_back(&repo, &made.id);

    go_back(&repo, &made.id);
    assert_eq!(repo.status(), ["?? öffnen.txt"]);
    assert_eq!(repo.read("becomes a file/inside.txt"), "inside\n");
    // A folder that only held what went is gone too.
    assert!(!repo.has("deep"));
}

#[test]
fn nothing_changes_without_a_yes() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "mine\n");
    let before = repo.everything();
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    let no = checkpoints::restore(&repo.dir, &made.id, &preview.seen, false, NOW);
    assert_eq!(stop(no), Stop::NeedsYes);
    assert_eq!(repo.everything(), before);
}

#[test]
fn nothing_to_change_needs_no_yes_and_makes_no_checkpoint() {
    let repo = Repo::new();
    let made = repo.make();
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    let restored = checkpoints::restore(&repo.dir, &made.id, &preview.seen, false, NOW).unwrap();
    assert!(restored.undo.is_none());
    assert_eq!(checkpoints::list(&repo.dir).unwrap().len(), 1);
}

#[test]
fn a_folder_that_changed_since_the_preview_stops_it() {
    let edit = |repo: &Repo| repo.write("menu.txt", "edited since\n");
    let add = |repo: &Repo| repo.write("another.txt", "new since\n");
    let stage = |repo: &Repo| drop(repo.git(&["add", "menu.txt"]));
    let commit = |repo: &Repo| repo.commit("Since");
    let changes: [&dyn Fn(&Repo); 4] = [&edit, &add, &stage, &commit];
    for change in changes {
        let repo = Repo::new();
        let made = repo.make();
        repo.write("menu.txt", "mine\n");
        let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
        change(&repo);
        let before = repo.everything();
        let back = checkpoints::restore(&repo.dir, &made.id, &preview.seen, true, NOW);
        assert_eq!(stop(back), Stop::Changed);
        assert_eq!(repo.everything(), before);
    }
}

#[test]
fn a_preview_of_one_checkpoint_is_no_yes_to_another() {
    let repo = Repo::new();
    let first = repo.make();
    repo.write("menu.txt", "two\n");
    let second = repo.make();
    repo.write("menu.txt", "three\n");
    let preview = checkpoints::preview(&repo.dir, &first.id).unwrap();
    let back = checkpoints::restore(&repo.dir, &second.id, &preview.seen, true, NOW);
    assert_eq!(stop(back), Stop::Changed);
}

#[test]
fn credential_files_are_never_changed_by_going_back() {
    let repo = Repo::new();
    repo.write(".env", "OLD=1\n");
    repo.git(&["add", "-f", ".env"]);
    repo.git(&["commit", "-q", "-m", "A secret, by mistake"]);
    let made = repo.make();
    repo.write(".env", "NEW=2\n");
    repo.write("id_rsa", "new key\n");
    repo.write("menu.txt", "broken\n");

    go_back(&repo, &made.id);
    assert_eq!(repo.read(".env"), "NEW=2\n");
    assert_eq!(repo.read("id_rsa"), "new key\n");
    assert_eq!(repo.read("menu.txt"), "tea\n");
    assert_eq!(repo.status(), [" M .env", "?? id_rsa"]);
}

#[test]
fn ignored_files_stay_even_when_the_ai_changed_what_is_ignored() {
    let repo = Repo::new();
    repo.write(".gitignore", "data/\nlocal.txt\n");
    repo.commit("Ignore");
    repo.write("data/big.bin", "only copy\n");
    repo.write("local.txt", "only copy\n");
    let made = repo.make();

    repo.write(".gitignore", "");
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert_eq!(shown(&preview), ["changes .gitignore"]);
    let why: Vec<_> = preview
        .left_alone
        .iter()
        .map(|one| (one.path.as_str(), one.why))
        .collect();
    assert_eq!(
        why,
        [("data/big.bin", Why::Ignored), ("local.txt", Why::Ignored)]
    );
    go_back(&repo, &made.id);
    assert_eq!(repo.read("data/big.bin"), "only copy\n");
    assert_eq!(repo.read("local.txt"), "only copy\n");
}

#[test]
fn a_file_that_is_ignored_by_now_is_kept_before_it_is_overwritten() {
    let repo = Repo::new();
    repo.write("draft.txt", "first\n");
    let made = repo.make();
    repo.write("draft.txt", "second, the only copy\n");
    repo.write(".gitignore", "draft.txt\n");

    let restored = go_back(&repo, &made.id);
    assert_eq!(repo.read("draft.txt"), "first\n");
    go_back(&repo, &restored.undo.unwrap().id);
    assert_eq!(repo.read("draft.txt"), "second, the only copy\n");
}

#[test]
fn something_grace_does_not_keep_is_never_cleared_out_of_the_way() {
    let repo = Repo::new();
    repo.write(".gitignore", "*.log\n");
    repo.write("report", "a file\n");
    let made = repo.make();
    repo.remove("report");
    repo.write("report/today.log", "ignored, only copy\n");
    let before = repo.everything();
    let back = checkpoints::preview(&repo.dir, &made.id);
    assert_eq!(stop(back), Stop::InTheWay("report".into()));
    assert_eq!(repo.everything(), before);
}

#[test]
fn the_rules_in_grace_stay_as_the_person_has_them() {
    let repo = Repo::new();
    repo.write(".grace/keep.toml", "version = 1\n");
    repo.commit("Rules");
    let made = repo.make();
    repo.write(".grace/keep.toml", "version = 1 # and a new rule\n");
    repo.write("menu.txt", "broken\n");
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert_eq!(shown(&preview), ["changes menu.txt"]);
    assert_eq!(preview.left_alone[0].why, Why::Graces);
    go_back(&repo, &made.id);
    assert!(repo.read(".grace/keep.toml").contains("new rule"));
}

#[test]
fn rules_and_ai_settings_stay_wherever_they_are() {
    let repo = Repo::new();
    repo.write("apps/shop/.grace/keep.toml", "version = 1\n");
    repo.write(".claude/settings.local.json", "{}\n");
    let made = repo.make();
    repo.write("apps/shop/.grace/keep.toml", "version = 1\n# new rule\n");
    repo.write("apps/shop/.claude/settings.local.json", "{\"new\": 1}\n");
    repo.write(".claude/settings.local.json", "{\"hooks\": 1}\n");
    repo.write("menu.txt", "broken\n");
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert_eq!(shown(&preview), ["changes menu.txt"]);
    assert!(preview.left_alone.iter().all(|one| one.why == Why::Graces));
    assert_eq!(preview.left_alone.len(), 3);
    go_back(&repo, &made.id);
    assert!(repo.read("apps/shop/.grace/keep.toml").contains("new rule"));
    assert!(repo.read(".claude/settings.local.json").contains("hooks"));
}

/// On Windows and most Macs, both names lead to the same file.
#[test]
fn a_name_that_only_changed_its_capitals_goes_back_too() {
    let repo = Repo::new();
    let made = repo.make();
    repo.git(&["mv", "menu.txt", "Menu.txt"]);
    there_and_back(&repo, &made.id);
    go_back(&repo, &made.id);
    assert_eq!(
        repo.files().keys().collect::<Vec<_>>(),
        ["menu.txt", "src/app.js"]
    );
}

#[test]
fn a_folder_that_only_changed_its_capitals_goes_back_too() {
    let repo = Repo::new();
    let made = repo.make();
    repo.git(&["mv", "src", "other"]);
    repo.git(&["mv", "other", "Src"]);
    there_and_back(&repo, &made.id);
    go_back(&repo, &made.id);
    assert_eq!(
        repo.files().keys().collect::<Vec<_>>(),
        ["menu.txt", "src/app.js"]
    );
}

#[test]
fn commits_and_the_branch_stay_where_they_are() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "committed since\n");
    repo.commit("Since");
    let head = repo.git(&["rev-parse", "HEAD"]);
    go_back(&repo, &made.id);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(
        repo.git(&["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/main"
    );
    assert_eq!(repo.read("menu.txt"), "tea\n");
}

#[test]
fn another_branch_stops_it() {
    let repo = Repo::new();
    let made = repo.make();
    repo.git(&["checkout", "-q", "-b", "other"]);
    let back = checkpoints::preview(&repo.dir, &made.id);
    let expected = Stop::OtherBranch {
        then: Some("main".into()),
        now: Some("other".into()),
    };
    assert_eq!(stop(back), expected);
}

#[test]
fn a_merge_under_way_stops_it() {
    let repo = conflicted();
    let made = repo.make();
    repo.write("menu.txt", "solved\n");
    let before = repo.everything();
    let back = checkpoints::preview(&repo.dir, &made.id);
    assert_eq!(stop(back), Stop::UnderWay("merge".into()));
    assert_eq!(repo.everything(), before);
}

#[test]
fn half_solved_conflicts_come_back_after_the_merge_was_cancelled() {
    let repo = conflicted();
    repo.write("menu.txt", "juice and coffee\n");
    repo.write("note.txt", "mine\n");
    let made = repo.make();
    repo.git(&["merge", "--abort"]);
    assert_eq!(repo.read("menu.txt"), "juice\n");

    let restored = go_back(&repo, &made.id);
    assert_eq!(repo.read("menu.txt"), "juice and coffee\n");
    assert_eq!(repo.status(), [" M menu.txt", "?? note.txt"]);
    assert!(restored.undo.is_some());
}

#[test]
fn conflicts_from_a_stash_stop_it() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "stashed\n");
    repo.git(&["stash"]);
    repo.write("menu.txt", "other\n");
    repo.commit("Other");
    assert!(!try_git(&repo.dir, &["stash", "pop"]).0);
    assert_eq!(
        stop(checkpoints::preview(&repo.dir, &made.id)),
        Stop::Conflicts
    );
}

#[test]
fn a_detached_head_goes_back_too() {
    let repo = Repo::new();
    repo.git(&["checkout", "-q", "--detach"]);
    let made = repo.make();
    repo.write("menu.txt", "broken\n");
    there_and_back(&repo, &made.id);
}

#[test]
fn a_repository_without_a_commit_goes_back_too() {
    let repo = Repo::empty();
    repo.write("staged.txt", "a\n");
    repo.git(&["add", "staged.txt"]);
    repo.write("loose.txt", "b\n");
    let made = repo.make();
    repo.git(&["rm", "-q", "--cached", "staged.txt"]);
    repo.write("staged.txt", "broken\n");
    repo.remove("loose.txt");
    there_and_back(&repo, &made.id);
    go_back(&repo, &made.id);
    assert_eq!(repo.status(), ["A  staged.txt", "?? loose.txt"]);
}

#[test]
fn line_endings_come_back_as_they_were() {
    let repo = Repo::empty();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write(".gitattributes", "*.txt text\n");
    repo.write("windows.txt", "one\r\ntwo\r\n");
    repo.write("mixed.txt", "one\r\ntwo\n");
    repo.git(&["add", "-A"]);
    repo.git(&["commit", "-q", "-m", "Start"]);
    let made = repo.make();
    repo.write("windows.txt", "one\ntwo\n");
    repo.write("mixed.txt", "x");
    there_and_back(&repo, &made.id);
    go_back(&repo, &made.id);
    assert_eq!(repo.read("windows.txt"), "one\r\ntwo\r\n");
    assert_eq!(repo.read("mixed.txt"), "one\r\ntwo\n");
}

#[test]
fn a_worktree_goes_back_on_its_own() {
    let repo = Repo::new();
    let dir = repo.dir.parent().unwrap().join("side");
    repo.git(&["worktree", "add", "-q", dir.to_str().unwrap(), "-b", "side"]);
    let side = Repo {
        _temp: tempfile::tempdir().unwrap(),
        dir,
    };
    let made = side.make();
    side.write("menu.txt", "broken\n");
    side.write("new.txt", "new\n");
    repo.write("menu.txt", "the main one's\n");

    let restored = go_back(&side, &made.id);
    assert_eq!(side.read("menu.txt"), "tea\n");
    assert!(side.status().is_empty(), "{:?}", side.status());
    assert_eq!(repo.read("menu.txt"), "the main one's\n");
    go_back(&side, &restored.undo.unwrap().id);
    assert_eq!(side.read("new.txt"), "new\n");
}

#[test]
fn a_submodule_is_left_alone() {
    let (repo, theirs) = (Repo::new(), Repo::new());
    repo.git(&[
        "submodule",
        "add",
        "-q",
        theirs.dir.to_str().unwrap(),
        "lib",
    ]);
    repo.commit("Add lib");
    let made = repo.make();
    assert_eq!(made.skipped[0].path, "lib");
    assert_eq!(made.skipped[0].why, Why::OtherRepository);
    repo.write("lib/menu.txt", "changed in the submodule\n");
    repo.write("menu.txt", "broken\n");
    there_and_back(&repo, &made.id);
    go_back(&repo, &made.id);
    assert_eq!(repo.read("lib/menu.txt"), "changed in the submodule\n");
    assert_eq!(repo.read("menu.txt"), "tea\n");
}

#[test]
fn a_folder_of_a_bigger_repository_goes_back_alone() {
    let repo = Repo::new();
    let src = repo.path("src");
    let made = checkpoints::make(&src, Reason::Asked, NOW).unwrap();
    repo.write("menu.txt", "someone else's\n");
    repo.write("src/app.js", "broken\n");
    repo.git(&["add", "-A"]);
    let preview = checkpoints::preview(&src, &made.id).unwrap();
    assert_eq!(preview.staged, ["app.js"]);
    checkpoints::restore(&src, &made.id, &preview.seen, true, NOW).unwrap();
    assert_eq!(repo.read("src/app.js"), "one\n");
    assert_eq!(repo.status(), ["M  menu.txt"]);
}

#[test]
fn files_kept_out_of_a_sparse_checkout_stop_it() {
    let repo = Repo::new();
    let made = repo.make();
    repo.git(&["sparse-checkout", "set", "--no-cone", "/menu.txt"]);
    assert!(!repo.has("src/app.js"));
    assert_eq!(
        stop(checkpoints::preview(&repo.dir, &made.id)),
        Stop::Sparse
    );
}

#[cfg(unix)]
#[test]
fn links_and_programs_come_back_as_they_were() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let repo = Repo::new();
    let mode = |name: &str| fs::metadata(repo.path(name)).unwrap().permissions().mode() & 0o777;
    let set = |name: &str, mode| {
        fs::set_permissions(repo.path(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    symlink("menu.txt", repo.path("link")).unwrap();
    repo.write("run.sh", "echo hi\n");
    set("run.sh", 0o755);
    repo.write("private.txt", "first\n");
    set("private.txt", 0o600);
    let made = repo.make();

    fs::remove_file(repo.path("link")).unwrap();
    symlink("src", repo.path("link")).unwrap();
    set("run.sh", 0o644);
    repo.write("private.txt", "second\n");
    there_and_back(&repo, &made.id);
    go_back(&repo, &made.id);
    assert_eq!(
        fs::read_link(repo.path("link")).unwrap(),
        Path::new("menu.txt")
    );
    assert_eq!(mode("run.sh"), 0o755);
    assert_eq!(
        (repo.read("private.txt"), mode("private.txt")),
        ("first\n".into(), 0o600)
    );
    assert_eq!(repo.read("menu.txt"), "tea\n");
}

#[cfg(unix)]
#[test]
fn a_link_is_never_written_through() {
    let repo = Repo::new();
    let made = repo.make();
    let outside = repo.dir.parent().unwrap().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("app.js"), "not the project's\n").unwrap();
    fs::remove_dir_all(repo.path("src")).unwrap();
    std::os::unix::fs::symlink(&outside, repo.path("src")).unwrap();

    go_back(&repo, &made.id);
    assert_eq!(repo.read("src/app.js"), "one\n");
    assert_eq!(
        fs::read_to_string(outside.join("app.js")).unwrap(),
        "not the project's\n"
    );
}

/// Checkpoints must not get in the way of git's own cleaning up, and must
/// outlive it.
#[test]
fn git_stays_healthy_and_keeps_checkpoints_when_it_cleans_up() {
    let repo = Repo::new();
    repo.write("staged once.txt", "only in the index\n");
    repo.git(&["add", "staged once.txt"]);
    repo.write("planned.txt", "x\n");
    repo.git(&["add", "-N", "planned.txt"]);
    let made = repo.make();
    repo.git(&["reset", "-q", "--hard"]);
    repo.write("menu.txt", "broken\n");
    repo.git(&["reflog", "expire", "--expire=now", "--all"]);
    repo.git(&["gc", "-q", "--prune=now"]);
    repo.git(&["fsck", "--full", "--strict"]);

    go_back(&repo, &made.id);
    assert_eq!(
        repo.git(&["show", ":staged once.txt"]),
        "only in the index\n"
    );
    assert_eq!(repo.read("menu.txt"), "tea\n");
}

#[cfg(unix)]
#[test]
fn a_file_that_cannot_be_read_is_named_and_left_alone() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    let made = repo.make();
    repo.write("locked.txt", "theirs\n");
    let locked = repo.path("locked.txt");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&locked).is_ok() {
        return; // Root may read anything.
    }
    repo.write("menu.txt", "broken\n");
    assert_eq!(repo.make().skipped[0].why, Why::Unreadable);
    go_back(&repo, &made.id);
    assert!(repo.has("locked.txt"));
    assert_eq!(repo.read("menu.txt"), "tea\n");
}

// ---- When something goes wrong halfway ----

#[test]
fn git_being_busy_changes_nothing() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "mine\n");
    repo.write("new.txt", "mine too\n");
    repo.git(&["add", "new.txt"]);
    // Another git command holds the index, so the last step fails.
    repo.write(".git/index.lock", "");
    let before = repo.everything();

    let stopped = stop(try_back(&repo, &made.id));
    assert_eq!(repo.everything(), before);
    let Stop::PutBack { undo, why } = stopped else {
        panic!("{stopped:?}");
    };
    assert!(why.contains("index.lock"), "{why}");
    // The checkpoint from just before is there all the same.
    assert_eq!(repo.held(&undo, "files/menu.txt"), "mine\n");
    nothing_left_behind(&repo);
}

/// As another Grace has it while she goes back in `repo`.
fn going_back(repo: &Repo) -> fs::File {
    repo.write(".git/grace/going-back/before/0", "held by the first\n");
    repo.write(".git/grace/going-back/undo", "1-abc");
    let lock = fs::File::create(repo.path(".git/grace/going-back.lock")).unwrap();
    lock.lock().unwrap();
    lock
}

/// However long it takes: the computer may have been asleep meanwhile.
fn make_old(path: &Path) {
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    // Windows opens no folder this way.
    let file = match path.is_dir() {
        true => fs::File::open(path),
        false => fs::File::options().write(true).open(path),
    };
    let _ = file.and_then(|it| it.set_modified(long_ago));
}

#[test]
fn a_restore_under_way_keeps_a_second_one_out() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "mine\n");
    let _first = going_back(&repo);
    make_old(&repo.path(".git/grace/going-back"));
    let before = repo.everything();
    assert_eq!(stop(try_back(&repo, &made.id)), Stop::Busy);
    assert_eq!(repo.everything(), before);
    assert_eq!(
        repo.read(".git/grace/going-back/before/0"),
        "held by the first\n"
    );
    assert!(checkpoints::cut_off(&repo.dir).unwrap().is_empty());
}

/// Half of the files are somewhere else then.
#[test]
fn no_checkpoint_is_made_while_grace_goes_back() {
    let repo = Repo::new();
    repo.make();
    repo.write("menu.txt", "mine\n");
    let first = going_back(&repo);
    let made = checkpoints::make(&repo.dir, Reason::RiskyCommand, NOW);
    assert_eq!(stop(made), Stop::Busy);
    drop(first);
    repo.make();
}

#[test]
fn what_a_cut_off_restore_held_is_kept_and_found() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "mine\n");
    assert!(checkpoints::cut_off(&repo.dir).unwrap().is_empty());
    // As Grace leaves it when the computer stops in the middle.
    drop(going_back(&repo));
    let left = checkpoints::cut_off(&repo.dir).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].undo.as_deref(), Some("1-abc"));

    go_back(&repo, &made.id);
    assert_eq!(repo.read("menu.txt"), "tea\n");
    let left = checkpoints::cut_off(&repo.dir).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].undo.as_deref(), Some("1-abc"));
    assert_eq!(
        fs::read_to_string(left[0].kept.join("before").join("0")).unwrap(),
        "held by the first\n"
    );
}

/// She was cut off before she moved anything.
#[test]
fn a_cut_off_restore_that_changed_nothing_is_not_mentioned() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "mine\n");
    repo.write(".git/grace/going-back/after/0", "a copy\n");
    assert!(checkpoints::cut_off(&repo.dir).unwrap().is_empty());
    go_back(&repo, &made.id);
    nothing_left_behind(&repo);
}

#[test]
fn what_was_held_goes_only_when_a_checkpoint_has_it_too() {
    let repo = Repo::new();
    repo.write("menu.txt", "mine\n");
    repo.make();
    for (folder, text) in [("going-back-1", "mine\n"), ("going-back-2", "only copy\n")] {
        repo.write(&format!(".git/grace/{folder}/undo"), "1-abc");
        repo.write(&format!(".git/grace/{folder}/before/0"), text);
    }
    assert_eq!(checkpoints::cut_off(&repo.dir).unwrap().len(), 2);
    let left = checkpoints::settle(&repo.dir).unwrap();
    assert_eq!(left, checkpoints::cut_off(&repo.dir).unwrap());
    assert_eq!(left.len(), 1);
    assert!(left[0].kept.ends_with("going-back-2"));
    assert_eq!(repo.read(".git/grace/going-back-2/before/0"), "only copy\n");
}

/// Makes git unable to give back a file with this `text`, as after a power
/// cut. It still says that it has it.
fn damage(repo: &Repo, text: &str) {
    repo.write("../same", text);
    let hash = repo.git(&["hash-object", "--no-filters", "../same"]);
    let (folder, rest) = hash.trim().split_at(2);
    repo.write(&format!(".git/objects/{folder}/{rest}"), "");
}

#[test]
fn a_file_that_the_undo_cannot_give_back_is_not_thrown_away() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "mine, the only copy\n");
    damage(&repo, "mine, the only copy\n");
    let restored = go_back(&repo, &made.id);
    assert_eq!(repo.read("menu.txt"), "tea\n");
    let kept = restored.kept.unwrap();
    let held = fs::read_to_string(kept.join("before").join("0")).unwrap();
    assert_eq!(held, "mine, the only copy\n");
    let left = checkpoints::cut_off(&repo.dir).unwrap();
    assert_eq!(left[0].kept, kept);
    assert_eq!(left[0].undo, Some(restored.undo.unwrap().id));
}

#[test]
fn a_file_that_git_cannot_keep_is_named() {
    let repo = Repo::new();
    repo.write("menu.txt", "mine\n");
    damage(&repo, "mine\n");
    let made = repo.make();
    assert_eq!(repo.names(&made.commit, "files"), ["src/app.js"]);
    assert_eq!(made.skipped.len(), 1);
    assert_eq!(made.skipped[0].path, "menu.txt");
    assert_eq!(made.skipped[0].why, Why::Unreadable);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_changed_puts_everything_back() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "mine\n");
    repo.write("src/app.js", "mine\n");
    let src = repo.path("src");
    fs::set_permissions(&src, fs::Permissions::from_mode(0o555)).unwrap();
    // Root may change it anyway.
    let may = fs::write(src.join("try"), "").is_ok();
    let before = repo.everything();
    let back = try_back(&repo, &made.id);
    fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
    if !may {
        assert!(matches!(stop(back), Stop::PutBack { .. }));
        assert_eq!(repo.everything(), before);
    }
}

// ---- When one is due ----

#[test]
fn a_session_that_starts_is_due_a_checkpoint() {
    for source in ["startup", "resume", "clear", "fork"] {
        let due = checkpoints::due(&Moment::SessionStart { source });
        assert_eq!(due, Some(Reason::SessionStart), "{source}");
    }
    // The same work goes on.
    let compact = Moment::SessionStart { source: "compact" };
    assert_eq!(checkpoints::due(&compact), None);
}

fn due_before(tool: &str, command: &str) -> bool {
    let input = json!({ "command": command });
    let due = checkpoints::due(&Moment::ToolCall {
        tool,
        input: &input,
    });
    assert!(matches!(due, None | Some(Reason::RiskyCommand)));
    due.is_some()
}

#[test]
fn commands_that_can_lose_work_are_due_a_checkpoint() {
    for command in [
        "rm -rf src",
        "cd app && rm old.txt",
        "sudo rm x",
        "/bin/rm x",
        "bash -c 'rm -rf build'",
        "ls\nrm x",
        "mv a b",
        "git reset --hard",
        "git -C app checkout -- .",
        "git.exe clean -fdx",
        "git stash",
        "git pull --rebase",
        "git restore menu.txt",
        "find . -name '*.js' -delete",
        "find . -name x | xargs rm",
        "sed -i 's/a/b/' menu.txt",
        "sed -E -i.bak s/a/b/ menu.txt",
        "perl -pi -e s/a/b/ menu.txt",
        "truncate -s 0 menu.txt",
        "rsync -a --delete a/ b/",
        "del /q menu.txt",
        "rmdir /s /q src",
        "cp draft.txt menu.txt",
        "copy /y a b",
        "robocopy a b /MIR",
        "ren a b",
        "echo x | tee menu.txt",
        "tar -xzf old.tgz",
        "unzip -o old.zip",
        "echo x > menu.txt",
        "echo x>menu.txt",
        "cat > menu.txt <<'EOF'\nx\nEOF",
        "node make.js 2> errors.txt",
        "ls &> \"my list.txt\"",
        "ls >| menu.txt",
    ] {
        assert!(due_before("Bash", command), "{command}");
    }
    for command in [
        "Remove-Item -Recurse src",
        "Get-ChildItem | remove-item",
        "ri src",
        "Move-Item a b",
        "Set-Content menu.txt x",
        "Clear-Content menu.txt",
        "Copy-Item a b",
        "Rename-Item a b",
        "'x' > menu.txt",
    ] {
        assert!(due_before("PowerShell", command), "{command}");
    }
}

#[test]
fn harmless_commands_are_not() {
    for command in [
        "ls -la",
        "pnpm test",
        "cargo build --release",
        "git status",
        "git diff",
        "git log --oneline",
        "git add -A",
        "git commit -m 'Add the form'",
        "cat farm.txt",
        "sed -n 1,5p menu.txt",
        "grep -rn alarm src",
        "find . -name '*.js'",
        "docker run --rm app",
        "pnpm test 2>&1",
        "pnpm test > /dev/null 2>&1",
        "pnpm test 2>/dev/null",
        "dir > NUL",
        "ls > $null",
        "echo x >> log.txt",
        "node -e 'a.map(x => x)'",
    ] {
        assert!(!due_before("Bash", command), "{command}");
    }
    assert!(!due_before("Read", "rm -rf src"), "it's no command");
    let none = json!({});
    let call = Moment::ToolCall {
        tool: "Bash",
        input: &none,
    };
    assert_eq!(checkpoints::due(&call), None);
}

// ---- What the AI reads afterwards ----

#[test]
fn the_brief_has_what_happened_the_rules_and_the_work() {
    let mut f = Fixture::new();
    let folder = f.project("Maple & Moss");
    f.session(
        &folder,
        Spec {
            id: "m1",
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            prompts: &[("Make the tea menu printable", 2)],
            ..Spec::default()
        },
    );
    let mut keep = Keep::create(&folder, "Maple & Moss");
    let id = keep.add_rule("Use pnpm, never npm.", false).unwrap();
    keep.add_decision("Use PostgreSQL.", "2026-12-16").unwrap();
    keep.save().unwrap();
    git_in(&folder, &["init", "-q"]);
    let made = checkpoints::make(
        &folder,
        Reason::SessionStart,
        ms("2026-12-17T08:00:00.000Z"),
    );
    let made = made.unwrap();
    fs::write(folder.join("mess.txt"), "x").unwrap();
    let preview = checkpoints::preview(&folder, &made.id).unwrap();
    let went = checkpoints::restore(&folder, &made.id, &preview.seen, true, NOW).unwrap();

    let card = f.card("Maple & Moss");
    let now = ms("2026-12-17T10:00:00.000Z");
    let brief = checkpoints::brief(&folder, &went.did, Some(&card), now).unwrap();

    assert!(
        brief.contains("checkpoint from 2026-12-17 08:00 UTC"),
        "{brief}"
    );
    assert!(
        brief.contains(&format!("[{id}] Use pnpm, never npm.")),
        "{brief}"
    );
    assert!(brief.contains("Use PostgreSQL."), "{brief}");
    assert!(brief.contains("Make the tea menu printable"), "{brief}");
    assert!(!brief.contains("commit"), "none was made since: {brief}");
}

#[test]
fn the_brief_says_that_commits_stayed_and_works_without_rules_or_sessions() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "two\n");
    repo.commit("Two");
    let went = go_back(&repo, &made.id);
    let brief = checkpoints::brief(&repo.dir, &went.did, None, NOW).unwrap();
    assert!(
        brief.contains("1 commit made since is still there"),
        "{brief}"
    );
    assert!(!brief.contains("## Project rules"), "{brief}");
}

/// The files of the last session aren't changed any more.
#[test]
fn the_brief_names_no_files_as_changed() {
    let mut f = Fixture::new();
    let folder = f.project("Maple & Moss");
    f.session(
        &folder,
        Spec {
            id: "m1",
            started: "2026-12-17T08:00:00.000Z",
            ended: "2026-12-17T09:00:00.000Z",
            edits: &[("src/broken.js", 3)],
            ..Spec::default()
        },
    );
    let card = f.card("Maple & Moss");
    assert_eq!(card.files_changed.total, 1);
    git_in(&folder, &["init", "-q"]);
    let made = checkpoints::make(&folder, Reason::Asked, NOW).unwrap();
    let preview = checkpoints::preview(&folder, &made.id).unwrap();
    let brief = checkpoints::brief(&folder, &preview, Some(&card), NOW).unwrap();
    assert!(!brief.contains("broken.js"), "{brief}");
}

// ---- From the review of the joined parts (2027-01-01) ----

/// Git takes these for its own folder on some disks. It leaves them out of a
/// tree with only a warning.
#[test]
fn a_file_that_git_refuses_to_keep_is_named_and_left_alone() {
    let repo = Repo::new();
    let made = repo.make();
    repo.write("menu.txt", "changed\n");
    let names: &[&str] = match cfg!(windows) {
        // Beside `.git`, that is the folder itself.
        true => &["vendor/git~1"],
        false => &["git~1", ".git.", "vendor/.git /config"],
    };
    for name in names {
        repo.write(name, "precious\n");
    }
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    for name in names {
        assert!(!preview.files.iter().any(|file| file.path == *name));
        let left = preview.left_alone.iter().find(|one| one.path == *name);
        assert_eq!(left.unwrap().why, Why::Name, "{name}");
    }
    go_back(&repo, &made.id);
    assert_eq!(repo.read("menu.txt"), "tea\n");
    for name in names {
        assert_eq!(repo.read(name), "precious\n");
    }
    let named = checkpoints::make(&repo.dir, Reason::Asked, NOW + 2 * MINUTE).unwrap();
    assert_eq!(named.skipped.len(), names.len());
}

/// As a power cut can leave it: git syncs nothing by itself.
#[test]
fn one_damaged_checkpoint_does_not_hide_the_others() {
    let repo = Repo::new();
    let good = repo.make();
    repo.write("menu.txt", "changed\n");
    let bad = checkpoints::make(&repo.dir, Reason::Asked, NOW + MINUTE).unwrap();
    let (folder, rest) = bad.commit.split_at(2);
    let object = repo.path(&format!(".git/objects/{folder}/{rest}"));
    fs::remove_file(&object).unwrap();
    fs::write(&object, "").unwrap();

    let ids = || -> Vec<String> {
        let list = checkpoints::list(&repo.dir).unwrap();
        list.into_iter().map(|one| one.id).collect()
    };
    assert_eq!(ids(), std::slice::from_ref(&good.id));
    assert_eq!(checkpoints::prune(&repo.dir, NOW + DAY).unwrap(), 0);
    assert!(repo.git(&["show-ref"]).contains(&bad.id), "kept for now");
    go_back(&repo, &good.id);
    assert_eq!(repo.read("menu.txt"), "tea\n");

    // Also when it's gone altogether, where the person's own `git gc` would
    // fail for as long as something names it.
    fs::remove_file(&object).unwrap();
    assert_eq!(checkpoints::prune(&repo.dir, NOW + 8 * DAY).unwrap(), 1);
    assert!(!repo.git(&["show-ref"]).contains(&bad.id));
    repo.git(&["gc", "-q"]);
    assert!(ids().contains(&good.id));
}

#[cfg(unix)]
#[test]
fn a_folder_whose_file_changes_stays_the_same_folder() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let repo = Repo::new();
    repo.write("private/notes.txt", "then\n");
    let folder = repo.path("private");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    let made = repo.make();
    repo.write("private/notes.txt", "now\n");
    repo.write("new/only.txt", "new\n");
    let about = || {
        let found = fs::metadata(&folder).unwrap();
        (found.ino(), found.mode() & 0o777)
    };
    let before = about();
    go_back(&repo, &made.id);
    assert_eq!(repo.read("private/notes.txt"), "then\n");
    assert_eq!(about(), before);
    assert!(!repo.has("new"), "an empty folder still goes");
}

/// Root can look into every folder, so this says nothing there.
#[cfg(unix)]
#[test]
fn files_in_a_folder_that_lets_nobody_in_are_named() {
    use std::os::unix::fs::PermissionsExt;
    let repo = Repo::new();
    let folder = repo.path("src");
    let mode = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o600);
    let locked = fs::symlink_metadata(repo.path("src/app.js")).is_err();
    let made = checkpoints::make(&repo.dir, Reason::Asked, NOW);
    mode(0o755);
    if locked {
        let skipped = made.unwrap().skipped;
        let found = skipped.iter().find(|one| one.path == "src/app.js");
        assert_eq!(found.unwrap().why, Why::Unreadable);
    }
}

/// A repository copied from Windows or a Mac says that capitals don't count.
#[cfg(target_os = "linux")]
#[test]
fn names_that_differ_in_capitals_are_both_kept_where_they_are_two_files() {
    let repo = Repo::new();
    repo.git(&["config", "core.ignorecase", "true"]);
    repo.write("MENU.txt", "another\n");
    let made = repo.make();
    assert_eq!(repo.held(&made.commit, "files/MENU.txt"), "another\n");
    repo.remove("MENU.txt");
    go_back(&repo, &made.id);
    assert_eq!(repo.read("MENU.txt"), "another\n");
    assert_eq!(repo.read("menu.txt"), "tea\n");
}

#[test]
fn what_git_was_told_to_take_no_notice_of_stays_so() {
    let repo = Repo::new();
    repo.write("other.txt", "one\n");
    repo.commit("More");
    for name in ["menu.txt", "other.txt"] {
        repo.write(name, "staged\n");
    }
    repo.git(&["add", "-A"]);
    let made = repo.make();
    repo.git(&["reset", "-q"]);
    repo.git(&["update-index", "--skip-worktree", "menu.txt"]);
    repo.git(&["update-index", "--assume-unchanged", "other.txt"]);
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert_eq!(preview.staged, ["menu.txt", "other.txt"]);
    go_back(&repo, &made.id);
    let listed = repo.git(&["ls-files", "-v"]);
    assert!(listed.contains("S menu.txt"), "{listed}");
    assert!(listed.contains("h other.txt"), "{listed}");
}
