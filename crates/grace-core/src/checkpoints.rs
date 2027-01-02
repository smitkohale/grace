//! Safe stop's checkpoints (spec §8.8): how a project's folder was, kept in
//! git so that the person can go back to it.
//!
//! A checkpoint is a commit that no branch leads to. It holds the files as
//! they are on disk, what was staged, and the names of what git ignores.
//! Making one changes nothing of the person's: not their branch, what they
//! staged, their stash or their files. Git's filters stay off, so every byte
//! comes back as it was and no program named in a repository's settings runs.

mod known;

use crate::checks::COMMAND_TOOLS;
use crate::fingerprint::{fnv1a64, sha256};
use crate::keep::{self, Keep};
use crate::resume::{self, Card};
use crate::{files, paths, process, timefmt};
use anyhow::{Context as _, Result, anyhow, bail};
use known::{Known, Listing, Stamp};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;
use std::fs::{self, File, TryLockError};
use std::io::{BufRead as _, BufReader, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// Where Grace's refs are. She never touches any other.
const REFS: &str = "refs/grace/checkpoints/";
/// For each folder, the commit with the files that its list of known files
/// names. It keeps them in git for as long as Grace relies on the list.
const KNOWN: &str = "refs/grace/known/";
/// How many checkpoints each folder keeps, whatever their age.
pub const KEEP: usize = 50;
/// How long the others stay at least. A busy AI makes [`KEEP`] in an hour,
/// and the first of them may be the only one with the person's work.
pub const KEEP_DAYS: i64 = 7;
/// How long the ones from before going back stay. They aren't counted, since
/// they can hold the only copy of someone's work.
pub const KEEP_UNDO_DAYS: i64 = 30;
/// Bigger files aren't kept, so that checkpoints don't fill the disk.
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
/// More new files than this go into git as one pack. Git's usual way, a file
/// for each, takes a minute for 20,000 of them on Windows.
const FEW: usize = 100;
/// Bigger files go in one by one, so that a pack is soon finished when Grace
/// is told to stop.
const BIG: u64 = 1024 * 1024;
/// With more files than this on Windows, Grace asks for a folder at a time
/// before a command. That's quick, but doesn't show what a program wrote to a
/// file that it still has open.
const MANY: usize = 2000;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// The modes git has for a file, a program, a link and another repository.
const FILE: &str = "100644";
#[cfg(unix)]
const PROGRAM: &str = "100755";
const LINK: &str = "120000";
const REPOSITORY: &str = "160000";

/// Why Grace stopped, when it's something the person can do something about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "about", rename_all = "snake_case")]
pub enum Stop {
    NoGit,
    NotARepository,
    /// There's no such checkpoint of this folder any more.
    Gone,
    /// The checkpoint is of another branch; `None` is for no branch.
    OtherBranch {
        then: Option<String>,
        now: Option<String>,
    },
    /// "merge", "rebase", "cherry-pick" or "revert".
    UnderWay(String),
    Conflicts,
    Sparse,
    /// Something Grace doesn't keep is where this file goes.
    InTheWay(String),
    /// The folder isn't what the preview showed any more.
    Changed,
    NeedsYes,
    /// Grace is going back in this folder already.
    Busy,
    /// A step failed, and everything is as it was. `undo` is the commit of
    /// the checkpoint from just before.
    PutBack {
        undo: String,
        why: String,
    },
    /// A step failed, and so did putting everything back. What Grace moved
    /// is in the folder `kept`, and all of it in the checkpoint `undo`.
    Halfway {
        undo: String,
        kept: PathBuf,
        why: String,
    },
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
            Stop::Gone => write!(f, "This checkpoint isn't there any more."),
            Stop::OtherBranch { then, now } => {
                let name = |branch: &Option<String>| match branch {
                    Some(branch) => format!("on the branch {branch}"),
                    None => "on no branch".into(),
                };
                write!(
                    f,
                    "The checkpoint was made {}, and you're {} now. Switch back first, so that the two don't get mixed up.",
                    name(then),
                    name(now)
                )
            }
            Stop::UnderWay(what) => write!(
                f,
                "A {what} isn't finished in this folder. Finish or cancel it first, then go back."
            ),
            Stop::Conflicts => write!(
                f,
                "Some files have conflicts that aren't solved. Solve them first, then go back."
            ),
            Stop::Sparse => write!(
                f,
                "Git keeps some of this project's files out of the folder (a sparse checkout), and Grace can't go back in one yet."
            ),
            Stop::InTheWay(path) => write!(
                f,
                "Something that isn't in Grace's checkpoints is where {path} has to go. Move it away first. Nothing was changed."
            ),
            Stop::Changed => write!(
                f,
                "The folder changed since you looked, so Grace changed nothing. Look again at what would change."
            ),
            Stop::NeedsYes => write!(
                f,
                "Going back changes your files, so Grace needs your yes first. Nothing was changed."
            ),
            Stop::Busy => write!(
                f,
                "Grace is going back in this folder right now. Try again in a moment. Nothing was changed."
            ),
            Stop::PutBack { why, .. } => write!(
                f,
                "Grace couldn't go back, so she put everything back as it was. {why}"
            ),
            Stop::Halfway { undo, kept, why } => write!(
                f,
                "Grace couldn't go back, and some files are still missing or changed. Nothing is lost: everything from before is in the checkpoint {undo}, and the files she moved are in {}. {why}",
                kept.display()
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
    /// Its name isn't Unicode, or is one that git refuses to keep, such as
    /// `git~1`, which is `.git` on some disks.
    Name,
    /// A link, on Windows, where making one again takes special rights.
    Link,
    /// Git ignored it when the checkpoint was made, so it isn't in there.
    Ignored,
    /// The person's rules, in Grace's own folder, or the AI's local settings.
    Graces,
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
/// that one is returned. While Grace goes back, half of the files are
/// somewhere else, so she makes none.
///
/// Before a command, someone waits. Only then are files that look as they did
/// the last time not read again.
pub fn make(folder: &Path, reason: Reason, now_ms: i64) -> Result<Checkpoint> {
    let place = Place::open(folder)?;
    let known = match reason {
        Reason::RiskyCommand => place.known(),
        _ => None,
    };
    let (seen, looked) = place.look_to_keep(known.as_ref())?;
    let tree = place.tree(&seen, &looked)?;
    let made = place.save(&seen, &tree, reason, now_ms)?;
    // Without the list, the next one only takes longer.
    let _ = place.remember(&seen, &looked, known.as_ref(), &made.commit, &tree);
    Ok(made)
}

/// Gets to know `folder`'s files without making a checkpoint, so that the next
/// one before a command is quick. For after one that took too long.
pub fn learn(folder: &Path) -> Result<()> {
    let place = Place::open(folder)?;
    let known = place.known();
    let (seen, looked) = place.look_to_keep(known.as_ref())?;
    let tree = place.tree(&seen, &looked)?;
    let commit = place.git(&["commit-tree", &tree], b"The files Grace knows\n")?;
    let commit = String::from_utf8(commit)?;
    place.remember(&seen, &looked, known.as_ref(), commit.trim(), &tree)
}

/// The folder's checkpoints, newest first.
pub fn list(folder: &Path) -> Result<Vec<Checkpoint>> {
    let kept = Place::open(folder)?.kept()?;
    Ok(kept.into_iter().map(|one| one.checkpoint).collect())
}

/// Removes old checkpoints, of every folder in the repository: after
/// [`KEEP_DAYS`], all but the newest [`KEEP`] of each, and those from before
/// going back after [`KEEP_UNDO_DAYS`]. Returns how many.
pub fn prune(folder: &Path, now_ms: i64) -> Result<usize> {
    let place = Place::open(folder)?;
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut commands = Vec::new();
    let mut removed = 0;
    let all = place.all()?;
    // One that can't be read helps nobody, and can make the person's own
    // `git gc` fail. It stays for a while, in case it's only out of reach.
    let readable: BTreeSet<String> = all
        .iter()
        .map(|one| format!("{}/{}", one.key, one.checkpoint.id))
        .collect();
    for (name, commit) in place.refs()? {
        let made = name.rsplit('/').next().and_then(|id| id.split_once('-'));
        let made = made.and_then(|(made, _)| made.parse::<i64>().ok());
        if !readable.contains(&name) && made.is_some_and(|made| made < now_ms - KEEP_DAYS * DAY_MS)
        {
            write!(commands, "delete {REFS}{name}\0{commit}\0")?;
            removed += 1;
        }
    }
    for one in all {
        let older_than = |days: i64| one.checkpoint.made_ms < now_ms - days * DAY_MS;
        let too_old = if one.checkpoint.reason == Reason::BeforeRestore {
            older_than(KEEP_UNDO_DAYS)
        } else {
            let count = counts.entry(one.key.clone()).or_default();
            *count += 1;
            *count > KEEP && older_than(KEEP_DAYS)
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
    place.forget_damaged()?;
    TempIndex::clean_up(&place.git_dir);
    Ok(removed)
}

/// What going back to a checkpoint does to a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    Changes,
    Appears,
    Goes,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileChange {
    /// From the project's folder, with `/` between folders.
    pub path: String,
    pub what: What,
}

/// What going back to a checkpoint would do. Nothing else changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Preview {
    pub checkpoint: Checkpoint,
    pub files: Vec<FileChange>,
    /// The files where what's staged would change.
    pub staged: Vec<String>,
    /// What's staged stays as it is, since the checkpoint was made during a
    /// merge or a rebase.
    pub files_only: bool,
    /// What Grace doesn't touch, and why.
    pub left_alone: Vec<Skipped>,
    /// The person isn't on the commit from then any more. Going back leaves
    /// them on the one they're on.
    pub head_moved: bool,
    /// The commits made since. They stay.
    pub commits_since: u64,
    /// Stands for the folder as it was for this preview. [`restore`] wants
    /// it back.
    pub seen: String,
}

impl Preview {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.staged.is_empty()
    }
}

/// What going back did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Restored {
    /// Going back to this one undoes it. `None` when nothing had to change.
    pub undo: Option<Checkpoint>,
    /// What changed: exactly what the preview showed.
    pub did: Preview,
    /// The folder with the files from before, when `undo` doesn't have all of
    /// them just so. A program may have gone on writing to one.
    pub kept: Option<PathBuf>,
}

/// What going back to the checkpoint `id` would change. Changes nothing.
pub fn preview(folder: &Path, id: &str) -> Result<Preview> {
    let place = Place::open(folder)?;
    let target = place.target(id)?;
    let (now, _) = place.look(false, None, &target.paths())?;
    place.compare(&target, &now)
}

/// Goes back to the checkpoint `id`, when the folder still is what the
/// preview with this `seen` showed and the person said `yes` to it. First
/// makes a checkpoint to undo it with.
pub fn restore(folder: &Path, id: &str, seen: &str, yes: bool, now_ms: i64) -> Result<Restored> {
    let mut place = Place::open(folder)?;
    place.durable = true;
    let target = place.target(id)?;
    let (now, looked) = place.look(true, None, &target.paths())?;
    let did = place.compare(&target, &now)?;
    if did.seen != seen {
        bail!(Stop::Changed);
    }
    if did.is_empty() {
        return Ok(Restored {
            undo: None,
            did,
            kept: None,
        });
    }
    if !yes {
        bail!(Stop::NeedsYes);
    }
    let mut work = Work::start(&place, now_ms)?;
    let tree = place.tree(&now, &looked);
    let undo = match tree.and_then(|tree| place.save(&now, &tree, Reason::BeforeRestore, now_ms)) {
        Ok(undo) => undo,
        Err(err) => {
            work.finish(now_ms);
            return Err(err);
        }
    };
    work.undo.clone_from(&undo.id);
    let mut moves = Moves::default();
    let went = place.go(&target, &now, &did, &work, &mut moves);
    let Err(err) = went else {
        let safe = place.undo_has(&undo.id, &now, &work, &moves);
        let kept = match safe {
            true => {
                place.reach_the_disk(&target, &now, &moves);
                work.finish(now_ms);
                None
            }
            false => Some(work.set_aside(now_ms)),
        };
        let undo = Some(undo);
        return Ok(Restored { undo, did, kept });
    };
    let why = format!("{err:#}");
    let undo = undo.commit;
    match place.put_back(&target, &work, &moves) {
        Ok(()) => {
            work.finish(now_ms);
            match err.downcast::<Stop>() {
                Ok(stop) => bail!(stop),
                Err(_) => bail!(Stop::PutBack { undo, why }),
            }
        }
        Err(also) => {
            let why = format!("{why} {also:#}");
            let kept = work.set_aside(now_ms);
            bail!(Stop::Halfway { undo, kept, why })
        }
    }
}

/// Files that Grace moved away while going back, and that are still there:
/// she was cut off, such as by a power cut, or couldn't finish.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CutOff {
    /// The folder that they're in.
    pub kept: PathBuf,
    /// Going back to this checkpoint brings them back.
    pub undo: Option<String>,
}

/// What is left of going back in `folder`, oldest first.
pub fn cut_off(folder: &Path) -> Result<Vec<CutOff>> {
    let place = Place::open(folder)?;
    let work = Work::path(&place);
    let (Some(parent), Some(name)) = (work.parent(), work.file_name()) else {
        return Ok(Vec::new());
    };
    let name = name.to_string_lossy();
    let mut left = Vec::new();
    let entries = match fs::read_dir(parent) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(left),
        entries => entries?,
    };
    for entry in entries {
        let kept = entry?.path();
        let other = kept.file_name().unwrap_or_default().to_string_lossy();
        let aside = other.starts_with(&format!("{name}-"));
        let cut_off = aside || (other == name && !Work::in_use(&place));
        if cut_off && Work::matters(&kept) {
            let undo = fs::read_to_string(kept.join("undo")).ok();
            left.push(CutOff { kept, undo });
        }
    }
    left.sort_by(|a, b| a.kept.cmp(&b.kept));
    Ok(left)
}

/// Removes what is left of going back, when the person is done with it. What
/// no checkpoint can give back stays, and is returned.
pub fn settle(folder: &Path) -> Result<Vec<CutOff>> {
    let left = cut_off(folder)?;
    if left.is_empty() {
        return Ok(left);
    }
    let place = Place::open(folder)?;
    let mut known = BTreeSet::new();
    for one in place.kept()? {
        let files = place.target(&one.checkpoint.id)?.files;
        known.extend(files.into_values().map(|entry| entry.hash));
    }
    let mut stay = Vec::new();
    for one in left {
        let mut files = Vec::new();
        for part in ["before", "after"] {
            for entry in fs::read_dir(one.kept.join(part)).into_iter().flatten() {
                files.push(entry?.path());
            }
        }
        let hashes = place.hash_all(&files)?;
        let all_known = hashes.iter().all(|hash| known.contains(hash));
        let pairs = files.into_iter().zip(hashes).collect();
        if !all_known || !place.git_has(pairs) || fs::remove_dir_all(&one.kept).is_err() {
            stay.push(one);
        }
    }
    Ok(stay)
}

/// What an AI is about to do.
#[derive(Debug, Clone, Copy)]
pub enum Moment<'a> {
    /// A session starts. `source` is what the AI's hook calls it: `startup`,
    /// `resume`, `clear`, `fork` or `compact`.
    SessionStart { source: &'a str },
    /// A tool runs, such as `Bash`, with what it was given.
    ToolCall { tool: &'a str, input: &'a Value },
}

/// Commands that can take away or replace files, wherever they are in the
/// line. Better one checkpoint too many: when nothing changed, it's free.
static RISKY: LazyLock<[Regex; 4]> = LazyLock::new(|| {
    [
        // The command itself, also by its path, in quotes or after a pipe.
        r#"(?im)(?:^|[\s;&|(`'"{/\\])(?:rm|rmdir|unlink|shred|mv|truncate|dd|cp|ln|tee|tar|unzip|rsync|del|erase|rd|ri|mi|ren|rni|copy|cpi|xcopy|robocopy|remove-item|move-item|copy-item|rename-item|clear-content|set-content|out-file|tee-object|expand-archive)(?:\.exe)?(?:[\s;)'"]|$)"#,
        r"(?im)\bgit(?:\.exe)?\b[^;&|\n]*\s(?:checkout|switch|restore|reset|clean|stash|rebase|merge|pull|cherry-pick|revert|am|apply|filter-branch|filter-repo|read-tree|worktree\s+remove)\b",
        // Edits in place.
        r"(?m)\b(?:sed|perl)\b[^;&|\n]*\s(?:-[a-zA-Z]*i|--in-place)",
        // `find … -delete`.
        r"(?m)\s--?delete\b",
    ]
    .map(|pattern| Regex::new(pattern).unwrap())
});

/// Where `>` sends what a command prints, which replaces that file. Not `>>`,
/// which adds to it, nor `=>` and `->`, which are code.
static REPLACES: LazyLock<Regex> = LazyLock::new(|| {
    let pattern = r#"(?m)(?:^|[^-=<>])(?:&|[0-9])?>\|?[ \t]*("[^"\n]*"|'[^'\n]*'|[^\s;&|()<>"']+)"#;
    Regex::new(pattern).unwrap()
});
const NOWHERE: [&str; 5] = ["/dev/null", "/dev/stdout", "/dev/stderr", "$null", "nul"];

fn is_risky(command: &str) -> bool {
    let to_a_file = |found: regex::Captures| {
        let file = found[1].trim_matches(['"', '\'']).to_lowercase();
        !NOWHERE.contains(&file.as_str())
    };
    RISKY.iter().any(|pattern| pattern.is_match(command))
        || REPLACES.captures_iter(command).any(to_a_file)
}

/// Whether now is the time for a checkpoint, and why: when a session starts,
/// and before a command that can lose work. After a compaction the same work
/// goes on, so that isn't a start.
pub fn due(moment: &Moment) -> Option<Reason> {
    match moment {
        Moment::SessionStart { source: "compact" } => None,
        Moment::SessionStart { .. } => Some(Reason::SessionStart),
        Moment::ToolCall { tool, input } => {
            let command = input["command"].as_str()?;
            let risky = COMMAND_TOOLS.contains(tool) && is_risky(command);
            risky.then_some(Reason::RiskyCommand)
        }
    }
}

/// What the AI reads after going back (spec §8.8): what happened, the
/// project's rules and decisions, and where the person left off, from `card`.
pub fn brief(folder: &Path, did: &Preview, card: Option<&Card>, written_ms: i64) -> Result<String> {
    let made = timefmt::format_rfc3339_ms(did.checkpoint.made_ms);
    let (day, time) = (&made[..10], &made[11..16]);
    let mut text = match did.checkpoint.reason {
        Reason::BeforeRestore => format!(
            "The person took back going back with Grace's Safe stop: this project's files are as they were on {day} {time} UTC, just before it. Read a file again before you rely on what you remember of it."
        ),
        _ => format!(
            "The person used Grace's Safe stop: the last try was stopped, and this project's files are back at the checkpoint from {day} {time} UTC. Read a file again before you rely on what you remember of it. Don't repeat what went wrong. If you get stuck, or can only go on by breaking a rule, say so and stop."
        ),
    };
    match did.commits_since {
        0 => {}
        1 => {
            text +=
                " 1 commit made since is still there, so git shows the difference as uncommitted."
        }
        some => {
            text += &format!(
                " {some} commits made since are still there, so git shows the difference as uncommitted."
            );
        }
    }
    if let Some(keep) = Keep::load(folder)? {
        let (rules, decisions) = (keep.rules()?, keep.decisions()?);
        if !rules.is_empty() || !decisions.is_empty() {
            text += &format!("\n\n{}", keep::render_block(&rules, &decisions));
        }
    }
    if let Some(card) = card {
        // They're as they were at the checkpoint now.
        let mut card = card.clone();
        card.files_changed.total = 0;
        card.files_changed.recent.clear();
        card.uncommitted = None;
        text += &format!("\n\n{}", resume::brief(&card, written_ms));
    }
    Ok(text)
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

/// What else there is to say about one look at the folder.
struct Looked {
    /// When it began, by the clock of the disk with the repository.
    at_ns: i64,
    /// How the files looked from outside, just before they were read.
    stamps: BTreeMap<String, Stamp>,
    /// Whether every file was known already, so that none was read.
    read_none: bool,
    /// The hashes of what git was given and said that it stored.
    stored: HashSet<String>,
    /// Stands for all that goes into the checkpoint's tree.
    holds: String,
    /// That tree, when the last one was the same.
    tree: Option<String>,
    /// An index that's ready for it, when git took everything.
    index: Option<TempIndex>,
}

/// A checkpoint to go back to.
struct Target {
    checkpoint: Checkpoint,
    files: Entries,
    index: Entries,
    ignored: Vec<String>,
}

impl Target {
    fn paths(&self) -> BTreeSet<String> {
        self.files.keys().cloned().collect()
    }

    /// What was staged during a merge means nothing after it.
    fn files_only(&self) -> bool {
        self.checkpoint.under_way.is_some() || self.checkpoint.conflicts
    }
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
    /// The disk tells `a.txt` from `A.txt`, whatever git's settings say. They
    /// come along when a repository is copied from Windows or a Mac.
    tells_capitals: bool,
    /// What git stores has to be on the disk before it goes on. For the
    /// checkpoint that can hold the only copy of something.
    durable: bool,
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
            tells_capitals: fs::symlink_metadata(git_dir.join("head")).is_err(),
            durable: false,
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
        let mut git = quiet_git(&self.root_for_git())?;
        if self.tells_capitals {
            git.args(["-c", "core.ignorecase=false"]);
        }
        if self.durable {
            git.args(["-c", "core.fsync=loose-object,pack,pack-metadata,reference"]);
        }
        Ok(git)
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

    /// The files that the last look knew, if git still has them for sure.
    fn known(&self) -> Option<Known> {
        let known = Known::from_bytes(&fs::read(self.known_path()).ok()?)?;
        let name = format!("{KNOWN}{}", self.key);
        let held = self.ask(&["rev-parse", "-q", "--verify", &name]).ok()??;
        (held == known.commit).then_some(known)
    }

    fn known_path(&self) -> PathBuf {
        self.git_dir
            .join("grace")
            .join(format!("known-{}", self.key))
    }

    /// Writes down what this look knew, when it learned anything. `commit`
    /// holds the files that it saw.
    fn remember(
        &self,
        seen: &Seen,
        looked: &Looked,
        before: Option<&Known>,
        commit: &str,
        tree: &str,
    ) -> Result<()> {
        let same = before.is_some_and(|before| before.commit == commit);
        if same && looked.read_none {
            return Ok(());
        }
        let files = looked.stamps.iter().filter_map(|(path, stamp)| {
            let entry = seen.files.get(path)?;
            Some((path.as_str(), *stamp, entry.hash.as_str()))
        });
        let mut known = Known::new(looked.at_ns, commit, files);
        known.tree = tree.to_string();
        known.holds.clone_from(&looked.holds);
        // Git first: a list with another commit than git's isn't used.
        if !same {
            self.git(
                &["update-ref", &format!("{KNOWN}{}", self.key), commit],
                b"",
            )?;
        }
        Ok(files::save(&self.known_path(), &known.to_bytes())?)
    }

    /// Lets go of a list's commit that can't be read. It helps nobody, and can
    /// make the person's own `git gc` fail.
    fn forget_damaged(&self) -> Result<()> {
        let args = ["for-each-ref", "--format=%(objectname) %(refname)", KNOWN];
        let output = String::from_utf8(self.git(&args, b"")?)?;
        let held: Vec<(&str, &str)> = output
            .lines()
            .filter_map(|line| line.split_once(' '))
            .collect();
        if held.is_empty() {
            return Ok(());
        }
        let there = self.has("commit", held.iter().map(|(commit, _)| *commit))?;
        for ((commit, name), there) in held.iter().zip(there) {
            if !there {
                self.git(&["update-ref", "-d", name, commit], b"")?;
            }
        }
        Ok(())
    }

    /// Now, as the disk with the repository counts it: the time of a file that
    /// was just written there.
    fn disk_time(&self) -> Result<i64> {
        let file = TempIndex::new(&self.git_dir)?;
        fs::write(&file.0, "now")?;
        let written = fs::metadata(&file.0)?.modified()?;
        known::ns(written).context("the clock is before 1970")
    }

    /// Looks at the folder for a checkpoint, and puts what's new in git.
    fn look_to_keep(&self, known: Option<&Known>) -> Result<(Seen, Looked)> {
        let (mut seen, mut looked) = self.look(true, known, &BTreeSet::new())?;
        if Work::in_use(self) {
            bail!(Stop::Busy);
        }
        if self.name_missing(&mut seen, &looked.stored)? {
            (looked.tree, looked.index) = (None, None);
            looked.holds.clear();
        }
        Ok((seen, looked))
    }

    /// Looks at the folder, and with `store` also puts its files in git.
    /// A file that looks as it does in `known` isn't read. `also` are files to
    /// look at even if git ignores them.
    fn look(
        &self,
        store: bool,
        known: Option<&Known>,
        also: &BTreeSet<String>,
    ) -> Result<(Seen, Looked)> {
        let mut tries = 0;
        loop {
            match self.look_once(store, known, also) {
                // A file can go while Grace reads the others.
                Err(err) if tries < 2 && !err.is::<Stop>() => tries += 1,
                seen => return seen,
            }
        }
    }

    fn look_once(
        &self,
        store: bool,
        known: Option<&Known>,
        also: &BTreeSet<String>,
    ) -> Result<(Seen, Looked)> {
        // Before anything else, so that whatever changes from here on is newer.
        let mut looked = Looked {
            at_ns: self.disk_time()?,
            stamps: BTreeMap::new(),
            read_none: true,
            stored: HashSet::new(),
            holds: String::new(),
            tree: None,
            index: None,
        };
        // After the clock went back, a new change can look like an old one.
        let known = known.filter(|known| known.looked_ns <= looked.at_ns);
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

        let mut paths = BTreeSet::new();
        let mut out_of_folder = BTreeSet::new();
        for line in split(&self.git(&["ls-files", "-t", "-s", "-z"], b"")?) {
            let Some(listed) = Listed::read(line)? else {
                let path = line.splitn(2, |byte| *byte == b'\t').last();
                skip(&String::from_utf8_lossy(path.unwrap_or(line)), Why::Name);
                continue;
            };
            if paths::holds_a_login(&listed.path) {
                skip(&listed.path, Why::Credentials);
                continue;
            }
            if listed.entry.mode == REPOSITORY {
                skip(&listed.path, Why::OtherRepository);
            } else {
                paths.insert(listed.path.clone());
            }
            if listed.out_of_folder {
                out_of_folder.insert(listed.path.clone());
            }
            if listed.conflict {
                seen.conflicts = true;
            } else {
                seen.index.insert(listed.path, listed.entry);
            }
        }
        let args = ["ls-files", "-o", "--exclude-standard", "-z"];
        let untracked = run(self.command()?, &args, b"")?;
        if !untracked.status.success() {
            return Err(failed(args[0], &untracked));
        }
        // Git leaves out a folder that it can't read, and only warns.
        for line in String::from_utf8_lossy(&untracked.stderr).lines() {
            let folder = line.split_once("could not open directory '");
            let folder = folder.and_then(|(_, rest)| rest.rsplit_once("':"));
            let folder = folder.and_then(|(path, _)| path.strip_prefix(&*self.prefix));
            if let Some(folder) = folder {
                skip(folder, Why::Unreadable);
            }
        }
        for path in split(&untracked.stdout) {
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

        let more = match self.tells_capitals {
            true => also.clone(),
            false => without_other_names(also, &paths),
        };
        paths.extend(more);

        let mut folders = Folders::new(&self.root);
        let mut files = Vec::new();
        let many = cfg!(windows) && known.is_some() && paths.len() > MANY;
        let mut listing = many.then(Listing::default);
        for path in paths {
            let found = match &mut listing {
                Some(listing) => listing.find(&self.on_disk(&path)),
                None => fs::symlink_metadata(self.on_disk(&path)),
            };
            // A folder that shows its names, but lets nobody in.
            if found.as_ref().is_err_and(|err| !is_absent(err)) {
                skip(&path, Why::Unreadable);
                continue;
            }
            let found = found.ok().filter(|_| folders.all_real(&path));
            let Some(found) = found.filter(|found| !found.is_dir()) else {
                seen.sparse |= out_of_folder.contains(&path);
                continue;
            };
            if paths::holds_a_login(&path) {
                skip(&path, Why::Credentials);
            } else if found.is_symlink() {
                if cfg!(windows) {
                    skip(&path, Why::Link);
                    continue;
                }
                let hash = self.hash_link(&self.on_disk(&path), store)?;
                looked.stored.insert(hash.clone());
                let mode = LINK.to_string();
                seen.files.insert(path, Entry { mode, hash });
            } else if !found.is_file() {
                // A pipe or a device, which has nothing to keep.
            } else if found.len() > MAX_FILE_BYTES {
                skip(&path, Why::TooBig);
            } else if let Some((stamp, hash)) = Stamp::of(&found)
                .and_then(|stamp| Some((stamp, known?.hash(&path, &stamp)?.to_string())))
            {
                let mode = mode_of(&found).to_string();
                looked.stamps.insert(path.clone(), stamp);
                seen.files.insert(path, Entry { mode, hash });
            } else if let Err(err) = File::open(self.on_disk(&path)) {
                match err.kind() {
                    ErrorKind::NotFound => bail!("{path} went away"),
                    _ => skip(&path, Why::Unreadable),
                }
            } else {
                if let Some(stamp) = Stamp::of(&found) {
                    looked.stamps.insert(path.clone(), stamp);
                }
                files.push((path, mode_of(&found), found.len()));
            }
        }
        looked.read_none = files.is_empty();
        let on_disk: Vec<PathBuf> = files.iter().map(|file| self.on_disk(&file.0)).collect();
        let hashes = match store {
            true => {
                let is_big = |n: usize| files[n].2 > BIG;
                self.store(&on_disk, is_big, &mut looked.stored)?
            }
            false => self.hash(&on_disk, false)?,
        };
        for ((path, mode, _), hash) in files.into_iter().zip(hashes) {
            let mode = mode.to_string();
            seen.files.insert(path, Entry { mode, hash });
        }
        let ignored = seen.ignored.join("\0");
        let holds = [ignored.as_bytes(), b"\0\0", &tree_lines(&seen)].concat();
        looked.holds = sha256(&holds);
        let same = known.filter(|known| known.holds == looked.holds);
        looked.tree = same.map(|known| known.tree.clone());
        if looked.tree.is_none() {
            looked.index = self.name_refused(&mut seen, store)?;
            // Next time, what git refuses has to be named again.
            if looked.index.is_none() {
                looked.holds.clear();
            }
        }
        Ok((seen, looked))
    }

    /// Takes out what git doesn't take into a tree. It only warns about that,
    /// so the file would be missing from the checkpoint without a word. When
    /// git took all of it, the index is good for the tree, if it was to `store`.
    fn name_refused(&self, seen: &mut Seen, store: bool) -> Result<Option<TempIndex>> {
        let index = self.index(seen, store)?;
        let args = ["ls-files", "-z", "--full-name", "--", ":/"];
        let taken = self.git_with(&index, &args, b"")?;
        let taken: BTreeSet<&[u8]> = split(&taken).collect();
        if taken.len() == seen.files.len() + seen.index.len() + usize::from(store) {
            return Ok(store.then_some(index));
        }
        let mut refused = BTreeSet::new();
        for (part, entries) in [("files", &mut seen.files), ("index", &mut seen.index)] {
            entries.retain(|path, _| {
                let is_in = taken.contains(format!("{part}/{path}").as_bytes());
                if !is_in {
                    refused.insert(path.clone());
                }
                is_in
            });
        }
        // Left alone as a whole, also when git took one of the two.
        for path in refused {
            seen.files.remove(&path);
            seen.index.remove(&path);
            let why = Why::Name;
            seen.skipped.insert(Skipped { path, why });
        }
        Ok(None)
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

    /// Puts files in git, byte for byte, and gives their hashes. `stored` gets
    /// those of the ones that git didn't have before.
    fn store(
        &self,
        files: &[PathBuf],
        is_big: impl Fn(usize) -> bool,
        stored: &mut HashSet<String>,
    ) -> Result<Vec<String>> {
        if files.len() <= FEW {
            let hashes = self.hash(files, true)?;
            stored.extend(hashes.iter().cloned());
            return Ok(hashes);
        }
        // Telling git to store what it has takes longer than asking first.
        let mut hashes = self.hash(files, false)?;
        let there = self.has("blob", hashes.iter().map(String::as_str))?;
        let new = (0..files.len()).filter(|n| !there[*n]);
        let (mut single, mut small): (Vec<usize>, Vec<usize>) = new.partition(|n| is_big(*n));
        if small.len() <= FEW {
            single.append(&mut small);
        }
        let on_disk =
            |which: &[usize]| -> Vec<PathBuf> { which.iter().map(|n| files[*n].clone()).collect() };
        let mut now = match small.is_empty() {
            true => Vec::new(),
            false => self.pack(&on_disk(&small))?,
        };
        now.extend(self.hash(&on_disk(&single), true)?);
        // A file can have changed since. What git stored is what counts.
        for (n, hash) in small.into_iter().chain(single).zip(now) {
            stored.insert(hash.clone());
            hashes[n] = hash;
        }
        Ok(hashes)
    }

    /// Puts files in git as one pack. When Grace is told to stop, git still
    /// finishes the pack with the files it has, and next time they're there.
    fn pack(&self, files: &[PathBuf]) -> Result<Vec<String>> {
        let mut git = self.command()?;
        // One pack always, and as little work on it as on single files.
        git.args(["-c", "fastimport.unpackLimit=1"])
            .args(["-c", "pack.compression=1"]);
        let work = CUT_SHORT.with_borrow(Clone::clone);
        let feed = |git: &mut dyn Write| {
            for (n, file) in files.iter().enumerate() {
                if work.is_stopped() {
                    break;
                }
                let bytes = fs::read(file)?;
                let n = n + 1;
                let head = format!("blob\nmark :{n}\ndata {}\n", bytes.len());
                let end = format!("\nget-mark :{n}\n");
                git.write_all(&[head.as_bytes(), &bytes, end.as_bytes()].concat())?;
            }
            Ok(())
        };
        let args = ["fast-import", "--quiet", "--depth=0"];
        let output = run_fed(git, &args, feed, AtStop::LetItFinish)?;
        if !output.status.success() {
            return Err(failed(args[0], &output));
        }
        let hashes = String::from_utf8(output.stdout)?;
        let hashes: Vec<String> = hashes.lines().map(String::from).collect();
        if hashes.len() != files.len() {
            bail!("git stored {} files of {}", hashes.len(), files.len());
        }
        Ok(hashes)
    }

    /// Whether git has each of these, as the `kind` it should be. One that a
    /// power cut left empty doesn't count.
    fn has<'a>(&self, kind: &str, hashes: impl Iterator<Item = &'a str>) -> Result<Vec<bool>> {
        let mut asked = String::new();
        for hash in hashes {
            asked += hash;
            asked.push('\n');
        }
        let args = ["cat-file", "--batch-check=%(objecttype)"];
        let found = self.git(&args, asked.as_bytes())?;
        let found = String::from_utf8_lossy(&found);
        let found: Vec<bool> = found.lines().map(|found| found == kind).collect();
        if found.len() != asked.lines().count() {
            bail!("git looked for fewer files than Grace asked about");
        }
        Ok(found)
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

    /// Takes out the files that git can't give back, although it said that it
    /// `stored` them. It doesn't store one again that it has, even when a power
    /// cut left that one empty. The others were found in git before, in this
    /// look or in an earlier one. Whether there were any.
    fn name_missing(&self, seen: &mut Seen, stored: &HashSet<String>) -> Result<bool> {
        let new = seen.files.iter();
        let new: Vec<(&String, &str)> = new
            .filter(|(_, entry)| stored.contains(&entry.hash))
            .map(|(path, entry)| (path, entry.hash.as_str()))
            .collect();
        if new.is_empty() {
            return Ok(false);
        }
        let there = self.has("blob", new.iter().map(|(_, hash)| *hash))?;
        let missing = new.iter().zip(there).filter(|(_, there)| !there);
        let missing: Vec<String> = missing.map(|((path, _), _)| path.to_string()).collect();
        let any = !missing.is_empty();
        for path in missing {
            seen.files.remove(&path);
            let why = Why::Unreadable;
            seen.skipped.insert(Skipped { path, why });
        }
        Ok(any)
    }

    /// Writes the checkpoint of what [`Place::look`] stored.
    fn save(&self, seen: &Seen, tree: &str, reason: Reason, now_ms: i64) -> Result<Checkpoint> {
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
        let mut args = vec!["commit-tree", tree];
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
    fn tree(&self, seen: &Seen, looked: &Looked) -> Result<String> {
        if let Some(tree) = &looked.tree {
            return Ok(tree.clone());
        }
        let new = match looked.index {
            Some(_) => None,
            None => Some(self.index(seen, true)?),
        };
        let index = looked.index.as_ref().or(new.as_ref());
        let index = index.context("there's no index")?;
        // In a partial clone, git hasn't downloaded all that's staged.
        let tree = self.git_with(index, &["write-tree", "--missing-ok"], b"")?;
        Ok(String::from_utf8(tree)?.trim().to_string())
    }

    /// The same as an index, and without the ignored names if it's not to
    /// `store` anything.
    fn index(&self, seen: &Seen, store: bool) -> Result<TempIndex> {
        let mut lines = Vec::new();
        if store {
            let ignored = self.hash_bytes(seen.ignored.join("\0").as_bytes(), true)?;
            lines = format!("{FILE} {ignored}\tignored\0").into_bytes();
        }
        lines.extend(tree_lines(seen));
        let index = TempIndex::new(&self.git_dir)?;
        self.git_with(&index, &["update-index", "-z", "--index-info"], &lines)?;
        Ok(index)
    }

    /// [`Place::git`] on an index of Grace's own.
    fn git_with(&self, index: &TempIndex, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
        let mut git = self.command()?;
        git.env("GIT_INDEX_FILE", &index.0);
        let output = run(git, args, input)?;
        match output.status.success() {
            true => Ok(output.stdout),
            false => Err(failed(args[0], &output)),
        }
    }

    fn target(&self, id: &str) -> Result<Target> {
        let mut kept = self.kept()?.into_iter().map(|one| one.checkpoint);
        let checkpoint = kept.find(|one| one.id == id).ok_or(Stop::Gone)?;
        let mut target = Target {
            files: Entries::new(),
            index: Entries::new(),
            ignored: Vec::new(),
            checkpoint,
        };
        let args = [
            "ls-tree",
            "-r",
            "-z",
            "--full-tree",
            &target.checkpoint.commit,
        ];
        let listed = String::from_utf8(self.git(&args, b"")?)?;
        for line in listed.split('\0').filter(|line| !line.is_empty()) {
            // "100644 blob 3b18e5…\tfiles/menu.txt"
            let (about, path) = line
                .split_once('\t')
                .context("git listed a file in a new way")?;
            let (mode, hash) = match about.split(' ').collect::<Vec<_>>()[..] {
                [mode, _, hash] => (mode.to_string(), hash.to_string()),
                _ => bail!("git listed a file in a new way"),
            };
            let entry = Entry { mode, hash };
            if let Some(path) = path.strip_prefix("files/") {
                target.files.insert(path.into(), entry);
            } else if let Some(path) = path.strip_prefix("index/") {
                target.index.insert(path.into(), entry);
            } else if path == "ignored" {
                let text = self.git(&["cat-file", "blob", &entry.hash], b"")?;
                let text = String::from_utf8_lossy(&text).into_owned();
                target.ignored = text.split('\0').map(String::from).collect();
            }
        }
        Ok(target)
    }

    /// What going back to `target` changes, if nothing stands against it.
    fn compare(&self, target: &Target, now: &Seen) -> Result<Preview> {
        let then = &target.checkpoint;
        if let Some(what) = &now.under_way {
            bail!(Stop::UnderWay(what.clone()));
        }
        if now.conflicts {
            bail!(Stop::Conflicts);
        }
        if then.branch != now.branch {
            bail!(Stop::OtherBranch {
                then: then.branch.clone(),
                now: now.branch.clone(),
            });
        }
        if then.sparse || now.sparse {
            bail!(Stop::Sparse);
        }
        let ignores_case = self.ask(&["config", "--bool", "core.ignorecase"])?;
        let ignores_case = ignores_case.as_deref() == Some("true");
        let (files, left_alone) = differences(target, now, ignores_case);
        if let Some(path) = self.in_the_way(&files, now, ignores_case)? {
            bail!(Stop::InTheWay(path));
        }
        let mut staged = Vec::new();
        if !target.files_only() {
            let paths: BTreeSet<&String> = target.index.keys().chain(now.index.keys()).collect();
            let mut paths: Vec<&String> = paths.into_iter().collect();
            paths.retain(|path| target.index.get(*path) != now.index.get(*path));
            staged.extend(paths.into_iter().filter(|path| !is_graces(path)).cloned());
        }
        let commits_since = match (&then.head, &now.head) {
            (Some(then), Some(now)) if then != now => Some(format!("{then}..{now}")),
            (None, Some(now)) => Some(now.clone()),
            _ => None,
        };
        let commits_since = match commits_since {
            Some(range) => self.git(&["rev-list", "--count", &range], b"")?,
            None => b"0".to_vec(),
        };
        // The names of ignored files say nothing about the person's work.
        let same = Seen {
            ignored: Vec::new(),
            ..now.clone()
        };
        let seen = format!(
            "{} {same:?} {files:?} {staged:?} {left_alone:?}",
            then.commit
        );
        Ok(Preview {
            checkpoint: then.clone(),
            files,
            staged,
            files_only: target.files_only(),
            left_alone,
            head_moved: then.head != now.head,
            commits_since: String::from_utf8(commits_since)?.trim().parse()?,
            seen: sha256(seen.as_bytes()),
        })
    }

    /// The first file that can't go where it was, because something Grace
    /// doesn't keep is there.
    fn in_the_way(
        &self,
        files: &[FileChange],
        now: &Seen,
        ignores_case: bool,
    ) -> Result<Option<String>> {
        let goes = files.iter().filter(|file| file.what == What::Goes);
        let goes: BTreeSet<&str> = goes.map(|file| file.path.as_str()).collect();
        for file in files.iter().filter(|file| file.what != What::Goes) {
            let mut free = true;
            // A file where one of its folders was.
            for (at, _) in file.path.match_indices('/') {
                let above = &file.path[..at];
                match fs::symlink_metadata(self.on_disk(above)) {
                    Ok(found) if found.is_dir() => {}
                    Ok(_) => {
                        free = goes.contains(above);
                        break;
                    }
                    Err(_) => break,
                }
            }
            // A folder where it was, or a file that isn't kept.
            if free && Folders::new(&self.root).all_real(&file.path) {
                free = match fs::symlink_metadata(self.on_disk(&file.path)) {
                    Ok(found) if found.is_dir() => self.holds_only(&file.path, &goes)?,
                    Ok(_) if now.files.contains_key(&file.path) => true,
                    // The same file under another name, which goes.
                    Ok(_) => ignores_case && goes.iter().any(|goes| alike(goes, &file.path)),
                    Err(_) => true,
                };
            }
            if !free {
                return Ok(Some(file.path.clone()));
            }
        }
        Ok(None)
    }

    /// Whether everything in `folder` is in `goes`.
    fn holds_only(&self, folder: &str, goes: &BTreeSet<&str>) -> Result<bool> {
        for entry in fs::read_dir(self.on_disk(folder))? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                return Ok(false);
            };
            let path = format!("{folder}/{name}");
            let fine = match entry.file_type()?.is_dir() {
                true => self.holds_only(&path, goes)?,
                false => goes.contains(path.as_str()),
            };
            if !fine {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// The steps that change the project. `moves` says how far it came.
    fn go(
        &self,
        target: &Target,
        now: &Seen,
        did: &Preview,
        work: &Work,
        moves: &mut Moves,
    ) -> Result<()> {
        // All that's needed is on disk and checked before the first change.
        let new = did.files.iter().filter(|file| file.what != What::Goes);
        let new: Vec<(&str, &Entry)> = new
            .map(|file| (file.path.as_str(), &target.files[&file.path]))
            .collect();
        self.write_out(&new, work)?;
        // From here on, something has to be brought back after a power cut.
        fs::write(work.path.join("undo"), &work.undo)?;

        // A rename takes the file as it is at that moment, and keeps an edit
        // made since Grace looked.
        let mut folders = Folders::new(&self.root);
        for file in did.files.iter().filter(|file| file.what != What::Appears) {
            if !folders.all_real(&file.path) {
                bail!(Stop::Changed);
            }
            let held = work.before(moves.held.len());
            match fs::rename(self.on_disk(&file.path), held) {
                Ok(()) => moves.held.push(file.path.clone()),
                // One file under two names, where capitals don't count.
                Err(err) if err.kind() == ErrorKind::NotFound && moves.has_alike(&file.path) => {}
                Err(err) if err.kind() == ErrorKind::NotFound => bail!(Stop::Changed),
                Err(err) => {
                    return Err(err).with_context(|| format!("{} can't be moved", file.path));
                }
            }
        }
        let held: Vec<PathBuf> = (0..moves.held.len()).map(|n| work.before(n)).collect();
        let hashes = self.hash_all(&held)?;
        for (path, hash) in moves.held.iter().zip(hashes) {
            if now.files[path].hash != hash {
                bail!(Stop::Changed);
            }
        }

        // A file that only gets other capitals: its folder may get them too, so
        // the old one goes first.
        let names: BTreeSet<String> = new.iter().map(|(path, _)| path.to_lowercase()).collect();
        for file in did.files.iter().filter(|file| file.what == What::Goes) {
            if !self.tells_capitals && names.contains(&file.path.to_lowercase()) {
                self.clear_empty_above(&file.path);
            }
        }
        let olds = moves.held.iter().cloned().enumerate();
        let olds: BTreeMap<String, usize> = olds.map(|(n, path)| (path, n)).collect();
        for (n, (path, entry)) in new.iter().enumerate() {
            let old = olds.get(*path).map(|old| work.before(*old));
            set_mode(&work.after(n), entry, old.as_deref())?;
            let to = self.on_disk(path);
            clear_empty(&to);
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder)
                    .with_context(|| format!("the folder of {path} can't be made"))?;
            }
            if !Folders::new(&self.root).all_real(path) {
                bail!(Stop::Changed);
            }
            put(&work.after(n), &to).with_context(|| format!("{path} can't be written"))?;
            moves.placed.push((*path).to_string());
        }
        self.stage(target, now, did)?;
        // Last, and only where a file goes for good. A folder that's made again
        // has other rights, and programs that work in it lose their place.
        for file in did.files.iter().filter(|file| file.what == What::Goes) {
            self.clear_empty_above(&file.path);
        }
        Ok(())
    }

    /// Waits until the files are on the disk, and what git has of the ones
    /// from before. After that they go, and a power cut could take both. Git
    /// syncs only what it stores now, not what it had already. What can't be
    /// synced, as on Windows, where that needs the right to write, is skipped.
    fn reach_the_disk(&self, target: &Target, now: &Seen, moves: &Moves) {
        let sync = |path: PathBuf| drop(File::open(path).and_then(|file| file.sync_all()));
        let objects = self.ask(&["rev-parse", "--git-path", "objects"]);
        if let Ok(Some(objects)) = objects {
            let objects = self.root.join(objects);
            for path in &moves.held {
                if let Some((folder, rest)) = now.files[path].hash.split_at_checked(2) {
                    sync(objects.join(folder).join(rest));
                    sync(objects.join(folder));
                }
            }
        }
        let mut folders = BTreeSet::new();
        for path in &moves.placed {
            let file = self.on_disk(path);
            folders.extend(file.parent().map(Path::to_path_buf));
            if target.files[path].mode != LINK {
                sync(file);
            }
        }
        folders.into_iter().for_each(sync);
    }

    /// Writes files from git into the work folder, and checks them.
    fn write_out(&self, files: &[(&str, &Entry)], work: &Work) -> Result<()> {
        if files.is_empty() {
            return Ok(());
        }
        let hashes = files.iter().map(|(_, entry)| entry.hash.as_str());
        self.read_blobs(hashes, |n, bytes| {
            let (path, entry) = files[n];
            let bytes = bytes.with_context(|| format!("{path} is missing from the checkpoint"))?;
            let to = work.after(n);
            if entry.mode == LINK {
                let mut target = Vec::new();
                bytes.read_to_end(&mut target)?;
                return make_link(target, &to);
            }
            let mut file = File::create_new(&to)?;
            std::io::copy(bytes, &mut file).with_context(|| format!("{path} can't be written"))?;
            Ok(())
        })?;
        let on_disk: Vec<PathBuf> = (0..files.len()).map(|n| work.after(n)).collect();
        for ((path, entry), hash) in files.iter().zip(self.hash_all(&on_disk)?) {
            if entry.hash != hash {
                bail!("{path} wasn't written as it was");
            }
        }
        Ok(())
    }

    /// Reads files from git: `each` gets their number and what's in them, or
    /// `None` for one that git doesn't have.
    fn read_blobs<'a>(
        &self,
        hashes: impl Iterator<Item = &'a str>,
        each: impl FnMut(usize, Option<&mut dyn Read>) -> Result<()>,
    ) -> Result<()> {
        self.read_objects(" blob ", hashes, each)
    }

    /// The same for objects of this `kind`.
    fn read_objects<'a>(
        &self,
        kind: &str,
        hashes: impl Iterator<Item = &'a str>,
        mut each: impl FnMut(usize, Option<&mut dyn Read>) -> Result<()>,
    ) -> Result<()> {
        let hashes: Vec<&str> = hashes.collect();
        let asked: String = hashes.iter().map(|hash| format!("{hash}\n")).collect();
        let mut git = self.command()?;
        git.args(["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut running = git.spawn().context("couldn't start git")?;
        let mut stdin = running.stdin.take().context("git takes no input")?;
        let stdout = running.stdout.take().context("git gives no output")?;
        let read = std::thread::scope(|scope| {
            scope.spawn(move || stdin.write_all(asked.as_bytes()));
            let mut output = BufReader::new(stdout);
            for n in 0..hashes.len() {
                // "3b18e5… blob 12", the bytes, and a line break.
                let mut about = String::new();
                output.read_line(&mut about)?;
                let size = about.trim_end().rsplit_once(kind);
                let Some(size) = size.and_then(|(_, size)| size.parse().ok()) else {
                    each(n, None)?;
                    continue;
                };
                let mut bytes = output.by_ref().take(size);
                each(n, Some(&mut bytes))?;
                // What `each` had no use for.
                std::io::copy(&mut bytes, &mut std::io::sink())?;
                output.read_exact(&mut [0])?;
            }
            Ok(())
        });
        // When Grace stopped reading, git is still trying to write.
        if read.is_err() {
            let _ = running.kill();
        }
        running.wait()?;
        read
    }

    /// Whether git gives back each of these files and links, byte for byte.
    fn git_has(&self, files: Vec<(PathBuf, String)>) -> bool {
        if files.is_empty() {
            return true;
        }
        let hashes = files.iter().map(|(_, hash)| hash.as_str());
        let read = self.read_blobs(hashes, |n, bytes| {
            let bytes = bytes.context("git doesn't have it")?;
            let file = &files[n].0;
            let same = match file.is_symlink() {
                true => same_bytes(&mut &link_target(file)?[..], bytes)?,
                false => same_bytes(&mut File::open(file)?, bytes)?,
            };
            match same {
                true => Ok(()),
                false => bail!("git has something else"),
            }
        });
        read.is_ok()
    }

    /// Whether the files that going back took away are in the checkpoint from
    /// before it, just as they are now. Only then can they go.
    fn undo_has(&self, undo: &str, now: &Seen, work: &Work, moves: &Moves) -> bool {
        // In the checkpoint itself: git soon forgets what nothing leads to.
        let Ok(undo) = self.target(undo) else {
            return false;
        };
        let has = |path: &String| undo.files.get(path) == now.files.get(path);
        if !moves.held.iter().all(has) {
            return false;
        }
        let held = moves.held.iter().enumerate();
        self.git_has(
            held.map(|(n, path)| (work.before(n), now.files[path].hash.clone()))
                .collect(),
        )
    }

    /// The hashes of files and links.
    fn hash_all(&self, paths: &[PathBuf]) -> Result<Vec<String>> {
        let links: Vec<bool> = paths.iter().map(|path| path.is_symlink()).collect();
        let files = paths.iter().zip(&links).filter(|(_, link)| !**link);
        let files: Vec<PathBuf> = files.map(|(path, _)| path.clone()).collect();
        let mut files = self.hash(&files, false)?.into_iter();
        let mut hashes = Vec::new();
        for (path, link) in paths.iter().zip(links) {
            hashes.push(match link {
                true => self.hash_link(path, false)?,
                false => files.next().context("git read too few files")?,
            });
        }
        Ok(hashes)
    }

    /// Sets what's staged, in one step that happens or doesn't. Entries that
    /// stay the same keep what git knows about them.
    fn stage(&self, target: &Target, now: &Seen, did: &Preview) -> Result<()> {
        if did.staged.is_empty() {
            return Ok(());
        }
        let mut index = Entries::new();
        // Git was told to take no notice of changes to these: `S` is for
        // skip-worktree, and a small letter for assume-unchanged.
        let (mut skipped, mut assumed) = (Vec::new(), Vec::new());
        let refused = now.skipped.iter().filter(|one| one.why == Why::Name);
        let refused: BTreeSet<&str> = refused.map(|one| one.path.as_str()).collect();
        for line in split(&self.git(&["ls-files", "-v", "-s", "-z"], b"")?) {
            let Some(listed) = Listed::read(line)? else {
                continue;
            };
            if paths::holds_a_login(&listed.path) || refused.contains(listed.path.as_str()) {
                continue;
            }
            if did.staged.contains(&listed.path) && target.index.contains_key(&listed.path) {
                let name = format!("{}\0", listed.path);
                if listed.out_of_folder {
                    skipped.extend(name.bytes());
                }
                if line[0].is_ascii_lowercase() {
                    assumed.extend(name.bytes());
                }
            }
            index.insert(listed.path, listed.entry);
        }
        if index != now.index {
            bail!(Stop::Changed);
        }
        let none = "0".repeat(did.checkpoint.commit.len());
        let (mut out, mut set) = (String::new(), String::new());
        for path in &did.staged {
            let full = format!("{}{path}", self.prefix);
            match target.index.get(path) {
                Some(entry) => set += &format!("{} {}\t{full}\0", entry.mode, entry.hash),
                None => out += &format!("0 {none}\t{full}\0"),
            }
        }
        let lines = out + &set;
        self.git(&["update-index", "-z", "--index-info"], lines.as_bytes())?;
        // The step above took these marks away. What's staged is right by now,
        // so without them going back still worked.
        for (mark, paths) in [
            ("--skip-worktree", skipped),
            ("--assume-unchanged", assumed),
        ] {
            if !paths.is_empty() {
                let _ = self.git(&["update-index", mark, "-z", "--stdin"], &paths);
            }
        }
        Ok(())
    }

    /// Undoes [`Place::go`], as far as it came. Goes on when one file fails.
    fn put_back(&self, target: &Target, work: &Work, moves: &Moves) -> Result<()> {
        let mut failed = Vec::new();
        for (n, path) in moves.placed.iter().enumerate() {
            match fs::rename(self.on_disk(path), work.after(n)) {
                Ok(()) => self.clear_empty_above(path),
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => failed.push(format!("{path}: {err}.")),
            }
        }
        for (n, path) in moves.held.iter().enumerate() {
            let to = self.on_disk(path);
            let folder = to.parent().unwrap_or(&self.root);
            if let Err(err) = fs::create_dir_all(folder).and_then(|()| put(&work.before(n), &to)) {
                failed.push(format!("{path}: {err}."));
            }
        }
        // Someone may have edited one in the moment that it was there.
        let placed = moves.placed.iter().enumerate();
        for (n, path) in placed.filter(|(n, _)| work.after(*n).symlink_metadata().is_ok()) {
            let same = self.hash_all(&[work.after(n)]);
            if !same.is_ok_and(|hash| hash[0] == target.files[path].hash) {
                failed.push(format!("{path} was edited meanwhile."));
            }
        }
        match failed.is_empty() {
            true => Ok(()),
            false => bail!("{}", failed.join(" ")),
        }
    }

    /// Takes away the folders above `path` that are empty now.
    fn clear_empty_above(&self, path: &str) {
        let mut path = path;
        while let Some((folder, _)) = path.rsplit_once('/') {
            if fs::remove_dir(self.on_disk(folder)).is_err() {
                break;
            }
            path = folder;
        }
    }

    /// This folder's checkpoints, newest first.
    fn kept(&self) -> Result<Vec<Kept>> {
        let mut all = self.all()?;
        all.retain(|one| one.key == self.key);
        Ok(all)
    }

    /// Every checkpoint's name after [`REFS`], and its commit. Asks git for
    /// nothing in the commits: one that a power cut damaged would end it.
    fn refs(&self) -> Result<Vec<(String, String)>> {
        let output = self.git(
            &["for-each-ref", "--format=%(objectname) %(refname)", REFS],
            b"",
        )?;
        let text = String::from_utf8(output)?;
        let lines = text.lines().filter_map(|line| {
            let (commit, name) = line.split_once(' ')?;
            Some((name.strip_prefix(REFS)?.to_string(), commit.to_string()))
        });
        Ok(lines.collect())
    }

    /// The checkpoints of every folder in the repository, newest first. One
    /// whose commit can't be read is left out.
    fn all(&self) -> Result<Vec<Kept>> {
        let refs = self.refs()?;
        let mut texts = vec![String::new(); refs.len()];
        let commits = refs.iter().map(|(_, commit)| commit.as_str());
        self.read_objects(" commit ", commits, |n, bytes| {
            if let Some(bytes) = bytes {
                let mut text = Vec::new();
                bytes.read_to_end(&mut text)?;
                texts[n] = String::from_utf8_lossy(&text).into_owned();
            }
            Ok(())
        })?;
        let mut all = Vec::new();
        for ((name, commit), text) in refs.iter().zip(&texts) {
            let Some((key, id)) = name.split_once('/') else {
                continue;
            };
            let tree = text
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("tree "));
            let Some(tree) = tree else {
                continue;
            };
            let about = text.lines().find(|line| line.starts_with('{'));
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

/// A file as `git ls-files -t -s -z` lists it.
struct Listed {
    path: String,
    entry: Entry,
    conflict: bool,
    /// It isn't meant to be in the folder (a sparse checkout).
    out_of_folder: bool,
}

impl Listed {
    /// "H 100644 3b18e5… 0\tmenu.txt"; `None` when the name isn't Unicode.
    fn read(line: &[u8]) -> Result<Option<Listed>> {
        let Ok(line) = std::str::from_utf8(line) else {
            return Ok(None);
        };
        let (about, path) = line.split_once('\t').unwrap_or_default();
        let [tag, mode, hash, stage] = about.split(' ').collect::<Vec<_>>()[..] else {
            bail!("git listed a file in a new way");
        };
        let (mode, hash) = (mode.to_string(), hash.to_string());
        Ok(Some(Listed {
            path: path.to_string(),
            entry: Entry { mode, hash },
            conflict: stage != "0",
            out_of_folder: tag.eq_ignore_ascii_case("s"),
        }))
    }
}

/// `also` without the names that a file in `listed` has with other capitals.
/// Where capitals don't count, that's the same file. Kept under both, it would
/// seem that there's nothing to rename.
fn without_other_names(also: &BTreeSet<String>, listed: &BTreeSet<String>) -> BTreeSet<String> {
    let names: BTreeSet<String> = listed.iter().map(|path| path.to_lowercase()).collect();
    let fine = |path: &&String| listed.contains(*path) || !names.contains(&path.to_lowercase());
    also.iter().filter(fine).cloned().collect()
}

/// The files and what's staged, as `git update-index --index-info` takes them.
fn tree_lines(seen: &Seen) -> Vec<u8> {
    let mut lines = String::new();
    for (part, entries) in [("files", &seen.files), ("index", &seen.index)] {
        for (path, entry) in entries {
            lines += &format!("{} {}\t{part}/{path}\0", entry.mode, entry.hash);
        }
    }
    lines.into_bytes()
}

/// Whether nothing is there, and not that it can't be looked at.
fn is_absent(err: &std::io::Error) -> bool {
    matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// How the files differ, and what's left alone.
fn differences(target: &Target, now: &Seen, ignores_case: bool) -> (Vec<FileChange>, Vec<Skipped>) {
    let skipped = target.checkpoint.skipped.iter().chain(&now.skipped);
    let mut left_alone: BTreeSet<Skipped> = skipped.cloned().collect();
    let skipped: BTreeSet<String> = left_alone.iter().map(|one| one.path.clone()).collect();
    let ignored = target.ignored.iter();
    let ignored: BTreeSet<&str> = ignored.map(|path| path.trim_end_matches('/')).collect();

    let mut changes = BTreeMap::new();
    let paths: BTreeSet<&String> = target.files.keys().chain(now.files.keys()).collect();
    for path in paths {
        let what = match (target.files.get(path), now.files.get(path)) {
            (then, now) if then == now => continue,
            (Some(_), Some(_)) => What::Changes,
            (Some(_), None) => What::Appears,
            (None, _) => What::Goes,
        };
        let mut leave = |why| {
            let path = path.clone();
            left_alone.insert(Skipped { path, why });
        };
        if is_graces(path) {
            leave(Why::Graces);
        } else if at_or_above(path).any(|path| skipped.contains(path)) {
            // It's named already.
        } else if what == What::Goes && at_or_above(path).any(|path| ignored.contains(path)) {
            leave(Why::Ignored);
        } else {
            changes.insert(path.clone(), what);
        }
    }
    if ignores_case {
        // Where README.md and Readme.md are one file, taking away the one
        // takes the other too, so that one is written again.
        let goes = changes.iter().filter(|(_, what)| **what == What::Goes);
        let goes: BTreeSet<String> = goes.map(|(path, _)| path.to_lowercase()).collect();
        for path in target.files.keys() {
            if goes.contains(&path.to_lowercase()) && now.files.contains_key(path) {
                changes.insert(path.clone(), What::Changes);
            }
        }
    }
    let changes = changes.into_iter();
    (
        changes
            .map(|(path, what)| FileChange { path, what })
            .collect(),
        left_alone.into_iter().collect(),
    )
}

/// One name where capitals don't count.
fn alike(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// `path`, and each folder above it.
fn at_or_above(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| Some(path.rsplit_once('/')?.0))
}

/// The person's rules are in Grace's folder. One they added because of what
/// the AI did mustn't go when they go back. Neither must Grace's hooks, and
/// what the person lets the AI do, in Claude Code's local settings.
fn is_graces(path: &str) -> bool {
    let path = format!("/{path}");
    path.contains("/.grace/") || path.ends_with("/.claude/settings.local.json")
}

/// The files that going back moved so far: the ones it took away, and the
/// ones it put in place.
#[derive(Default)]
struct Moves {
    held: Vec<String>,
    placed: Vec<String>,
}

impl Moves {
    fn has_alike(&self, path: &str) -> bool {
        self.held.iter().any(|held| alike(held, path))
    }
}

/// How old a work folder is when whoever made it must have been cut off. Only
/// for disks that can't lock a file, such as some network drives.
const STALE: Duration = Duration::from_secs(10 * 60);

fn is_stale(folder: &Path) -> bool {
    let made = fs::metadata(folder).and_then(|found| found.modified());
    made.is_ok_and(|made| made.elapsed().is_ok_and(|age| age > STALE))
}

/// Where the files are that going back moves: those from before, and the new
/// ones until their turn. It's there only meanwhile.
struct Work {
    path: PathBuf,
    /// The checkpoint from before, which the folder names once files move.
    undo: String,
    /// Keeps a second Grace out. The system opens it when she's cut off.
    _lock: Option<Lock>,
}

/// Let go of when it's dropped. Closing the file alone isn't enough: a program
/// that another thread is starting right then has it open too for a moment.
struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Work {
    /// On the project's own disk, since files can't be renamed to another.
    fn path(place: &Place) -> PathBuf {
        let above = place.prefix.matches('/').count();
        let top = place.root.ancestors().nth(above).unwrap_or(&place.root);
        let inside = fs::symlink_metadata(top.join(".git")).is_ok_and(|found| found.is_dir());
        match inside {
            true => top.join(".git").join("grace").join("going-back"),
            // A worktree or a submodule, with the repository elsewhere.
            false => place.root.join(WORK),
        }
    }

    /// `None` when the disk has no locks.
    fn lock(place: &Place) -> Result<Option<Lock>> {
        let folder = place.git_dir.join("grace");
        fs::create_dir_all(&folder)?;
        // It stays there: taking it away could let two in.
        let lock = File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(folder.join("going-back.lock"))?;
        match lock.try_lock() {
            Ok(()) => Ok(Some(Lock(lock))),
            Err(TryLockError::WouldBlock) => bail!(Stop::Busy),
            Err(TryLockError::Error(_)) => Ok(None),
        }
    }

    /// Whether Grace is going back here at this moment.
    fn in_use(place: &Place) -> bool {
        let path = Work::path(place);
        path.exists()
            && match Work::lock(place) {
                Ok(Some(_)) => false,
                Ok(None) => !is_stale(&path),
                Err(_) => true,
            }
    }

    /// Whether what a cut off Grace left there has anything of the person's.
    /// Before she moves a file, it's only copies.
    fn matters(path: &Path) -> bool {
        let holds =
            |part| fs::read_dir(path.join(part)).is_ok_and(|mut files| files.next().is_some());
        holds("before") || (path.join("undo").exists() && holds("after"))
    }

    fn start(place: &Place, now_ms: i64) -> Result<Work> {
        let path = Work::path(place);
        let work = Work {
            _lock: Work::lock(place)?,
            undo: String::new(),
            path,
        };
        if let Some(parent) = work.path.parent() {
            fs::create_dir_all(parent)?;
        }
        if work.path.exists() {
            if work._lock.is_none() && !is_stale(&work.path) {
                bail!(Stop::Busy);
            }
            work.make_way(now_ms);
        }
        fs::create_dir(&work.path).context("Grace couldn't make her work folder")?;
        fs::create_dir(work.path.join("before"))?;
        fs::create_dir(work.path.join("after"))?;
        Ok(work)
    }

    fn before(&self, n: usize) -> PathBuf {
        self.path.join("before").join(n.to_string())
    }

    fn after(&self, n: usize) -> PathBuf {
        self.path.join("after").join(n.to_string())
    }

    /// Everything in it is in a checkpoint or back in its place.
    fn finish(self, now_ms: i64) {
        // First under another name, so that what's left after a power cut
        // isn't taken for something to bring back.
        let done = self.path.with_extension("done");
        let _ = fs::remove_dir_all(&done);
        match fs::rename(&self.path, &done) {
            Ok(()) => drop(fs::remove_dir_all(&done)),
            Err(_) if fs::remove_dir_all(&self.path).is_ok() => {}
            Err(_) => drop(self.set_aside(now_ms)),
        }
    }

    /// Makes way for the next time, and keeps what's in it.
    fn set_aside(self, now_ms: i64) -> PathBuf {
        self.make_way(now_ms)
    }

    fn make_way(&self, now_ms: i64) -> PathBuf {
        if !Work::matters(&self.path) && fs::remove_dir_all(&self.path).is_ok() {
            return self.path.clone();
        }
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let aside = self.path.with_file_name(format!("{name}-{now_ms}"));
        match fs::rename(&self.path, &aside) {
            Ok(()) => aside,
            Err(_) => self.path.clone(),
        }
    }
}

/// Whether both give the same bytes.
fn same_bytes(a: &mut dyn Read, b: &mut dyn Read) -> std::io::Result<bool> {
    let (mut a, mut b) = (BufReader::new(a), BufReader::new(b));
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        let len = left.len().min(right.len());
        if len == 0 {
            return Ok(left.len() == right.len());
        }
        if left[..len] != right[..len] {
            return Ok(false);
        }
        a.consume(len);
        b.consume(len);
    }
}

/// Moves a file to where there must be none.
fn put(from: &Path, to: &Path) -> std::io::Result<()> {
    // A rename would replace a file that someone just made there. A second
    // name for the file can't.
    if !from.is_symlink() {
        match fs::hard_link(from, to) {
            Ok(()) => {
                let _ = fs::remove_file(from);
                return Ok(());
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => return Err(err),
            // Some disks, such as USB sticks, have no second names.
            Err(_) => {}
        }
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(ErrorKind::AlreadyExists.into());
    }
    fs::rename(from, to)
}

/// Takes away `folder` and the folders in it, when there's no file in any.
fn clear_empty(folder: &Path) {
    if !fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir()) {
        return;
    }
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        clear_empty(&entry.path());
    }
    let _ = fs::remove_dir(folder);
}

/// Who may read and run a new file: as it was for the one it replaces, and a
/// program if it was one then.
#[cfg(unix)]
fn set_mode(file: &Path, entry: &Entry, old: Option<&Path>) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if entry.mode == LINK {
        return Ok(());
    }
    let old = old.and_then(|old| fs::symlink_metadata(old).ok());
    let like = match old.filter(|old| old.is_file()) {
        Some(old) => old.permissions(),
        None => fs::metadata(file)?.permissions(),
    };
    let mode = like.mode() & 0o666;
    let mode = match entry.mode == PROGRAM {
        // Whoever may read it may run it.
        true => mode | ((mode & 0o444) >> 2),
        false => mode,
    };
    fs::set_permissions(file, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_file: &Path, _entry: &Entry, _old: Option<&Path>) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn make_link(target: Vec<u8>, link: &Path) -> Result<()> {
    use std::os::unix::ffi::OsStringExt;
    let target = std::ffi::OsString::from_vec(target);
    Ok(std::os::unix::fs::symlink(target, link)?)
}

#[cfg(not(unix))]
fn make_link(_target: Vec<u8>, _link: &Path) -> Result<()> {
    bail!("the checkpoint holds a link, and Grace makes none on Windows")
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

fn run(git: Command, args: &[&str], input: &[u8]) -> Result<Output> {
    run_fed(git, args, |git| git.write_all(input), AtStop::End)
}

/// What happens to a git that runs when Grace is told to stop.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum AtStop {
    #[default]
    End,
    /// It gets no more input, and ends by itself soon.
    LetItFinish,
}

/// The same, with `feed` writing what git reads. When that fails, git still
/// finishes with what it got.
fn run_fed(
    mut git: Command,
    args: &[&str],
    feed: impl FnOnce(&mut dyn Write) -> std::io::Result<()> + Send,
    at_stop: AtStop,
) -> Result<Output> {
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
    let out = running.stdout.take().context("git says nothing")?;
    let err = running.stderr.take().context("git says nothing")?;
    let work = CUT_SHORT.with_borrow(Clone::clone);
    work.at_work(running, at_stop)?;
    let read = |mut pipe: Box<dyn Read + Send>| {
        let mut text = Vec::new();
        pipe.read_to_end(&mut text).map(|_| text)
    };
    std::thread::scope(|scope| {
        // From threads of their own, or both would wait for each other. When
        // git stops reading, what it says at the end tells why.
        scope.spawn(move || feed(&mut stdin));
        let err = scope.spawn(move || read(Box::new(err)));
        let stdout = read(Box::new(out));
        let stderr = err.join().unwrap_or_else(|_| Ok(Vec::new()));
        let status = work.finished()?;
        Ok(Output {
            status,
            stdout: stdout.context("git didn't finish")?,
            stderr: stderr.context("git didn't finish")?,
        })
    })
}

thread_local! {
    static CUT_SHORT: RefCell<CutShort> = RefCell::default();
}

/// Lets another thread stop the git that this one runs, and any after it. So
/// a checkpoint that takes too long doesn't go on by itself.
#[derive(Clone, Default)]
pub(crate) struct CutShort(Arc<Mutex<AtWork>>);

#[derive(Default)]
struct AtWork {
    stopped: bool,
    git: Option<Child>,
    at_stop: AtStop,
}

impl CutShort {
    /// For everything that this thread runs from now on.
    pub(crate) fn applies_here(&self) {
        CUT_SHORT.set(self.clone());
    }

    fn lock(&self) -> MutexGuard<'_, AtWork> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn stop(&self) {
        let mut work = self.lock();
        work.stopped = true;
        let ends = work.at_stop == AtStop::End;
        if let Some(git) = work.git.as_mut().filter(|_| ends) {
            let _ = git.kill();
        }
    }

    fn is_stopped(&self) -> bool {
        self.lock().stopped
    }

    fn at_work(&self, mut git: Child, at_stop: AtStop) -> Result<()> {
        let mut work = self.lock();
        if work.stopped {
            let _ = git.kill();
            bail!("git was stopped");
        }
        (work.git, work.at_stop) = (Some(git), at_stop);
        Ok(())
    }

    /// How git ended, once it has closed what it writes to.
    fn finished(&self) -> Result<ExitStatus> {
        let mut work = self.lock();
        let mut git = work.git.take().context("git isn't running")?;
        let status = git.wait().context("git didn't finish")?;
        match work.stopped {
            true => bail!("git was stopped"),
            false => Ok(status),
        }
    }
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

    /// Removes those of a Grace that was cut off, such as by a command that
    /// didn't wait for her.
    fn clean_up(git_dir: &Path) {
        let found = fs::read_dir(git_dir.join("grace"));
        for entry in found.into_iter().flatten().flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("index-") && is_stale(&entry.path()) {
                let _ = fs::remove_file(entry.path());
            }
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with two files that an AI changed since the checkpoint.
    fn messy() -> (tempfile::TempDir, Place, String) {
        let temp = tempfile::tempdir().unwrap();
        let made = process::command("git")
            .args(["init", "-q", "-b", "main"])
            .arg(temp.path())
            .status();
        assert!(made.unwrap().success());
        for name in ["a.txt", "b.txt"] {
            fs::write(temp.path().join(name), "then\n").unwrap();
        }
        let id = make(temp.path(), Reason::Asked, 1).unwrap().id;
        for name in ["a.txt", "b.txt"] {
            fs::write(temp.path().join(name), "now\n").unwrap();
        }
        let place = Place::open(temp.path()).unwrap();
        (temp, place, id)
    }

    fn read(place: &Place, name: &str) -> String {
        fs::read_to_string(place.on_disk(name)).unwrap()
    }

    /// Goes back, with `meanwhile` between Grace's last look and her first
    /// change.
    fn interrupted(
        place: &Place,
        id: &str,
        meanwhile: impl Fn(),
    ) -> (Result<()>, Result<()>, Work) {
        let target = place.target(id).unwrap();
        let (now, _) = place.look(true, None, &target.paths()).unwrap();
        let did = place.compare(&target, &now).unwrap();
        meanwhile();
        let work = Work::start(place, 2).unwrap();
        let mut moves = Moves::default();
        let went = place.go(&target, &now, &did, &work, &mut moves);
        let back = place.put_back(&target, &work, &moves);
        (went, back, work)
    }

    #[test]
    fn an_edit_at_the_last_moment_is_kept() {
        let (_temp, place, id) = messy();
        let edit = || fs::write(place.on_disk("b.txt"), "saved just now\n").unwrap();
        let (went, back, _work) = interrupted(&place, &id, edit);
        let why = went.unwrap_err().downcast::<Stop>().unwrap();
        assert_eq!(why, Stop::Changed);
        back.unwrap();
        assert_eq!(read(&place, "a.txt"), "now\n");
        assert_eq!(read(&place, "b.txt"), "saved just now\n");
    }

    #[test]
    fn a_file_deleted_at_the_last_moment_stops_it() {
        let (_temp, place, id) = messy();
        let delete = || fs::remove_file(place.on_disk("b.txt")).unwrap();
        let (went, back, _work) = interrupted(&place, &id, delete);
        assert!(went.unwrap_err().is::<Stop>());
        back.unwrap();
        assert_eq!(read(&place, "a.txt"), "now\n");
        assert!(!place.on_disk("b.txt").exists());
    }

    #[test]
    fn a_checkpoint_with_a_missing_file_changes_nothing() {
        let (_temp, place, id) = messy();
        let mut target = place.target(&id).unwrap();
        let (now, _) = place.look(true, None, &target.paths()).unwrap();
        let did = place.compare(&target, &now).unwrap();
        target.files.get_mut("b.txt").unwrap().hash = "1".repeat(40);
        let work = Work::start(&place, 2).unwrap();
        let mut moves = Moves::default();
        let went = place.go(&target, &now, &did, &work, &mut moves);
        assert!(went.unwrap_err().to_string().contains("b.txt is missing"));
        assert!(moves.held.is_empty() && moves.placed.is_empty());
        assert_eq!(read(&place, "a.txt"), "now\n");
    }

    /// An edit to a file that was put in place, before it's taken back.
    #[test]
    fn putting_back_never_throws_away_an_edit() {
        let (_temp, place, id) = messy();
        let target = place.target(&id).unwrap();
        let (now, _) = place.look(true, None, &target.paths()).unwrap();
        let did = place.compare(&target, &now).unwrap();
        let work = Work::start(&place, 2).unwrap();
        let mut moves = Moves::default();
        place.go(&target, &now, &did, &work, &mut moves).unwrap();
        assert_eq!(read(&place, "a.txt"), "then\n");
        fs::write(place.on_disk("a.txt"), "edited in between\n").unwrap();

        let back = place.put_back(&target, &work, &moves);
        assert!(back.unwrap_err().to_string().contains("a.txt was edited"));
        assert_eq!(read(&place, "a.txt"), "now\n");
        let kept = work.set_aside(3);
        let edited = fs::read_to_string(kept.join("after").join("0")).unwrap();
        assert_eq!(edited, "edited in between\n");
    }

    /// A program that had the file open wrote more, after Grace's checks.
    #[test]
    fn what_was_written_to_a_held_file_is_not_thrown_away() {
        let (_temp, place, id) = messy();
        let target = place.target(&id).unwrap();
        let (now, looked) = place.look(true, None, &target.paths()).unwrap();
        let did = place.compare(&target, &now).unwrap();
        let tree = place.tree(&now, &looked).unwrap();
        let undo = place.save(&now, &tree, Reason::BeforeRestore, 2);
        let undo = undo.unwrap().id;
        for late in [false, true] {
            let work = Work::start(&place, 2).unwrap();
            let mut moves = Moves::default();
            place.go(&target, &now, &did, &work, &mut moves).unwrap();
            if late {
                fs::write(work.before(0), "now\nand more\n").unwrap();
            }
            let safe = place.undo_has(&undo, &now, &work, &moves);
            assert_eq!(safe, !late);
            place.put_back(&target, &work, &moves).unwrap();
            work.finish(3);
        }
    }

    #[test]
    fn a_file_is_never_put_over_another() {
        let temp = tempfile::tempdir().unwrap();
        let (from, to) = (temp.path().join("from"), temp.path().join("to"));
        fs::write(&from, "new").unwrap();
        fs::write(&to, "someone's").unwrap();
        assert!(put(&from, &to).is_err());
        assert_eq!(fs::read_to_string(&to).unwrap(), "someone's");
        assert!(from.exists());
    }

    /// On Windows and most Macs, `README.md` and `Readme.md` are one file.
    #[test]
    fn a_name_that_only_changed_its_capitals_is_written_again() {
        let entry = || Entry {
            mode: FILE.into(),
            hash: "1".into(),
        };
        let (_temp, place, id) = messy();
        let mut target = place.target(&id).unwrap();
        target.files = Entries::from([("Readme.md".into(), entry())]);
        let (mut now, _) = place.look(false, None, &BTreeSet::new()).unwrap();
        let both = ["README.md", "Readme.md"];
        now.files = both.map(|name| (name.to_string(), entry())).into();
        let (changes, _) = differences(&target, &now, true);
        let changes: Vec<_> = changes.iter().map(|one| (&*one.path, one.what)).collect();
        assert_eq!(
            changes,
            [("README.md", What::Goes), ("Readme.md", What::Changes)]
        );
    }

    /// A program that another thread starts has the lock's file open too, until
    /// it runs. Grace lets go of the lock all the same.
    #[test]
    fn the_lock_is_free_as_soon_as_she_is_done() {
        use std::sync::atomic::AtomicBool;
        let (_temp, place, _) = messy();
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        let _ = process::command("git").arg("--version").output();
                    }
                });
            }
            let busy = (0..5000).filter(|_| Work::lock(&place).is_err()).count();
            done.store(true, Ordering::Relaxed);
            assert_eq!(busy, 0);
        });
    }

    /// The checkpoint to go back to has `menu.txt`, and it's `Menu.txt` now.
    #[test]
    fn one_file_isnt_kept_under_two_names() {
        let set = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        let (also, listed) = (
            set(&["menu.txt", "gone.txt", "a.txt"]),
            set(&["Menu.txt", "a.txt"]),
        );
        let left: BTreeSet<String> = set(&["gone.txt", "a.txt"]);
        assert_eq!(without_other_names(&also, &listed), left);
    }

    #[test]
    fn windows_paths_are_given_to_git_in_its_own_form() {
        assert_eq!(plain(r"\\?\C:\Café\a.txt"), "C:/Café/a.txt");
        assert_eq!(plain(r"\\?\UNC\nas\work\a.txt"), "//nas/work/a.txt");
    }

    /// A repository where Grace knows a file, `menu.txt`, that's neither new
    /// nor in a commit.
    fn known_menu() -> (tempfile::TempDir, Place) {
        let (temp, place, _) = messy();
        fs::write(place.on_disk("menu.txt"), "tea\n").unwrap();
        // What changed in the last 2 seconds isn't remembered.
        std::thread::sleep(Duration::from_millis(2100));
        make(temp.path(), Reason::Asked, 3).unwrap();
        (temp, place)
    }

    /// Writes the list as if `menu.txt` held something else the last time, and
    /// Grace had looked `later` than she did.
    fn mislead(place: &Place, later: i64) {
        let wrong = place.hash_bytes(b"not tea\n", true).unwrap();
        let right = place.hash_bytes(b"tea\n", false).unwrap();
        let mut known = place.known().unwrap();
        known.looked_ns += later;
        known.holds.clear();
        let text = String::from_utf8(known.to_bytes()).unwrap();
        assert!(text.contains(&format!("{right} menu.txt\0")), "{text}");
        let text = text.replace(
            &format!("{right} menu.txt\0"),
            &format!("{wrong} menu.txt\0"),
        );
        let (text, _) = text.split_at(text.rfind('\0').unwrap() + 1);
        let sum = crate::fingerprint::fnv1a64(text.as_bytes());
        fs::write(place.known_path(), format!("{text}{sum}")).unwrap();
        assert!(place.known().is_some());
    }

    fn held(place: &Place, made: &Checkpoint, name: &str) -> String {
        let name = format!("{}:files/{name}", made.commit);
        String::from_utf8(place.git(&["cat-file", "blob", &name], b"").unwrap()).unwrap()
    }

    /// A list that's wrong shows who believes it: nobody but the one before a
    /// command.
    #[test]
    fn only_before_a_command_does_grace_go_by_her_list() {
        let (temp, place) = known_menu();
        for reason in [Reason::Asked, Reason::SessionStart] {
            mislead(&place, 0);
            let made = make(temp.path(), reason, 4).unwrap();
            assert_eq!(held(&place, &made, "menu.txt"), "tea\n");
        }
        mislead(&place, 0);
        let made = make(temp.path(), Reason::RiskyCommand, 4).unwrap();
        assert_eq!(held(&place, &made, "menu.txt"), "not tea\n");

        let shown = preview(temp.path(), &made.id).unwrap();
        let change = FileChange {
            path: "menu.txt".into(),
            what: What::Changes,
        };
        assert_eq!(shown.files, [change]);
        let back = restore(temp.path(), &made.id, &shown.seen, true, 5).unwrap();
        assert_eq!(held(&place, &back.undo.unwrap(), "menu.txt"), "tea\n");
    }

    /// Git keeps only what the newest list names.
    #[test]
    fn a_list_that_is_older_than_gits_commit_is_not_used() {
        let (temp, place) = known_menu();
        let old = fs::read(place.known_path()).unwrap();
        fs::write(place.on_disk("menu.txt"), "ale\n").unwrap();
        make(temp.path(), Reason::RiskyCommand, 4).unwrap();
        assert!(place.known().is_some());
        fs::write(place.known_path(), old).unwrap();
        assert!(place.known().is_none());
    }

    #[test]
    fn after_the_clock_went_back_every_file_is_read() {
        let (temp, place) = known_menu();
        mislead(&place, 60_000_000_000);
        let made = make(temp.path(), Reason::RiskyCommand, 4).unwrap();
        assert_eq!(held(&place, &made, "menu.txt"), "tea\n");
    }

    #[test]
    fn a_pack_that_is_cut_short_is_finished_with_what_it_has() {
        let (temp, place, _) = messy();
        for n in 0..3000 {
            let text = format!("{n}\n").repeat(200);
            fs::write(place.on_disk(&format!("{n}.txt")), text).unwrap();
        }
        let packs = || -> Vec<String> {
            let found = fs::read_dir(temp.path().join(".git/objects/pack")).unwrap();
            let names = found.map(|one| one.unwrap().file_name().to_string_lossy().into_owned());
            names.collect()
        };
        let work = CutShort::default();
        let same = work.clone();
        std::thread::scope(|scope| {
            let making = scope.spawn(|| {
                same.applies_here();
                make(temp.path(), Reason::RiskyCommand, 2)
            });
            while packs().is_empty() && !making.is_finished() {
                std::thread::sleep(Duration::from_millis(1));
            }
            work.stop();
            let _ = making.join().unwrap();
        });
        let left = packs();
        assert!(left.iter().any(|name| name.ends_with(".pack")), "{left:?}");
        assert!(left.iter().all(|name| !name.starts_with("tmp")), "{left:?}");
        let made = make(temp.path(), Reason::RiskyCommand, 3).unwrap();
        assert_eq!(held(&place, &made, "2999.txt"), "2999\n".repeat(200));
    }
}
