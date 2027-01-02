//! Going back among the kinds of files and programs that people have on
//! Windows: a document open in Word, a virus scanner, long paths, read-only
//! files, both line endings, other drives. On throwaway repositories only.
//! What works the same elsewhere runs there too.

use grace_core::checkpoints::{self, Checkpoint, Reason, Restored};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const NOW: i64 = 1_798_786_800_000;

struct Repo {
    _temp: tempfile::TempDir,
    dir: PathBuf,
}

type Files = BTreeMap<String, Vec<u8>>;

impl Repo {
    /// With git's usual settings on Windows, and nothing in it.
    fn new() -> Repo {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Café menü");
        fs::create_dir(&dir).unwrap();
        let repo = Repo { _temp: temp, dir };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "core.autocrlf", "true"]);
        repo.git(&["config", "core.safecrlf", "false"]);
        repo.git(&["config", "core.longpaths", "true"]);
        repo
    }

    /// The person's own git, away from this computer's settings.
    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(["-c", "user.name=Sam", "-c", "user.email=sam@example.com"])
            // Git trusts no network share until the person says so.
            .args(["-c", "safe.directory=*"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.dir.join("no-such-settings"))
            .output()
            .unwrap();
        let why = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {why}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn commit(&self) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", "Start"]);
    }

    fn path(&self, name: &str) -> PathBuf {
        name.split('/')
            .fold(self.dir.clone(), |at, part| at.join(part))
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.path(name)).unwrap();
    }

    fn files(&self) -> Files {
        let mut files = Files::new();
        gather(&self.dir, "", &mut files);
        files
    }

    fn make(&self) -> Checkpoint {
        checkpoints::make(&self.dir, Reason::Asked, NOW).unwrap()
    }

    fn try_back(&self, id: &str) -> anyhow::Result<Restored> {
        let preview = checkpoints::preview(&self.dir, id)?;
        checkpoints::restore(&self.dir, id, &preview.seen, true, NOW + 60_000)
    }

    /// Goes back to `id`, where the files were `then`. Then undoes it, and
    /// goes back once more.
    fn there_and_back(&self, id: &str, then: &Files) {
        let (now, staged) = (self.files(), self.git(&["ls-files", "-s"]));
        let restored = self.try_back(id).unwrap();
        assert_eq!(restored.kept, None);
        same(&self.files(), then);
        self.try_back(&restored.undo.unwrap().id).unwrap();
        same(&self.files(), &now);
        assert_eq!(self.git(&["ls-files", "-s"]), staged);
        self.try_back(id).unwrap();
        same(&self.files(), then);
        assert_eq!(self.left_behind(), Vec::<String>::new());
    }

    /// What's in Grace's folder besides her lock and the files she knows.
    fn left_behind(&self) -> Vec<String> {
        let git_dir = self.git(&["rev-parse", "--absolute-git-dir"]);
        let entries = fs::read_dir(Path::new(git_dir.trim()).join("grace")).unwrap();
        let names = entries.map(|one| one.unwrap().file_name().to_string_lossy().into_owned());
        names
            .filter(|name| name != "going-back.lock" && !name.starts_with("known-"))
            .collect()
    }
}

fn same(files: &Files, wanted: &Files) {
    let text = |files: &Files| -> Vec<(String, String)> {
        let lines = files.iter();
        lines
            .map(|(name, bytes)| (name.clone(), String::from_utf8_lossy(bytes).into_owned()))
            .collect()
    };
    assert_eq!(text(files), text(wanted));
}

fn gather(dir: &Path, prefix: &str, files: &mut Files) {
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if name == ".git" {
            continue;
        }
        match entry.file_type().unwrap().is_dir() {
            true => gather(&entry.path(), &format!("{name}/"), files),
            false => drop(files.insert(name, fs::read(entry.path()).unwrap())),
        }
    }
}

/// Windows programs that don't ask for more stop at 260 letters.
#[test]
fn files_with_very_long_paths_come_back() {
    let repo = Repo::new();
    let deep = ["a long folder name, as some tools make them"; 7].join("/");
    let [changed, deleted, new] = ["changed", "deleted", "new"].map(|n| format!("{deep}/{n}.txt"));
    assert!(repo.path(&changed).as_os_str().len() > 300);
    repo.write(&changed, "one\n");
    repo.write(&deleted, "two\n");
    repo.commit();
    repo.write(&changed, "one, and not committed\n");
    let (made, then) = (repo.make(), repo.files());

    repo.write(&changed, "broken\n");
    repo.remove(&deleted);
    repo.write(&new, "the AI's\n");
    repo.there_and_back(&made.id, &then);
}

#[test]
fn read_only_files_go_back_too() {
    let repo = Repo::new();
    let read_only = |name: &str, is: bool| {
        let mut rights = fs::metadata(repo.path(name)).unwrap().permissions();
        rights.set_readonly(is);
        fs::set_permissions(repo.path(name), rights).unwrap();
    };
    for name in ["changed.txt", "deleted.txt"] {
        repo.write(name, "mine\n");
    }
    repo.commit();
    read_only("changed.txt", true);
    let (made, then) = (repo.make(), repo.files());

    read_only("changed.txt", false);
    repo.write("changed.txt", "broken\n");
    repo.remove("deleted.txt");
    repo.write("new.txt", "the AI's\n");
    read_only("changed.txt", true);
    read_only("new.txt", true);
    repo.there_and_back(&made.id, &then);
}

/// `core.autocrlf=true` is what Git for Windows suggests. It must not touch
/// what comes back, whatever the file's endings are.
#[test]
fn both_line_endings_come_back_byte_for_byte() {
    let repo = Repo::new();
    for part in ["committed", "staged", "untracked"] {
        repo.write(&format!("{part} windows.txt"), "one\r\ntwo\r\n");
        repo.write(&format!("{part} unix.txt"), "one\ntwo\n");
        repo.write(&format!("{part} mixed.txt"), "one\r\ntwo\nthree\r\n");
        match part {
            "committed" => repo.commit(),
            "staged" => drop(repo.git(&["add", "-A"])),
            _ => {}
        }
    }
    let (made, then) = (repo.make(), repo.files());

    // An AI's editor that only swaps the endings.
    for name in then.keys() {
        let text = String::from_utf8(then[name].clone()).unwrap();
        let text = match text.contains("\r\n") {
            true => text.replace("\r\n", "\n"),
            false => text.replace('\n', "\r\n"),
        };
        repo.write(name, &text);
    }
    repo.git(&["add", "committed windows.txt"]);
    repo.there_and_back(&made.id, &then);
}

/// Renamed by hand, so that git, which doesn't count capitals on Windows and
/// most Macs, never heard of it. The text is safe. The name can get back the
/// capitals that git knows, also after the undo.
#[test]
fn a_renamed_readme_keeps_its_text() {
    let repo = Repo::new();
    repo.write("readme.md", "hello\n");
    repo.write("menu.txt", "tea\n");
    repo.commit();
    repo.write("readme.md", "hello, and not committed\n");
    let (made, then) = (repo.make(), repo.files());

    fs::rename(repo.path("readme.md"), repo.path("README.md")).unwrap();
    repo.write("README.md", "broken\n");
    repo.write("menu.txt", "broken\n");
    let small = |files: Files| -> Files {
        let count = files.len();
        let files = files
            .into_iter()
            .map(|(name, text)| (name.to_lowercase(), text));
        let files: Files = files.collect();
        assert_eq!(files.len(), count, "one file under two names");
        files
    };
    let now = small(repo.files());
    let restored = repo.try_back(&made.id).unwrap();
    same(&small(repo.files()), &then);
    repo.try_back(&restored.undo.unwrap().id).unwrap();
    same(&small(repo.files()), &now);
}

#[cfg(windows)]
mod windows {
    use super::*;
    use grace_core::checkpoints::{Stop, Why};
    use std::fs::File;
    use std::os::windows::fs::OpenOptionsExt;

    const OTHERS_MAY_READ: u32 = 1;
    const OTHERS_MAY_DO_ALL: u32 = 1 | 2 | 4;

    /// As another program has a file open.
    fn open(repo: &Repo, name: &str, others: u32) -> File {
        let mut options = File::options();
        options.read(true).write(true).share_mode(others);
        options.open(repo.path(name)).unwrap()
    }

    /// Three files that changed since the checkpoint, and one new one.
    fn changed() -> (Repo, Checkpoint, Files) {
        let repo = Repo::new();
        for name in ["a.txt", "report.docx", "z.txt"] {
            repo.write(name, "mine\n");
        }
        repo.commit();
        let (made, then) = (repo.make(), repo.files());
        for name in ["a.txt", "report.docx", "z.txt", "new.txt"] {
            repo.write(name, "broken\n");
        }
        (repo, made, then)
    }

    /// Word and Excel let others read a document, but not move it.
    #[test]
    fn a_document_open_in_word_puts_everything_back() {
        let (repo, made, then) = changed();
        let word = open(&repo, "report.docx", OTHERS_MAY_READ);
        let before = repo.files();
        let stopped = repo.try_back(&made.id).unwrap_err();
        let Some(Stop::PutBack { why, .. }) = stopped.downcast_ref::<Stop>() else {
            panic!("{stopped:?}");
        };
        assert!(why.contains("report.docx"), "{why}");
        same(&repo.files(), &before);
        assert_eq!(repo.left_behind(), Vec::<String>::new());

        drop(word);
        repo.there_and_back(&made.id, &then);
    }

    /// Nobody else may even read it, so the undo can't have it either.
    #[test]
    fn a_locked_file_is_named_and_left_alone() {
        let (repo, made, mut then) = changed();
        let lock = open(&repo, "report.docx", 0);
        let preview = checkpoints::preview(&repo.dir, &made.id).unwrap();
        let left: Vec<_> = preview.left_alone.iter().collect();
        assert_eq!(left.len(), 1, "{left:?}");
        assert_eq!(left[0].path, "report.docx");
        assert_eq!(left[0].why, Why::Unreadable);
        repo.try_back(&made.id).unwrap();
        drop(lock);
        then.insert("report.docx".into(), b"broken\n".to_vec());
        same(&repo.files(), &then);
    }

    /// Most editors and virus scanners don't keep others from a file.
    #[test]
    fn a_file_open_in_an_editor_goes_back() {
        let (repo, made, then) = changed();
        let editor = ["a.txt", "new.txt"].map(|name| open(&repo, name, OTHERS_MAY_DO_ALL));
        repo.there_and_back(&made.id, &then);
        drop(editor);
    }

    /// A terminal or a dev server in a folder keeps Windows from removing it.
    #[test]
    fn a_folder_that_a_program_works_in_can_lose_its_files() {
        let (repo, made, then) = changed();
        repo.write("drafts/one.txt", "the AI's\n");
        let mut shell = Command::new("cmd")
            .args(["/d", "/c", "pause"])
            .current_dir(repo.path("drafts"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        repo.there_and_back(&made.id, &then);
        drop(shell.stdin.take());
        shell.wait().unwrap();
    }

    fn drive(path: &Path) -> String {
        let path = path.canonicalize().unwrap();
        let path = path.to_string_lossy();
        path.trim_start_matches(r"\\?\")
            .chars()
            .take(1)
            .collect::<String>()
            .to_uppercase()
    }

    /// GitHub's computer has the temporary folder on C: and the build on D:.
    #[test]
    fn a_worktree_on_another_drive_goes_back() {
        let main = Repo::new();
        main.write("menu.txt", "tea\n");
        main.commit();
        let temp = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let dir = temp.path().join("side");
        if drive(&main.dir) == drive(temp.path()) {
            println!("Only one drive here, so this tries a worktree on the same one.");
        }
        main.git(&["worktree", "add", "-q", "-b", "side", dir.to_str().unwrap()]);
        let side = Repo { _temp: temp, dir };
        let mut then = side.files();
        // A worktree's `.git` is a file. `files` leaves it out.
        then.remove(".git");
        let made = side.make();
        side.write("menu.txt", "broken\n");
        side.write("new.txt", "the AI's\n");
        side.there_and_back(&made.id, &then);
        assert!(!side.path(".grace-going-back").exists());
    }

    /// This computer's own C: as a network share, which its administrators
    /// have. GitHub's git trusts every folder. Where git doesn't, Grace says
    /// so and changes nothing.
    #[test]
    fn a_project_on_a_network_share_goes_back() {
        let local = Repo::new();
        local.write("menu.txt", "tea\n");
        local.commit();
        let full = local.dir.canonicalize().unwrap();
        let full = full.to_string_lossy();
        let share = full.trim_start_matches(r"\\?\").replacen(':', "$", 1);
        let dir = PathBuf::from(format!(r"\\localhost\{share}"));
        if !dir.exists() {
            assert!(std::env::var_os("CI").is_none(), "no {}", dir.display());
            println!("Skipped: only an administrator has {}", dir.display());
            return;
        }
        let repo = Repo {
            _temp: tempfile::tempdir().unwrap(),
            dir,
        };
        let then = repo.files();
        let made = match checkpoints::make(&repo.dir, Reason::Asked, NOW) {
            Ok(made) => made,
            Err(error) => {
                let why = format!("{error:#}");
                assert!(std::env::var_os("CI").is_none(), "{why}");
                assert!(why.contains("dubious ownership"), "{why}");
                assert_eq!(repo.files(), then);
                return;
            }
        };
        repo.write("menu.txt", "broken\n");
        repo.write("new.txt", "the AI's\n");
        repo.there_and_back(&made.id, &then);
    }
}
