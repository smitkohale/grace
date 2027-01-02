//! The list of files that Grace knows, which makes a checkpoint before a
//! command quick in a big project (spec §8.8). Whatever happens to a file or
//! to the list, the checkpoint holds what's on the disk. On throwaway
//! repositories only.

use grace_core::checkpoints::{self, Checkpoint, Reason};
use std::collections::BTreeMap;
use std::fs::{self, File, FileTimes};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use tempfile::TempDir;

const NOW: i64 = 1_798_786_800_000;

struct Repo {
    _temp: TempDir,
    dir: PathBuf,
}

fn git_in(dir: &Path, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Sam", "-c", "user.email=sam@example.com"])
        .args(args)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "git {args:?}: {said}");
    output.stdout
}

impl Repo {
    /// With `menu.txt` committed, and `drinks.txt` new.
    fn new() -> Repo {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Café menü");
        fs::create_dir(&dir).unwrap();
        let repo = Repo { _temp: temp, dir };
        repo.git(&["init", "-q", "-b", "main"]);
        // Git for Windows would write a worktree's files with other line ends.
        repo.git(&["config", "core.autocrlf", "false"]);
        repo.write("menu.txt", "tea\n");
        repo.git(&["add", "-A"]);
        repo.git(&["commit", "-q", "-m", "Start"]);
        repo.write("drinks.txt", "cola\n");
        repo
    }

    /// The same, once Grace knows both files.
    fn known() -> Repo {
        let repo = Repo::new();
        repo.gets_known(&repo.dir);
        repo
    }

    fn gets_known(&self, dir: &Path) {
        // A file that changed in the last 2 seconds isn't remembered.
        std::thread::sleep(Duration::from_millis(2100));
        checkpoints::make(dir, Reason::Asked, NOW).unwrap();
        let known = self.list(dir);
        let known = fs::read_to_string(known).unwrap();
        for name in ["menu.txt", "drinks.txt"] {
            assert!(known.contains(&format!(" {name}\0")), "{name}: {known}");
        }
    }

    fn list(&self, dir: &Path) -> PathBuf {
        let git_dir = git_in(dir, &["rev-parse", "--absolute-git-dir"]);
        let folder = PathBuf::from(String::from_utf8(git_dir).unwrap().trim()).join("grace");
        let entries = fs::read_dir(folder).unwrap().map(|one| one.unwrap().path());
        let is_list = |path: &PathBuf| path.to_string_lossy().contains("known-");
        let mut lists = entries.filter(is_list);
        let list = lists.next().unwrap();
        assert_eq!(lists.next(), None);
        list
    }

    fn git(&self, args: &[&str]) -> Vec<u8> {
        git_in(&self.dir, args)
    }

    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// What a checkpoint before a command holds.
    fn holds(&self) -> BTreeMap<String, String> {
        self.holds_in(&self.dir, Reason::RiskyCommand).0
    }

    fn holds_in(&self, dir: &Path, reason: Reason) -> (BTreeMap<String, String>, Checkpoint) {
        let made = checkpoints::make(dir, reason, NOW + 1).unwrap();
        assert_eq!(made.skipped, []);
        let args = ["ls-tree", "-r", "-z", "--name-only", "--full-tree"];
        let names = self.git(&[&args[..], &[&made.commit]].concat());
        let names = String::from_utf8(names).unwrap();
        let names = names
            .split('\0')
            .filter_map(|one| one.strip_prefix("files/"));
        let files = names.map(|name| {
            let text = self.git(&["cat-file", "blob", &format!("{}:files/{name}", made.commit)]);
            (name.to_string(), String::from_utf8(text).unwrap())
        });
        (files.collect(), made)
    }
}

fn files(wanted: &[(&str, &str)]) -> BTreeMap<String, String> {
    let wanted = wanted.iter();
    wanted
        .map(|(name, text)| (name.to_string(), text.to_string()))
        .collect()
}

/// Gives a file the time that another look had seen.
fn set_time(path: &Path, like: &fs::Metadata) {
    let file = File::options().write(true).open(path).unwrap();
    let times = FileTimes::new().set_modified(like.modified().unwrap());
    file.set_times(times).unwrap();
}

#[test]
fn nothing_changed_is_the_same_checkpoint() {
    let repo = Repo::known();
    let (holds, made) = repo.holds_in(&repo.dir, Reason::RiskyCommand);
    assert_eq!(
        holds,
        files(&[("drinks.txt", "cola\n"), ("menu.txt", "tea\n")])
    );
    assert_eq!(made.reason, Reason::Asked);
}

#[test]
fn the_same_size_with_another_content_is_seen() {
    let repo = Repo::known();
    repo.write("menu.txt", "ale\n");
    assert_eq!(
        repo.holds(),
        files(&[("drinks.txt", "cola\n"), ("menu.txt", "ale\n")])
    );
}

#[test]
fn the_same_time_with_another_content_is_seen() {
    let repo = Repo::known();
    let path = repo.dir.join("menu.txt");
    let before = fs::metadata(&path).unwrap();
    repo.write("menu.txt", "coffee\n");
    set_time(&path, &before);
    assert_eq!(repo.holds()["menu.txt"], "coffee\n");
}

/// Windows shows nothing of this, short of reading the file. There, the next
/// session's first checkpoint has it.
#[test]
fn the_same_size_and_time_with_another_content_is_seen_in_the_end() {
    let repo = Repo::known();
    let path = repo.dir.join("menu.txt");
    let before = fs::metadata(&path).unwrap();
    repo.write("menu.txt", "ale\n");
    set_time(&path, &before);
    if cfg!(unix) {
        assert_eq!(repo.holds()["menu.txt"], "ale\n");
    }
    let (holds, _) = repo.holds_in(&repo.dir, Reason::SessionStart);
    assert_eq!(holds["menu.txt"], "ale\n");
}

#[test]
fn a_file_replaced_by_an_older_one_is_seen() {
    let repo = Repo::new();
    let old = repo.dir.join("../old.txt");
    fs::write(&old, "ale\n").unwrap();
    repo.gets_known(&repo.dir);
    fs::rename(&old, repo.dir.join("menu.txt")).unwrap();
    assert_eq!(repo.holds()["menu.txt"], "ale\n");
}

#[test]
fn files_that_swap_their_names_are_seen() {
    let repo = Repo::known();
    let at = |name: &str| repo.dir.join(name);
    fs::rename(at("menu.txt"), at("../aside")).unwrap();
    fs::rename(at("drinks.txt"), at("menu.txt")).unwrap();
    fs::rename(at("../aside"), at("drinks.txt")).unwrap();
    assert_eq!(
        repo.holds(),
        files(&[("drinks.txt", "tea\n"), ("menu.txt", "cola\n")])
    );
}

#[test]
fn a_renamed_and_a_deleted_file_are_seen() {
    let repo = Repo::known();
    fs::rename(repo.dir.join("drinks.txt"), repo.dir.join("cold.txt")).unwrap();
    fs::remove_file(repo.dir.join("menu.txt")).unwrap();
    assert_eq!(repo.holds(), files(&[("cold.txt", "cola\n")]));
}

#[test]
fn a_name_that_only_changed_its_capitals_is_seen() {
    let repo = Repo::known();
    fs::rename(repo.dir.join("drinks.txt"), repo.dir.join("Drinks.txt")).unwrap();
    assert_eq!(
        repo.holds(),
        files(&[("Drinks.txt", "cola\n"), ("menu.txt", "tea\n")])
    );
}

#[test]
fn a_damaged_or_missing_list_means_reading_everything() {
    let repo = Repo::known();
    let list = repo.list(&repo.dir);
    let whole = fs::read(&list).unwrap();
    let mut other = whole.clone();
    other[10] ^= 1;
    for (n, damaged) in [&b""[..], b"\0", &whole[..whole.len() / 2], &other]
        .iter()
        .enumerate()
    {
        fs::write(&list, damaged).unwrap();
        let text = format!("tea {n}\n");
        repo.write("menu.txt", &text);
        assert_eq!(
            repo.holds(),
            files(&[("drinks.txt", "cola\n"), ("menu.txt", &text)])
        );
    }
    fs::remove_file(&list).unwrap();
    assert_eq!(repo.holds()["drinks.txt"], "cola\n");
}

/// The list names files that git no longer has.
#[test]
fn a_list_without_its_commit_is_not_used() {
    let repo = Repo::known();
    let refs = String::from_utf8(repo.git(&["for-each-ref", "--format=%(refname)"])).unwrap();
    for name in refs.lines().filter(|name| name.contains("/grace/")) {
        repo.git(&["update-ref", "-d", name]);
    }
    repo.git(&["gc", "-q", "--prune=now"]);
    assert_eq!(
        repo.holds(),
        files(&[("drinks.txt", "cola\n"), ("menu.txt", "tea\n")])
    );
}

/// Git keeps what the list names, also when the checkpoints are gone.
#[test]
fn what_the_list_names_stays_in_git() {
    let repo = Repo::known();
    let refs = String::from_utf8(repo.git(&["for-each-ref", "--format=%(refname)"])).unwrap();
    for name in refs.lines().filter(|name| name.contains("/checkpoints/")) {
        repo.git(&["update-ref", "-d", name]);
    }
    repo.git(&["gc", "-q", "--prune=now"]);
    assert_eq!(
        repo.holds(),
        files(&[("drinks.txt", "cola\n"), ("menu.txt", "tea\n")])
    );
    checkpoints::prune(&repo.dir, NOW).unwrap();
    repo.git(&["fsck", "--strict"]);
}

#[test]
fn each_worktree_has_its_own_list() {
    let repo = Repo::new();
    let other = repo.dir.join("../other");
    repo.git(&["worktree", "add", "-q", "../other"]);
    fs::write(other.join("drinks.txt"), "milk\n").unwrap();
    repo.gets_known(&repo.dir);
    repo.gets_known(&other);
    repo.write("menu.txt", "ale\n");
    let (there, _) = repo.holds_in(&other, Reason::RiskyCommand);
    assert_eq!(
        there,
        files(&[("drinks.txt", "milk\n"), ("menu.txt", "tea\n")])
    );
    assert_eq!(
        repo.holds(),
        files(&[("drinks.txt", "cola\n"), ("menu.txt", "ale\n")])
    );
}

#[test]
fn a_file_that_git_starts_or_stops_ignoring_is_seen() {
    let repo = Repo::known();
    repo.write(".git/info/exclude", "drinks.txt\n");
    assert_eq!(repo.holds(), files(&[("menu.txt", "tea\n")]));
    repo.write("drinks.txt", "milk\n");
    repo.write(".git/info/exclude", "");
    assert_eq!(
        repo.holds(),
        files(&[("drinks.txt", "milk\n"), ("menu.txt", "tea\n")])
    );
}

/// Git doesn't take `git~1`. That's said each time, also when all else is
/// known.
#[test]
fn a_name_that_git_refuses_is_named_every_time() {
    let repo = Repo::new();
    repo.write("vendor/git~1", "mine\n");
    for reason in [Reason::Asked, Reason::RiskyCommand, Reason::RiskyCommand] {
        let made = checkpoints::make(&repo.dir, reason, NOW).unwrap();
        let skipped: Vec<&str> = made.skipped.iter().map(|one| one.path.as_str()).collect();
        assert_eq!(skipped, ["vendor/git~1"]);
    }
}

/// With many new files, git gets them as one pack.
#[test]
fn many_new_files_keep_every_byte() {
    let repo = Repo::new();
    repo.git(&["config", "core.autocrlf", "true"]);
    repo.write(".gitattributes", "*.txt text eol=lf\n");
    for n in 0..300 {
        repo.write(
            &format!("many/Größe {n}.txt"),
            format!("{n}\r\nblob\ndata 3\n\r"),
        );
    }
    repo.write("many/empty.txt", "");
    repo.write("many/twin.txt", "0\r\nblob\ndata 3\n\r");
    repo.write("many/big.txt", "big\r\n".repeat(400_000));
    let then = repo.holds();
    assert_eq!(then.len(), 306);
    assert_eq!(then["many/Größe 299.txt"], "299\r\nblob\ndata 3\n\r");
    assert_eq!(then["many/empty.txt"], "");
    assert_eq!(then["many/twin.txt"], "0\r\nblob\ndata 3\n\r");
    assert_eq!(then["many/big.txt"].len(), 2_000_000);
    let packs = fs::read_dir(repo.dir.join(".git/objects/pack")).unwrap();
    let packs = packs.filter(|one| {
        let path = one.as_ref().unwrap().path();
        path.extension().is_some_and(|end| end == "pack")
    });
    assert_eq!(packs.count(), 1);

    let (_, made) = repo.holds_in(&repo.dir, Reason::Asked);
    fs::remove_dir_all(repo.dir.join("many")).unwrap();
    let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
    assert_eq!(preview.files.len(), 303);
    checkpoints::restore(&repo.dir, &made.id, &preview.seen, true, NOW + 2).unwrap();
    assert_eq!(repo.holds(), then);
}
