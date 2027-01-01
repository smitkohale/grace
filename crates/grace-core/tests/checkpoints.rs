//! Safe stop's checkpoints (spec §8.8), on throwaway repositories only.

use grace_core::checkpoints::{self, Reason, Stop, Why};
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

    assert_eq!(checkpoints::prune(&repo.dir, NOW + DAY).unwrap(), 2);

    let left = checkpoints::list(&repo.dir).unwrap();
    assert_eq!(left.len(), checkpoints::KEEP);
    assert_eq!(left.last().unwrap().made_ms, NOW + 2 * MINUTE);
    assert_eq!(repo.everything(), before);
    repo.git(&["rev-parse", "--verify", "refs/grace/other"]);
    repo.git(&["rev-parse", "--verify", "refs/grace/checkpoints/not-hers"]);
    assert_eq!(checkpoints::prune(&repo.dir, NOW + DAY).unwrap(), 0);
}
