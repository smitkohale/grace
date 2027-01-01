//! Safe stop's checkpoints (spec §8.8): how a project's folder was, kept in
//! git so that the person can go back to it.
//!
//! A checkpoint is a commit that no branch leads to. It holds the files as
//! they are on disk, what was staged, and the names of what git ignores.
//! Making one changes nothing of the person's: not their branch, what they
//! staged, their stash or their files. Git's filters stay off, so every byte
//! comes back as it was and no program named in a repository's settings runs.

use crate::fingerprint::fnv1a64;
use crate::{paths, process};
use anyhow::{Context as _, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

/// Where Grace's refs are. She never touches any other.
const REFS: &str = "refs/grace/checkpoints/";
/// How many checkpoints each folder keeps.
pub const KEEP: usize = 50;
/// How long the ones from before going back stay. They aren't counted, since
/// they can hold the only copy of someone's work.
pub const KEEP_UNDO_DAYS: i64 = 30;
/// Bigger files aren't kept, so that checkpoints don't fill the disk.
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// The modes git has for a file, a program, a link and another repository.
const FILE: &str = "100644";
const PROGRAM: &str = "100755";
const LINK: &str = "120000";
const REPOSITORY: &str = "160000";

/// Why Grace stopped, when it's something the person can do something about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    NoGit,
    NotARepository,
}

impl fmt::Display for Stop {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Stop::NoGit => write!(
                f,
                "Git isn't installed on this computer, and Safe stop needs it."
            ),
            Stop::NotARepository => write!(
                f,
                "This folder isn't in a git repository, so Grace can't make checkpoints of it."
            ),
        }
    }
}

impl std::error::Error for Stop {}

/// Why a checkpoint was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    SessionStart,
    RiskyCommand,
    /// Grace was about to go back to another one. This one undoes it.
    BeforeRestore,
    /// The person or the AI asked for it.
    Asked,
}

/// Why something isn't in a checkpoint. Going back leaves it alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// By its name, it can hold passwords or keys.
    Credentials,
    /// Its own repository, or a submodule.
    OtherRepository,
    /// Over [`MAX_FILE_BYTES`].
    TooBig,
    /// Another program has it locked, or the person may not read it.
    Unreadable,
    /// Its name isn't Unicode.
    Name,
    /// A link, on Windows, where making one again takes special rights.
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Skipped {
    /// From the project's folder, with `/` between folders.
    pub path: String,
    pub why: Why,
}

/// What a checkpoint says about itself, in its commit's message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Names it in the other functions.
    #[serde(default)]
    pub id: String,
    /// The commit that holds it.
    #[serde(default)]
    pub commit: String,
    pub made_ms: i64,
    pub reason: Reason,
    /// The commit the person was on; `None` before the first one.
    pub head: Option<String>,
    /// `None` when they weren't on a branch.
    pub branch: Option<String>,
    /// "merge", "rebase", "cherry-pick" or "revert", when one wasn't finished.
    pub under_way: Option<String>,
    /// Some files had conflicts to solve.
    pub conflicts: bool,
    /// Git was told to keep some of the files out of the folder.
    pub sparse: bool,
    /// What was left out, and why.
    pub skipped: Vec<Skipped>,
    /// How many files and folders were left out because git ignores them.
    pub ignored: usize,
}

/// Makes a checkpoint of `folder`. When nothing changed since the newest one,
/// that one is returned.
pub fn make(folder: &Path, reason: Reason, now_ms: i64) -> Result<Checkpoint> {
    let place = Place::open(folder)?;
    let seen = place.look(true, &BTreeSet::new())?;
    place.save(&seen, reason, now_ms)
}

/// The folder's checkpoints, newest first.
pub fn list(folder: &Path) -> Result<Vec<Checkpoint>> {
    let kept = Place::open(folder)?.kept()?;
    Ok(kept.into_iter().map(|one| one.checkpoint).collect())
}

/// Removes old checkpoints, of every folder in the repository: all but the
/// newest [`KEEP`] of each, and those from before going back after
/// [`KEEP_UNDO_DAYS`]. Returns how many.
pub fn prune(folder: &Path, now_ms: i64) -> Result<usize> {
    let place = Place::open(folder)?;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut commands = Vec::new();
    let mut removed = 0;
    for one in place.all()? {
        let too_old = if one.checkpoint.reason == Reason::BeforeRestore {
            one.checkpoint.made_ms < now_ms - KEEP_UNDO_DAYS * DAY_MS
        } else {
            let count = counts.entry(one.key.clone()).or_default();
            *count += 1;
            *count > KEEP
        };
        if too_old {
            let (key, id, commit) = (&one.key, &one.checkpoint.id, &one.checkpoint.commit);
            write!(commands, "delete {REFS}{key}/{id}\0{commit}\0")?;
            removed += 1;
        }
    }
    if removed > 0 {
        place.git(&["update-ref", "--stdin", "-z"], &commands)?;
    }
    Ok(removed)
}

/// A file as git has it: its kind, and the hash of what's in it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    mode: String,
    hash: String,
}

/// Files by their path from the project's folder.
type Entries = BTreeMap<String, Entry>;

/// How the folder is right now.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Seen {
    head: Option<String>,
    branch: Option<String>,
    under_way: Option<String>,
    conflicts: bool,
    sparse: bool,
    files: Entries,
    index: Entries,
    skipped: BTreeSet<Skipped>,
    /// A whole folder ends with `/`.
    ignored: Vec<String>,
}

/// A checkpoint in the repository.
struct Kept {
    /// Which folder it's of.
    key: String,
    tree: String,
    checkpoint: Checkpoint,
}

/// The project's folder in its repository.
struct Place {
    /// The whole path, on Windows in the form that can be longer than 260
    /// letters.
    root: PathBuf,
    /// This worktree's own part of the repository.
    git_dir: PathBuf,
    /// From the top of the repository to the folder: "" or "apps/shop/".
    prefix: String,
    key: String,
}

impl Place {
    fn open(folder: &Path) -> Result<Place> {
        let found = quiet_git(folder)?;
        let args = [
            "--is-inside-work-tree",
            "--absolute-git-dir",
            "--show-prefix",
        ];
        let output = run(found, &[&["rev-parse"], &args[..]].concat(), b"")?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        let mut lines = text.lines();
        if !output.status.success() {
            let why = String::from_utf8_lossy(&output.stderr);
            if why.contains("not a git repository") {
                bail!(Stop::NotARepository);
            }
            return Err(failed("rev-parse", &output));
        }
        let (Some("true"), Some(git_dir)) = (lines.next(), lines.next()) else {
            bail!(Stop::NotARepository);
        };
        let git_dir = PathBuf::from(git_dir);
        let prefix = lines.next().unwrap_or_default().to_string();
        // A worktree besides the first keeps its name when the project moves.
        let worktree = match git_dir.join("commondir").exists() {
            true => git_dir.file_name().unwrap_or_default().to_string_lossy(),
            false => "".into(),
        };
        let place = Place {
            root: folder.canonicalize()?,
            key: fnv1a64(format!("{worktree}\n{prefix}").as_bytes()),
            git_dir,
            prefix,
        };
        // Git would list nothing of it, so a checkpoint would hold nothing.
        if !place.prefix.is_empty() {
            let args = ["check-ignore", "-q", "--no-index", "."];
            if run(place.command()?, &args, b"")?.status.success() {
                bail!(Stop::NotARepository);
            }
        }
        Ok(place)
    }

    fn command(&self) -> Result<Command> {
        quiet_git(&self.root_for_git())
    }

    /// Runs git, and gives what it printed.
    fn git(&self, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let output = run(self.command()?, args, input)?;
        match output.status.success() {
            true => Ok(output.stdout),
            false => Err(failed(args[0], &output)),
        }
    }

    /// The same, for one line; `None` when git says no.
    fn ask(&self, args: &[&str]) -> Result<Option<String>> {
        let output = run(self.command()?, args, b"")?;
        let line = || String::from_utf8_lossy(&output.stdout).trim_end().into();
        Ok(output.status.success().then(line))
    }

    /// The folder as git wants it on Windows: without `\\?\`.
    fn root_for_git(&self) -> PathBuf {
        if cfg!(windows) {
            PathBuf::from(plain(&self.root.to_string_lossy()))
        } else {
            self.root.clone()
        }
    }

    fn on_disk(&self, path: &str) -> PathBuf {
        on_disk(&self.root, path)
    }

    /// Looks at the folder, and with `store` also puts its files in git.
    /// `also` are files to look at even if git ignores them.
    fn look(&self, store: bool, also: &BTreeSet<String>) -> Result<Seen> {
        let mut tries = 0;
        loop {
            match self.look_once(store, also) {
                // A file can go while Grace reads the others.
                Err(err) if tries < 2 && !err.is::<Stop>() => tries += 1,
                seen => return seen,
            }
        }
    }

    fn look_once(&self, store: bool, also: &BTreeSet<String>) -> Result<Seen> {
        let head = self.ask(&["rev-parse", "-q", "--verify", "HEAD^{commit}"])?;
        let (under_way, rebasing) = self.under_way();
        let branch = match rebasing {
            Some(branch) => Some(branch),
            None => self.ask(&["symbolic-ref", "-q", "HEAD"])?,
        };
        let mut seen = Seen {
            head,
            branch: branch.map(|name| name.trim_start_matches("refs/heads/").to_string()),
            under_way,
            conflicts: false,
            sparse: false,
            files: Entries::new(),
            index: Entries::new(),
            skipped: BTreeSet::new(),
            ignored: Vec::new(),
        };
        let mut skip = |path: &str, why| {
            let path = path.trim_end_matches('/').to_string();
            seen.skipped.insert(Skipped { path, why });
        };

        // Each path, and whether its file is a program when Windows can't say.
        let mut paths: BTreeSet<String> = also.clone();
        let mut out_of_folder = BTreeSet::new();
        for line in split(&self.git(&["ls-files", "-t", "-s", "-z"], b"")?) {
            // "H 100644 3b18e5… 0\tmenu.txt"
            let tab = line.iter().position(|byte| *byte == b'\t');
            let (about, path) = line.split_at(tab.context("git listed a file in a new way")?);
            let Ok(path) = std::str::from_utf8(&path[1..]) else {
                skip(&String::from_utf8_lossy(&path[1..]), Why::Name);
                continue;
            };
            let about = String::from_utf8_lossy(about);
            let parts: Vec<&str> = about.split(' ').collect();
            let [tag, mode, hash, stage] = parts[..] else {
                bail!("git listed a file in a new way");
            };
            if is_credentials(path) {
                skip(path, Why::Credentials);
                continue;
            }
            if stage != "0" {
                seen.conflicts = true;
            } else {
                let (mode, hash) = (mode.to_string(), hash.to_string());
                seen.index.insert(path.to_string(), Entry { mode, hash });
            }
            if mode == REPOSITORY {
                skip(path, Why::OtherRepository);
                continue;
            }
            if tag.eq_ignore_ascii_case("s") {
                out_of_folder.insert(path.to_string());
            }
            paths.insert(path.to_string());
        }
        for path in split(&self.git(&["ls-files", "-o", "--exclude-standard", "-z"], b"")?) {
            match std::str::from_utf8(path) {
                // A folder in this list is another repository.
                Ok(path) if path.ends_with('/') => skip(path, Why::OtherRepository),
                Ok(path) if path.starts_with(WORK) => {}
                Ok(path) => {
                    paths.insert(path.to_string());
                }
                Err(_) => skip(&String::from_utf8_lossy(path), Why::Name),
            }
        }
        let args = ["-o", "-i", "--exclude-standard", "--directory", "-z"];
        let ignored = self.git(&[&["ls-files"], &args[..]].concat(), b"")?;
        let ignored = split(&ignored).map(|path| String::from_utf8_lossy(path).into_owned());
        seen.ignored = ignored.collect();

        let mut folders = Folders::new(&self.root);
        let mut files = Vec::new();
        for path in paths {
            let found = match folders.all_real(&path) {
                true => fs::symlink_metadata(self.on_disk(&path)).ok(),
                false => None,
            };
            let Some(found) = found.filter(|found| !found.is_dir()) else {
                seen.sparse |= out_of_folder.contains(&path);
                continue;
            };
            if is_credentials(&path) {
                skip(&path, Why::Credentials);
            } else if found.is_symlink() {
                if cfg!(windows) {
                    skip(&path, Why::Link);
                    continue;
                }
                let hash = self.hash_link(&self.on_disk(&path), store)?;
                let mode = LINK.to_string();
                seen.files.insert(path, Entry { mode, hash });
            } else if !found.is_file() {
                // A pipe or a device, which has nothing to keep.
            } else if found.len() > MAX_FILE_BYTES {
                skip(&path, Why::TooBig);
            } else if let Err(err) = File::open(self.on_disk(&path)) {
                match err.kind() {
                    ErrorKind::NotFound => bail!("{path} went away"),
                    _ => skip(&path, Why::Unreadable),
                }
            } else {
                files.push((path, mode_of(&found)));
            }
        }
        let on_disk: Vec<PathBuf> = files.iter().map(|(path, _)| self.on_disk(path)).collect();
        let hashes = self.hash(&on_disk, store)?;
        for ((path, mode), hash) in files.into_iter().zip(hashes) {
            let mode = mode.to_string();
            seen.files.insert(path, Entry { mode, hash });
        }
        Ok(seen)
    }

    /// What isn't finished, and the branch that a rebase works on.
    fn under_way(&self) -> (Option<String>, Option<String>) {
        for folder in ["rebase-merge", "rebase-apply"] {
            let folder = self.git_dir.join(folder);
            if folder.is_dir() {
                let branch = fs::read_to_string(folder.join("head-name")).ok();
                let branch = branch.map(|name| name.trim().to_string());
                let branch = branch.filter(|name| name.starts_with("refs/heads/"));
                return (Some("rebase".into()), branch);
            }
        }
        let signs = [
            ("MERGE_HEAD", "merge"),
            ("CHERRY_PICK_HEAD", "cherry-pick"),
            ("REVERT_HEAD", "revert"),
            ("sequencer", "cherry-pick"),
        ];
        let found = signs
            .iter()
            .find(|(sign, _)| self.git_dir.join(sign).exists());
        (found.map(|(_, name)| name.to_string()), None)
    }

    /// The hash git gives each file, byte for byte.
    fn hash(&self, files: &[PathBuf], store: bool) -> Result<Vec<String>> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let mut input = Vec::new();
        for file in files {
            input.extend(path_line(file));
        }
        let mut args = vec!["hash-object", "--no-filters", "--stdin-paths"];
        args.extend(store.then_some("-w"));
        let output = self.git(&args, &input)?;
        let hashes: Vec<String> = String::from_utf8(output)?
            .lines()
            .map(String::from)
            .collect();
        if hashes.len() != files.len() {
            bail!("git read {} files of {}", hashes.len(), files.len());
        }
        Ok(hashes)
    }

    /// The same for where a link points.
    fn hash_link(&self, link: &Path, store: bool) -> Result<String> {
        self.hash_bytes(&link_target(link)?, store)
    }

    fn hash_bytes(&self, bytes: &[u8], store: bool) -> Result<String> {
        let mut args = vec!["hash-object", "--stdin"];
        args.extend(store.then_some("-w"));
        let output = self.git(&args, bytes)?;
        Ok(String::from_utf8(output)?.trim().to_string())
    }

    /// Writes the checkpoint of what [`Place::look`] stored.
    fn save(&self, seen: &Seen, reason: Reason, now_ms: i64) -> Result<Checkpoint> {
        let tree = self.tree(seen)?;
        let newest = self.kept()?.into_iter().next();
        let mut checkpoint = Checkpoint {
            id: String::new(),
            commit: String::new(),
            made_ms: now_ms,
            reason,
            head: seen.head.clone(),
            branch: seen.branch.clone(),
            under_way: seen.under_way.clone(),
            conflicts: seen.conflicts,
            sparse: seen.sparse,
            skipped: seen.skipped.iter().cloned().collect(),
            ignored: seen.ignored.len(),
        };
        if let Some(newest) = newest {
            let last = newest.checkpoint;
            let same = Checkpoint {
                id: last.id.clone(),
                commit: last.commit.clone(),
                made_ms: last.made_ms,
                reason: last.reason,
                ..checkpoint.clone()
            };
            // One from before going back goes after a while, and is no
            // replacement for the others.
            let lasting = ![last.reason, reason].contains(&Reason::BeforeRestore);
            if lasting && newest.tree == tree && same == last {
                return Ok(last);
            }
            // Two in the same millisecond, or a clock that was set back.
            checkpoint.made_ms = now_ms.max(last.made_ms + 1);
        }

        let message = format!(
            "Grace checkpoint\n\n{}\n",
            serde_json::to_string(&checkpoint)?
        );
        let mut args = vec!["commit-tree", &tree];
        if let Some(head) = &checkpoint.head {
            args.extend(["-p", head]);
        }
        let commit = String::from_utf8(self.git(&args, message.as_bytes())?)?;
        let commit = commit.trim();
        let id = format!("{}-{}", checkpoint.made_ms, &commit[..8]);
        // The empty text at the end: it mustn't be there yet.
        let name = format!("{REFS}{}/{id}", self.key);
        self.git(&["update-ref", &name, commit, ""], b"")?;
        checkpoint.commit = commit.to_string();
        checkpoint.id = id;
        Ok(checkpoint)
    }

    /// One git tree with the files, what's staged, and what's ignored.
    fn tree(&self, seen: &Seen) -> Result<String> {
        let ignored = self.hash_bytes(seen.ignored.join("\0").as_bytes(), true)?;
        let mut lines = format!("{FILE} {ignored}\tignored\0");
        for (part, entries) in [("files", &seen.files), ("index", &seen.index)] {
            for (path, entry) in entries {
                lines += &format!("{} {}\t{part}/{path}\0", entry.mode, entry.hash);
            }
        }
        let index = TempIndex::new(&self.git_dir)?;
        let run_with = |args: &[&str], input: &[u8]| {
            let mut git = self.command()?;
            git.env("GIT_INDEX_FILE", &index.0);
            let output = run(git, args, input)?;
            match output.status.success() {
                true => Ok(output.stdout),
                false => Err(failed(args[0], &output)),
            }
        };
        run_with(&["update-index", "-z", "--index-info"], lines.as_bytes())?;
        // In a partial clone, git hasn't downloaded all that's staged.
        let tree = run_with(&["write-tree", "--missing-ok"], b"")?;
        Ok(String::from_utf8(tree)?.trim().to_string())
    }

    /// This folder's checkpoints, newest first.
    fn kept(&self) -> Result<Vec<Kept>> {
        let mut all = self.all()?;
        all.retain(|one| one.key == self.key);
        Ok(all)
    }

    /// The checkpoints of every folder in the repository, newest first.
    fn all(&self) -> Result<Vec<Kept>> {
        let format = "--format=%(refname)%00%(objectname)%00%(tree)%00%(contents)%00";
        let output = self.git(&["for-each-ref", format, REFS], b"")?;
        let text = String::from_utf8_lossy(&output);
        let mut parts = text.split('\0');
        let mut all = Vec::new();
        while let (Some(name), Some(commit), Some(tree), Some(message)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            let name = name.trim_start().strip_prefix(REFS);
            let Some((key, id)) = name.and_then(|name| name.split_once('/')) else {
                continue;
            };
            let about = message.lines().find(|line| line.starts_with('{'));
            let about = about.and_then(|line| serde_json::from_str::<Checkpoint>(line).ok());
            let Some(mut checkpoint) = about else {
                continue;
            };
            checkpoint.id = id.to_string();
            checkpoint.commit = commit.to_string();
            let (key, tree) = (key.to_string(), tree.to_string());
            all.push(Kept {
                key,
                tree,
                checkpoint,
            });
        }
        all.sort_by_key(|one| std::cmp::Reverse(one.checkpoint.made_ms));
        Ok(all)
    }
}

/// What the folder that Grace works in while going back is called, in a
/// worktree that has no `.git` folder of its own.
const WORK: &str = ".grace-going-back";

/// Variables that point git at another repository. A git command that starts
/// an AI, or one of its hooks, sets them.
const ELSEWHERE: [&str; 10] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_PREFIX",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_DEFAULT_HASH",
];

/// Settings that keep git from running other programs, hooks among them, and
/// from downloading anything.
const QUIET: [&str; 4] = [
    "core.hooksPath=/dev/null",
    "core.fsmonitor=false",
    "core.longpaths=true",
    "protocol.allow=never",
];

/// Git in `folder`. It asks nothing, downloads nothing, and runs no program
/// that the repository's settings name.
fn quiet_git(folder: &Path) -> Result<Command> {
    let mut git = process::git(folder).ok_or(Stop::NotARepository)?;
    for name in ELSEWHERE {
        git.env_remove(name);
    }
    for setting in QUIET {
        git.args(["-c", setting]);
    }
    git.env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        // Checkpoints carry Grace's name, not the person's.
        .env("GIT_AUTHOR_NAME", "Grace")
        .env("GIT_AUTHOR_EMAIL", "grace@localhost")
        .env("GIT_COMMITTER_NAME", "Grace")
        .env("GIT_COMMITTER_EMAIL", "grace@localhost");
    Ok(git)
}

fn run(mut git: Command, args: &[&str], input: &[u8]) -> Result<Output> {
    let started = git
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut running = match started {
        Err(err) if err.kind() == ErrorKind::NotFound => bail!(Stop::NoGit),
        started => started.context("couldn't start git")?,
    };
    let mut stdin = running.stdin.take().context("git takes no input")?;
    std::thread::scope(|scope| {
        // From its own thread, or both would wait for each other. When git
        // stops reading, what it says at the end tells why.
        scope.spawn(move || stdin.write_all(input));
        running.wait_with_output().context("git didn't finish")
    })
}

fn failed(what: &str, output: &Output) -> anyhow::Error {
    let why = String::from_utf8_lossy(&output.stderr);
    anyhow!("git {what} failed: {}", why.trim())
}

/// An index of Grace's own, gone when she's done with it.
struct TempIndex(PathBuf);

impl TempIndex {
    fn new(git_dir: &Path) -> Result<TempIndex> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let folder = git_dir.join("grace");
        fs::create_dir_all(&folder)
            .with_context(|| format!("couldn't make {}", folder.display()))?;
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("index-{}-{count}", std::process::id());
        let index = TempIndex(folder.join(name));
        // Left by a Grace that was cut off and had the same number.
        let _ = fs::remove_file(&index.0);
        Ok(index)
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Which folders of the project are real ones. A link leads out of it.
struct Folders<'a> {
    root: &'a Path,
    known: BTreeMap<String, bool>,
}

impl Folders<'_> {
    fn new(root: &Path) -> Folders<'_> {
        Folders {
            root,
            known: BTreeMap::new(),
        }
    }

    /// Whether every folder above `path` is one.
    fn all_real(&mut self, path: &str) -> bool {
        let Some((folder, _)) = path.rsplit_once('/') else {
            return true;
        };
        if let Some(known) = self.known.get(folder) {
            return *known;
        }
        let found = fs::symlink_metadata(on_disk(self.root, folder));
        let real = found.is_ok_and(|found| found.is_dir()) && self.all_real(folder);
        self.known.insert(folder.to_string(), real);
        real
    }
}

/// `path` from git as the system has it. Windows' long paths take no `/`.
fn on_disk(root: &Path, path: &str) -> PathBuf {
    let mut full = root.to_path_buf();
    full.extend(path.split('/'));
    full
}

/// A Windows path without `\\?\`, with `/` between folders, as git reads it.
fn plain(path: &str) -> String {
    match path.strip_prefix(r"\\?\UNC\") {
        Some(share) => format!("//{}", share.replace('\\', "/")),
        None => paths::forward_slashes(path),
    }
}

/// A path as `git hash-object --stdin-paths` takes it: one to a line, in
/// quotes when it holds a line break itself.
fn path_line(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = plain(&path.to_string_lossy()).into_bytes();
    let mut line = Vec::with_capacity(bytes.len() + 1);
    if bytes.iter().any(|byte| matches!(byte, b'\n' | b'\r')) {
        line.push(b'"');
        for byte in bytes {
            match byte {
                b'\n' => line.extend(br"\n"),
                b'\r' => line.extend(br"\r"),
                b'"' | b'\\' => line.extend([b'\\', byte]),
                _ => line.push(byte),
            }
        }
        line.push(b'"');
    } else {
        line.extend(bytes);
    }
    line.push(b'\n');
    line
}

fn link_target(link: &Path) -> Result<Vec<u8>> {
    let target = fs::read_link(link)?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Ok(target.into_os_string().into_vec())
    }
    #[cfg(not(unix))]
    Ok(target.to_string_lossy().into_owned().into_bytes())
}

/// Windows doesn't know programs by their mode.
#[cfg(unix)]
fn mode_of(found: &fs::Metadata) -> &'static str {
    use std::os::unix::fs::PermissionsExt;
    match found.permissions().mode() & 0o100 {
        0 => FILE,
        _ => PROGRAM,
    }
}

#[cfg(not(unix))]
fn mode_of(_found: &fs::Metadata) -> &'static str {
    FILE
}

/// The parts of what git prints with `-z`.
fn split(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
}

/// Files that hold logins or keys, besides those in
/// [`paths::is_credential_file`].
const LOGINS: [&str; 13] = [
    ".npmrc",
    ".netrc",
    "_netrc",
    ".pypirc",
    ".pgpass",
    ".envrc",
    ".git-credentials",
    ".htpasswd",
    "credentials",
    "id_rsa",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
];
const KEYS: [&str; 7] = ["pem", "key", "p12", "pfx", "jks", "keystore", "ppk"];
const SECRET_FOLDERS: [&str; 3] = [".ssh", ".aws", ".gnupg"];

/// Whether `path` can hold passwords or keys, by the name of the file or of a
/// folder it's in.
fn is_credentials(path: &str) -> bool {
    let path = path.trim_end_matches('/').to_ascii_lowercase();
    let (folders, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let extension = name.rsplit_once('.').map(|(_, extension)| extension);
    paths::is_credential_file(Path::new(name))
        || LOGINS.contains(&name)
        || extension.is_some_and(|extension| KEYS.contains(&extension))
        || folders.split('/').any(|folder| {
            SECRET_FOLDERS.contains(&folder) || paths::is_credential_file(Path::new(folder))
        })
}
