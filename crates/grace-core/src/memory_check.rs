//! The Memory check (spec §8.8, "Clearance"): what AIs wrote down for
//! themselves, compared with the project's rules and decisions, without AI.
//!
//! - [`read`] finds the memories for a project: Claude Code's auto memory,
//!   Codex's memories, and claude-mem's database. Nothing is changed.
//! - [`compare`] looks for entries that go against a rule or a decision. Only
//!   plain statements count ("Use npm."): Grace would rather miss one than
//!   raise a false alarm.
//! - [`plan_removal`] shows what taking an entry out would change, and
//!   [`remove`] does it, with a backup and Undo.
//!
//! Where each tool keeps its memory, and the sources for it, are in
//! `docs/plans/m7-memory-quick.md`. All text that leaves this module is
//! redacted.

use crate::changes::{self, Change, Structural, Write};
use crate::checks::{self, Call, CheckKind, Compiled, OrderState};
use crate::discover::DiscoveryEnv;
use crate::files;
use crate::fingerprint::fnv1a64;
use crate::keep::Keep;
use crate::paths;
use crate::redact::Redactor;
use crate::store::Store;
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

/// A memory file bigger than this isn't read.
const MAX_BYTES: u64 = 1024 * 1024;
/// How many of claude-mem's newest rows to read for a project.
const MAX_ROWS: i64 = 500;
/// Claude Code shortens a longer folder name and adds a hash Grace can't tell.
const MAX_FOLDER_NAME: usize = 200;
const QUOTE_CHARS: usize = 160;

/// The folders that hold the memories.
#[derive(Debug, Clone)]
pub struct Places {
    pub home: PathBuf,
    pub claude_home: PathBuf,
    pub codex_home: PathBuf,
    /// `~/.claude-mem`, unless `CLAUDE_MEM_DATA_DIR` moved it.
    pub claude_mem_home: PathBuf,
    /// Whose memories to read.
    pub sources: Vec<Source>,
}

impl Places {
    pub fn new(env: &DiscoveryEnv) -> Places {
        Places {
            home: env.home.clone(),
            claude_home: env.claude_home.clone(),
            codex_home: env.codex_home.clone(),
            claude_mem_home: paths::claude_mem_home(&env.home),
            sources: Source::ALL.to_vec(),
        }
    }
}

/// Who wrote the memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    ClaudeCode,
    Codex,
    ClaudeMem,
}

impl Source {
    pub const ALL: [Source; 3] = [Source::ClaudeCode, Source::Codex, Source::ClaudeMem];

    pub fn display_name(self) -> &'static str {
        match self {
            Source::ClaudeCode => "Claude Code",
            Source::Codex => "Codex",
            Source::ClaudeMem => "claude-mem",
        }
    }
}

/// One thing an AI wrote down.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// The same for as long as the entry reads the same, wherever it moves in
    /// its file.
    pub key: String,
    pub source: Source,
    pub path: String,
    /// Its first and last line, counted from 1; `None` for a database row.
    pub lines: Option<(usize, usize)>,
    /// claude-mem's ID for the row.
    pub row: Option<i64>,
    /// Redacted.
    pub text: String,
    /// When the AI says it wrote it.
    pub written_at: Option<String>,
    /// Kept where other projects' memories are too, so it may not be meant
    /// for this one.
    pub shared: bool,
    #[serde(skip)]
    spot: Spot,
}

/// What Grace needs to compare an entry and take it out. Holds text as it was
/// written, so it's never shown.
#[derive(Clone, Default)]
struct Spot {
    /// What it says, each with its line.
    units: Vec<Unit>,
    /// Its bytes in the file; `None` for a database row.
    bytes: Option<Range<usize>>,
    /// It's a memory with a file of its own.
    whole_file: bool,
    /// The memory file that a line in the index leads to.
    link: Option<String>,
}

impl std::fmt::Debug for Spot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Spot({:?})", self.bytes)
    }
}

#[derive(Clone)]
struct Unit {
    line: Option<usize>,
    text: String,
}

/// A memory Grace didn't read, and why, in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unread {
    pub path: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Memories {
    pub entries: Vec<Entry>,
    pub unread: Vec<Unread>,
    /// How many entries read the same, so each gets a key of its own.
    #[serde(skip)]
    alike: HashMap<String, usize>,
}

impl Memories {
    fn skip(&mut self, path: &Path, why: &str) {
        self.unread.push(Unread {
            path: path.display().to_string(),
            why: why.to_string(),
        });
    }

    fn add(&mut self, mut entry: Entry) {
        let what = format!("{:?}\n{}\n{}", entry.source, entry.path, entry.text);
        let base = fnv1a64(what.as_bytes());
        let alike = self.alike.entry(base.clone()).or_default();
        *alike += 1;
        entry.key = format!("{base}-{alike}");
        self.entries.push(entry);
    }
}

// Finding and reading the memories.

/// Every memory the AIs keep for `project`. What can't be read is named, and
/// never stops the rest.
pub fn read(places: &Places, project: &Path) -> Memories {
    let mut out = Memories::default();
    for source in &places.sources {
        match source {
            Source::ClaudeCode => read_claude(&mut out, places, project),
            Source::Codex => read_codex(&mut out, places, project),
            Source::ClaudeMem => read_claude_mem(&mut out, places, project),
        }
    }
    out
}

/// The entries whose key isn't in `seen`.
pub fn new_entries<'a>(entries: &'a [Entry], seen: &BTreeSet<String>) -> Vec<&'a Entry> {
    let new = entries.iter().filter(|entry| !seen.contains(&entry.key));
    new.collect()
}

/// One of Claude Code's settings, from a file that may not be there.
fn claude_setting(folder: &Path, file: &str, name: &str) -> Option<Value> {
    let text = files::readable(&folder.join(file))?;
    let mut settings: Value = serde_json::from_str(&text).ok()?;
    settings.get_mut(name).map(Value::take)
}

fn read_claude(out: &mut Memories, places: &Places, project: &Path) {
    let root = repository(project);
    let of_project = |name: &str| {
        let folders = [project.join(".claude"), root.join(".claude")];
        folders.iter().find_map(|folder| {
            claude_setting(folder, "settings.local.json", name)
                .or_else(|| claude_setting(folder, "settings.json", name))
        })
    };
    let of_person = |name: &str| claude_setting(&places.claude_home, "settings.json", name);
    let on = of_project("autoMemoryEnabled").or_else(|| of_person("autoMemoryEnabled"));
    if on == Some(Value::Bool(false)) {
        return;
    }
    if of_project("autoMemoryDirectory").is_some() {
        // A cloned repository could name any folder on the computer.
        out.skip(
            &project.join(".claude"),
            "This project's own settings choose where Claude Code keeps its memory, so Grace didn't look there.",
        );
        return;
    }
    let (folder, shared) = match of_person("autoMemoryDirectory") {
        Some(Value::String(chosen)) => match chosen.strip_prefix("~/") {
            Some(rest) => (places.home.join(rest), true),
            None if Path::new(&chosen).is_absolute() => (PathBuf::from(chosen), true),
            None => return,
        },
        _ => {
            let name = claude_folder_name(&root.to_string_lossy());
            if name.len() > MAX_FOLDER_NAME {
                out.skip(
                    &root,
                    "This folder's path is too long for Grace to find Claude Code's memory for it.",
                );
                return;
            }
            let folder = places.claude_home.join("projects").join(name);
            (folder.join("memory"), false)
        }
    };
    let Ok(listed) = fs::read_dir(&folder) else {
        return;
    };
    let mut files: Vec<PathBuf> = listed
        .flatten()
        .map(|file| file.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .collect();
    files.sort();
    for path in files {
        let Some(text) = read_text(out, &folder, &path) else {
            continue;
        };
        let file = File {
            source: Source::ClaudeCode,
            path: &path,
            text: &text,
        };
        match file.memory(shared) {
            Some(entry) => out.add(entry),
            None => file.blocks(0..text.len(), shared, |_| true, out),
        }
    }
}

/// The folder whose name Claude Code's memory goes by: the repository's, which
/// all its worktrees share, or the project's own outside Git.
pub(crate) fn repository(project: &Path) -> PathBuf {
    for folder in project.ancestors() {
        let git = folder.join(".git");
        if git.is_dir() {
            return folder.to_path_buf();
        }
        let Ok(text) = fs::read_to_string(&git) else {
            continue;
        };
        // A worktree's `.git` is a file that leads to the main repository.
        let main = text.trim().strip_prefix("gitdir:").and_then(|to| {
            let to = Path::new(to.trim());
            let worktrees = to.parent().filter(|dir| dir.ends_with(".git/worktrees"))?;
            Some(worktrees.parent()?.parent()?.to_path_buf())
        });
        return main
            .filter(|main| main.is_absolute())
            .unwrap_or_else(|| folder.to_path_buf());
    }
    project.to_path_buf()
}

/// "Your working directory path with non-alphanumeric characters replaced by
/// `-`", counted as JavaScript does.
fn claude_folder_name(path: &str) -> String {
    path.encode_utf16()
        .map(|unit| match u8::try_from(unit) {
            Ok(byte) if byte.is_ascii_alphanumeric() => char::from(byte),
            _ => '-',
        })
        .collect()
}

static APPLIES_TO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^applies_to:\s*cwd\s*=\s*([^;]+)").unwrap());

fn read_codex(out: &mut Memories, places: &Places, project: &Path) {
    let here = project.to_string_lossy();
    let for_all = |headings: &[String]| {
        let top = headings.first().map(String::as_str);
        matches!(
            top,
            Some("User preferences" | "User Profile" | "General Tips")
        )
    };
    for version in ["memories", "memories_v2"] {
        let folder = places.codex_home.join(version);
        for name in ["MEMORY.md", "memory_summary.md"] {
            let path = folder.join(name);
            if fs::symlink_metadata(&path).is_err() {
                continue;
            }
            let Some(text) = read_text(out, &folder, &path) else {
                continue;
            };
            let file = File {
                source: Source::Codex,
                path: &path,
                text: &text,
            };
            if name == "memory_summary.md" {
                file.blocks(0..text.len(), true, for_all, out);
                continue;
            }
            for group in task_groups(&text) {
                let folder = text[group.clone()]
                    .lines()
                    .find_map(|line| APPLIES_TO.captures(line));
                let ours = folder.is_some_and(|found| {
                    let folder = found[1].trim().trim_matches('`');
                    paths::relative_to(folder, &here).is_some()
                });
                if ours {
                    let listed = |headings: &[String]| {
                        !headings
                            .iter()
                            .any(|h| matches!(h.as_str(), "rollout_summary_files" | "keywords"))
                    };
                    file.blocks(group, false, listed, out);
                }
            }
        }
    }
}

/// Where each `# Task Group` starts and ends.
fn task_groups(text: &str) -> Vec<Range<usize>> {
    let mut starts = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        if line.starts_with("# Task Group") {
            starts.push(at);
        }
        at += line.len();
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    starts.iter().zip(ends).map(|(a, b)| *a..b).collect()
}

fn read_claude_mem(out: &mut Memories, places: &Places, project: &Path) {
    let path = places.claude_mem_home.join("claude-mem.db");
    let Some(name) = project.file_name().filter(|_| path.is_file()) else {
        return;
    };
    match claude_mem_rows(&path, &name.to_string_lossy()) {
        Ok(rows) => {
            for row in rows {
                out.add(row);
            }
        }
        Err(_) => out.skip(&path, "Grace couldn't read claude-mem's database."),
    }
}

fn claude_mem_rows(path: &Path, project: &str) -> Result<Vec<Entry>> {
    let db = open_read_only(path)?;
    let mut columns = BTreeSet::new();
    let mut info = db.prepare("SELECT name FROM pragma_table_info('observations')")?;
    for name in info.query_map([], |row| row.get::<_, String>(0))? {
        columns.insert(name?);
    }
    let column = |name: &str| match columns.contains(name) {
        true => format!("CAST({name} AS TEXT)"),
        false => "NULL".to_string(),
    };
    let mut statement = db.prepare(&format!(
        "SELECT id, {}, {}, {}, {} FROM observations WHERE project = ?1 ORDER BY id DESC LIMIT ?2",
        column("title"),
        column("narrative"),
        column("facts"),
        column("created_at"),
    ))?;
    let rows = statement.query_map(rusqlite::params![project, MAX_ROWS], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            [row.get::<_, Option<String>>(1)?, row.get(2)?],
            row.get::<_, Option<String>>(3)?,
            row.get::<_, Option<String>>(4)?,
        ))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        let (id, texts, facts, written_at) = row?;
        let mut says: Vec<String> = texts.into_iter().flatten().collect();
        let facts = facts.unwrap_or_default();
        match serde_json::from_str::<Vec<String>>(&facts) {
            Ok(facts) => says.extend(facts),
            Err(_) => says.extend(facts.lines().map(String::from)),
        }
        says.retain(|text| !text.trim().is_empty());
        entries.push(Entry {
            key: String::new(),
            source: Source::ClaudeMem,
            path: path.display().to_string(),
            lines: None,
            row: Some(id),
            text: redacted(&says.join("\n")),
            written_at,
            shared: true,
            spot: Spot {
                units: says
                    .into_iter()
                    .map(|text| Unit { line: None, text })
                    .collect(),
                ..Spot::default()
            },
        });
    }
    Ok(entries)
}

/// Opens a database without changing anything. SQLite makes helper files
/// beside one in WAL mode even to read it, unless it's told that nobody is
/// writing; then the log file isn't there.
fn open_read_only(path: &Path) -> Result<Connection> {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = if Path::new(&log).exists() {
        Connection::open_with_flags(path, flags)?
    } else {
        let mut uri = String::from("file://");
        let plain = paths::forward_slashes(&path.to_string_lossy());
        if !plain.starts_with('/') {
            uri.push('/');
        }
        for byte in plain.bytes() {
            match byte {
                b'%' | b'?' | b'#' | b' ' => uri.push_str(&format!("%{byte:02X}")),
                byte if byte.is_ascii() => uri.push(char::from(byte)),
                byte => uri.push_str(&format!("%{byte:02X}")),
            }
        }
        uri.push_str("?immutable=1");
        Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI)?
    };
    db.busy_timeout(Duration::from_secs(1))?;
    Ok(db)
}

/// A memory file's text. One that leads out of its folder, is too big or
/// isn't text is named instead, and a login file is never opened (R8).
fn read_text(out: &mut Memories, folder: &Path, path: &Path) -> Option<String> {
    let real = (fs::canonicalize(path), fs::canonicalize(folder));
    let (Ok(real), Ok(folder)) = real else {
        out.skip(path, "Grace couldn't open this file.");
        return None;
    };
    if real.parent() != Some(&folder) || paths::is_credential_file(&real) {
        out.skip(path, "This leads to a file outside the memory folder.");
        return None;
    }
    match fs::metadata(&real) {
        Ok(meta) if !meta.is_file() => return None,
        Ok(meta) if meta.len() > MAX_BYTES => {
            out.skip(path, "This file is too big to be a note.");
            return None;
        }
        _ => {}
    }
    let text = fs::read_to_string(&real).ok();
    if text.is_none() {
        out.skip(path, "Grace couldn't read this file as text.");
    }
    text
}

fn redacted(text: &str) -> String {
    Redactor::default().redact(text).into_owned()
}

// Taking a file apart.

static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(#{1,6})\s+(.*)$").unwrap());
static ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\s*)(?:[-*+]|[0-9]+[.)])\s+(.*)$").unwrap());
static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\]\((?:\./)?([^()/\\]+\.md)\)").unwrap());
/// A heading or a label over things not to do, or no longer true.
static AGAINST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:don['’]?ts?|not?|never|avoid|mistakes?|wrong|bad|fail(?:s|ed|ures?)?|rejected|alternatives?|problems?|bugs?|outdated|old|deprecated|obsolete|legacy|history|past|previous(?:ly)?|former(?:ly)?|anti)\b",
    )
    .unwrap()
});

struct File<'a> {
    source: Source,
    path: &'a Path,
    text: &'a str,
}

/// A paragraph or a list item, while its lines are read.
struct Block {
    bytes: Range<usize>,
    lines: (usize, usize),
    /// How far a list item is indented; its own sub-items go with it.
    indent: Option<usize>,
    says: String,
    counts: bool,
}

impl File<'_> {
    fn entry(&self, block: Range<usize>, lines: (usize, usize), shared: bool) -> Entry {
        let text = self.text[block.clone()].trim_end().replace("\r\n", "\n");
        Entry {
            key: String::new(),
            source: self.source,
            path: self.path.display().to_string(),
            lines: Some(lines),
            row: None,
            text: redacted(&text),
            written_at: None,
            shared,
            spot: Spot {
                bytes: Some(block),
                ..Spot::default()
            },
        }
    }

    /// The file as one memory, when it starts the way Claude Code starts one.
    fn memory(&self, shared: bool) -> Option<Entry> {
        let mut lines = self.text.split_inclusive('\n');
        let first = lines.next()?;
        if first.trim_start_matches('\u{feff}').trim_end() != "---" {
            return None;
        }
        let (mut at, mut number) = (first.len(), 1);
        let (mut written_at, mut about) = (None, None);
        loop {
            let line = lines.next()?;
            at += line.len();
            number += 1;
            if line.trim_end() == "---" {
                break;
            }
            let Some((name, value)) = line.trim().split_once(':') else {
                continue;
            };
            let value = value.trim().trim_matches(['"', '\'']);
            match name {
                "modified" => written_at = Some(redacted(value)),
                "description" => {
                    about = Some(Unit {
                        line: Some(number),
                        text: value.to_string(),
                    });
                }
                _ => {}
            }
        }
        let all = 0..self.text.len();
        let mut entry = self.entry(all.clone(), (1, self.text.lines().count()), shared);
        let mut inside = Memories::default();
        self.blocks(at..all.end, shared, |_| true, &mut inside);
        entry.written_at = written_at;
        entry.spot.whole_file = true;
        entry.spot.units.extend(about);
        for block in inside.entries {
            entry.spot.units.extend(block.spot.units);
        }
        Some(entry)
    }

    /// Adds each paragraph and list item in `part` whose headings `wanted`
    /// takes. Code, quotes and comments are left out.
    fn blocks(
        &self,
        part: Range<usize>,
        shared: bool,
        wanted: impl Fn(&[String]) -> bool,
        out: &mut Memories,
    ) {
        let mut blocks: Vec<Block> = Vec::new();
        // The paragraph or item being read, and the items it's under.
        let mut open: Option<usize> = None;
        let mut over: Vec<usize> = Vec::new();
        let mut headings: Vec<(usize, String)> = Vec::new();
        // Under "Never do these:", items deeper than this don't count.
        let mut against: Option<Option<usize>> = None;
        let (mut code, mut comment) = (false, false);
        let mut at = part.start;
        let mut number = self.text[..at].matches('\n').count();
        for raw in self.text[part].split_inclusive('\n') {
            let start = at;
            at += raw.len();
            number += 1;
            let line = raw.trim_end();
            let inner = line.trim_start();
            let deep = line.len() - inner.len();
            let fence = inner.starts_with("```") || inner.starts_with("~~~");
            let note = inner.starts_with("<!--");
            if fence || code || comment || note || inner.starts_with('>') {
                if fence && !comment {
                    code = !code;
                } else if !code && (comment || note) {
                    comment = !line.contains("-->");
                }
                open = None;
                // What's indented under an item goes with the item.
                if !inner.is_empty() {
                    over.retain(|one| blocks[*one].indent < Some(deep));
                }
                grow(&mut blocks, &over, at, number);
                continue;
            }
            if inner.is_empty() {
                open = None;
                over.clear();
                continue;
            }
            if let Some(found) = HEADING.captures(line) {
                open = None;
                over.clear();
                let level = found[1].len();
                headings.retain(|(above, _)| *above < level);
                headings.push((level, found[2].trim().to_string()));
                against = None;
                continue;
            }
            let item = ITEM.captures(line);
            if item.is_none()
                && let Some(open) = open
            {
                let block = &mut blocks[open];
                block.says.push(' ');
                block.says.push_str(inner);
                grow(&mut blocks, &[open], at, number);
                grow(&mut blocks, &over, at, number);
                continue;
            }
            let (indent, says) = match &item {
                Some(found) => (Some(found[1].len()), found[2].to_string()),
                None => (None, inner.to_string()),
            };
            over.retain(|one| blocks[*one].indent < Some(deep));
            grow(&mut blocks, &over, at, number);
            against = against.filter(|above| indent.is_some() && indent > *above);
            let names: Vec<String> = headings.iter().map(|(_, name)| name.clone()).collect();
            let counts = wanted(&names)
                && against.is_none()
                && !names.iter().any(|name| AGAINST.is_match(name));
            if against.is_none() && says.ends_with(':') && AGAINST.is_match(&says) {
                against = Some(indent);
            }
            open = Some(blocks.len());
            if indent.is_some() {
                over.push(blocks.len());
            }
            blocks.push(Block {
                bytes: start..at,
                lines: (number, number),
                indent,
                says,
                counts,
            });
        }
        for block in blocks {
            let mut entry = self.entry(block.bytes, block.lines, shared);
            let links: Vec<_> = LINK.captures_iter(&block.says).collect();
            if let [link] = links.as_slice() {
                entry.spot.link = Some(link[1].to_string());
            }
            if block.counts {
                entry.spot.units.push(Unit {
                    line: Some(block.lines.0),
                    text: block.says,
                });
            }
            out.add(entry);
        }
    }
}

/// Lets these blocks reach to `end`, on line `number`.
fn grow(blocks: &mut [Block], which: &[usize], end: usize, number: usize) {
    for one in which {
        blocks[*one].bytes.end = end;
        blocks[*one].lines.1 = number;
    }
}

// Understanding what a line says.

/// What a statement is about: a tool, a style or a command, in lower case.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Thing {
    words: String,
    /// The command as written, when it's one.
    command: Option<String>,
}

impl Thing {
    /// Whether saying something about this says it about `other` too: `npm`
    /// takes in `npm install`.
    fn covers(&self, other: &Thing) -> bool {
        self.words == other.words
            || other.command.is_some()
                && other
                    .words
                    .strip_prefix(&self.words)
                    .is_some_and(|rest| rest.starts_with(' '))
    }

    /// Its place in [`RIVALS`]: the group and the name.
    fn rival(&self) -> Option<(usize, &'static str)> {
        let first = self.words.split(' ').next().unwrap_or_default();
        RIVALS.iter().enumerate().find_map(|(group, names)| {
            let name = names.iter().find(|name| {
                self.words == **name || group == 0 && self.command.is_some() && first == **name
            })?;
            Some((group, *name))
        })
    }
}

/// Things a project picks one of. Package managers come first: a command of
/// theirs counts too. Short on purpose: bun isn't here, since a project can
/// use it only to run things.
const RIVALS: [&[&str]; 6] = [
    &["npm", "pnpm", "yarn"],
    &["postgresql", "mysql", "mariadb", "sqlite", "mongodb"],
    &["jest", "vitest", "mocha"],
    &["tabs", "spaces"],
    &["single quotes", "double quotes"],
    &["poetry", "pipenv", "conda"],
];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Says {
    Use(Thing),
    Avoid(Thing),
    /// Edit files there.
    Edit(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Statement {
    says: Says,
    /// It only holds in some cases ("for the docs").
    partly: bool,
}

/// Who and how, before the verb: "The user prefers to", "Always".
const LEAD: &str = r"(?:(?:always|please|just|only|instead|also|still|remember to|make sure to)\s+)*(?:(?:the user|user|we|i|you|claude|codex|(?:this |the )?(?:project|repo|repository|codebase|team))\s+)?(?:(?:always|only|now|strongly|should|must|prefers? to|likes? to|wants? (?:(?:you|me|us|claude|codex) )?to)\s+)*";

fn pattern(text: &str) -> Regex {
    Regex::new(&format!("(?i)^(?:{})", text.replace("LEAD", LEAD))).expect("pattern is valid")
}

static USE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"LEAD(?:use|uses|prefers?|switch(?:ed)? to|go with|stick (?:to|with)|installs? with)\s+(.+)$",
    )
});
static RUN: LazyLock<Regex> = LazyLock::new(|| pattern(r"LEADruns?\s+(.+)$"));
static AVOID: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"LEAD(?:never|not|no|avoids?|(?:do|does|should|must|can)(?:n't| not))\s+(?:(?:use|uses|using|run|running|install|installing|prefer)\s+)?(.+)$",
    )
});
static EDIT: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"LEAD(?:edit|change|modify)\s+(?:the\s+)?(?:files?\s+(?:in|under|inside)\s+)?(?:the\s+)?(\S+)",
    )
});
const KIND: &str = r"(?:package manager|database|db|test runner|test framework|indentation)";
static KIND_IS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(&format!(
        r"(?:(?:the|our|preferred|default)\s+)*{KIND}(?:\s+is|\s*:)\s+(.+)$"
    ))
});
static IS_KIND: LazyLock<Regex> =
    LazyLock::new(|| pattern(&format!(r"(.+?)\s+is\s+(?:the|our)\s+{KIND}$")));

/// Words that make a memory's statement uncertain, past or not meant.
static UNSURE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:if|unless|until|except|was|were|used to|no longer|deprecated|outdated|obsolete|previously|formerly|before|mistakes?|wrong|example|maybe|might|could|consider|tried|asked|whether|todo)\b|[?]|~~|^\[[ x]\]",
    )
    .unwrap()
});
static CODE_OR_QUOTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new("`([^`]+)`|\"[^\"]*\"|“[^”]*”").unwrap());
static RULE_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[[RD][0-9]+\]\s*").unwrap());
static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:\s*\[[^\[\]]*\])+$").unwrap());
static LABEL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:\[([^\]]+)\]\([^)]*\)\s*[—–:-]*\s*|\*\*(.+?)\*\*\s*[—–:-]*\s*|(important|note|remember|rule|preference|decision|tip|feedback|workflow|convention|packages?|dependencies|tooling|setup)\s*:\s*)(.*)$",
    )
    .unwrap()
});
static SENTENCE_END: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[.!;]+(?:\s+|$)").unwrap());
static PART_END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i),\s+|\s+(?:and|but|then)\s+|\s+[—–-]\s+|\s*[()]\s*").unwrap()
});
/// What can follow the thing. The first group holds always, the second names
/// what not to use, and the third means it holds in some cases.
static AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\s+(?:(as|because|since|everywhere|always|here|only|exclusively|across|throughout)|(instead of|rather than|over|not)|(for|in|on|when|while|with|to|after|at|by|from|during|where|via|directly|under))\b",
    )
    .unwrap()
});

/// Marks where code was in a sentence, so its words aren't read as prose.
const CODE: char = '\u{e000}';
const QUOTE: char = '\u{e001}';

/// The plain statements in `text`. A memory's are left out as a whole when
/// any of it is unsure; a rule's, sentence by sentence.
fn statements(text: &str, memory: bool) -> Vec<Statement> {
    let text = text.trim().replace('’', "'");
    let text = RULE_ID.replace(&text, "");
    let mut code: Vec<String> = Vec::new();
    let mut text = CODE_OR_QUOTE
        .replace_all(&text, |found: &regex::Captures| match found.get(1) {
            Some(inner) => {
                code.push(inner.as_str().trim().to_string());
                format!("{CODE}{}{CODE}", code.len() - 1)
            }
            None => QUOTE.to_string(),
        })
        .into_owned();
    if memory && UNSURE.is_match(&text) {
        return Vec::new();
    }
    let mut partly = false;
    // Codex writes "when …, the user said … -> what to do".
    if let Some((_, after)) = text.rsplit_once("->").or_else(|| text.rsplit_once('→')) {
        text = after.trim().to_string();
        partly = true;
    }
    text = TAGS.replace(&text, "").into_owned();
    while let Some(found) = LABEL.captures(&text) {
        let label = [1, 2, 3].iter().find_map(|n| found.get(*n));
        if label.is_some_and(|label| AGAINST.is_match(label.as_str())) {
            return Vec::new();
        }
        // "**Use npm.**" is all there is, not a label.
        text = match (found[4].is_empty(), found.get(2)) {
            (true, Some(bold)) => bold.as_str().to_string(),
            _ => found[4].to_string(),
        };
    }
    let text = text.replace('*', "");
    let mut out = Vec::new();
    for sentence in SENTENCE_END.split(&text) {
        if UNSURE.is_match(sentence) {
            continue;
        }
        let mut partly = partly;
        for (n, part) in PART_END.split(sentence.trim()).enumerate() {
            let found = part_says(part.trim(), &code, partly);
            if n == 0 && found.is_empty() {
                // "For the docs, use npm" holds there. After any other start,
                // what follows could mean anything.
                let start = part.trim().split(' ').next().unwrap_or_default();
                match start.to_lowercase().as_str() {
                    "for" | "in" | "on" | "to" => partly = true,
                    _ => break,
                }
            }
            out.extend(found);
        }
    }
    out
}

/// What one part of a sentence says.
fn part_says(part: &str, code: &[String], partly: bool) -> Vec<Statement> {
    let mut out = Vec::new();
    let mut add = |says: Says, partly: bool| out.push(Statement { says, partly });
    let object = |pattern: &Regex| Some(pattern.captures(part)?.get(1)?.as_str().to_string());
    if let Some(place) = object(&EDIT) {
        let place = plain(&place, code).trim_end_matches([',', ':']).to_string();
        if place.contains('/') {
            add(Says::Edit(place), partly);
        }
        return out;
    }
    let (rest, run, avoid) = if let Some(rest) = object(&AVOID) {
        (rest, false, true)
    } else if let Some(rest) = object(&RUN) {
        (rest, true, false)
    } else if let Some(rest) = [&*USE, &*KIND_IS, &*IS_KIND].into_iter().find_map(object) {
        (rest, false, false)
    } else {
        return out;
    };
    let (things, after) = match AFTER.captures(&rest) {
        Some(found) => {
            let whole = found.get(0).expect("group 0 is always there");
            (&rest[..whole.start()], Some((found, whole.end())))
        }
        None => (rest.as_str(), None),
    };
    let mut partly = partly;
    if let Some((found, end)) = &after {
        partly |= found.get(3).is_some();
        if found.get(2).is_some() && !avoid {
            let other = rest[*end..].trim();
            let (other, case) = match AFTER.find(other) {
                Some(more) => (&other[..more.start()], true),
                None => (other, false),
            };
            if let Some(thing) = thing(other, code, false) {
                add(Says::Avoid(thing), case);
            }
        }
    }
    for words in things.split(" or ") {
        if let Some(thing) = thing(words, code, run) {
            let says = match avoid {
                true => Says::Avoid(thing),
                false => Says::Use(thing),
            };
            add(says, partly);
        }
    }
    out
}

/// `text` with its code put back.
fn plain(text: &str, code: &[String]) -> String {
    let mut out = text.to_string();
    for (n, code) in code.iter().enumerate() {
        out = out.replace(&format!("{CODE}{n}{CODE}"), code);
    }
    out
}

/// The thing that `words` name, or `None` when they're too long or too vague
/// to be one.
fn thing(words: &str, code: &[String], run: bool) -> Option<Thing> {
    let words = words.trim();
    if words.contains(QUOTE) {
        return None;
    }
    let is_code = words.starts_with(CODE)
        && words.ends_with(CODE)
        && words.chars().filter(|c| *c == CODE).count() == 2;
    if !is_code && words.contains(CODE) {
        return None;
    }
    let full = plain(words, code);
    let mut name = full
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if !is_code && !run {
        for start in ["the ", "a ", "an ", "any ", "only ", "either "] {
            name = name.strip_prefix(start).map_or(name.clone(), String::from);
        }
        if name.split(' ').count() > 4 {
            return None;
        }
    }
    if name == "postgres" {
        name = "postgresql".into();
    }
    let vague = matches!(
        name.as_str(),
        "" | "it" | "this" | "that" | "them" | "these" | "those" | "one" | "both" | "all"
    );
    (!vague).then(|| Thing {
        words: name,
        command: (is_code || run).then_some(full),
    })
}

// Comparing.

/// How sure Grace is that a memory goes against a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Sureness {
    /// It says the opposite, in so many words.
    Sure,
    /// It very probably does, but there's a condition or a conclusion in it.
    Likely,
}

/// Where something is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cite {
    pub path: String,
    pub line: Option<usize>,
    /// For claude-mem, the row's ID instead of a line.
    pub row: Option<i64>,
}

/// A memory that goes against a rule or a decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The entry's key, for [`plan_removal`].
    pub key: String,
    pub source: Source,
    /// A rule's ID, or a decision's.
    pub rule_id: String,
    pub sureness: Sureness,
    /// What both say, in one sentence.
    pub summary: String,
    /// The memory's own words, redacted and shortened.
    pub says: String,
    /// The rule's.
    pub rule_says: String,
    /// Why Grace thinks so, and why she isn't surer.
    pub because: String,
    pub memory: Cite,
    pub rule: Cite,
    /// Whether Grace can take the entry out herself.
    pub can_take_out: bool,
}

/// A rule or a decision, understood.
struct Guide {
    id: String,
    text: String,
    statements: Vec<Statement>,
    /// It covers some files only.
    partly: bool,
    check: Option<Compiled>,
}

impl Guide {
    fn new(id: &str, text: &str, check: Option<&CheckKind>, applies_to: &[String]) -> Guide {
        let kind = check.cloned().or_else(|| checks::suggest(text));
        let check = kind.and_then(|kind| {
            let check = checks::Check { kind, block: false };
            Compiled::new(&check, &[]).ok()
        });
        let everywhere = |glob: &String| matches!(glob.as_str(), "**" | "**/*" | "*");
        Guide {
            id: id.to_string(),
            text: text.to_string(),
            statements: statements(text, false),
            partly: !applies_to.is_empty() && !applies_to.iter().any(everywhere),
            check,
        }
    }

    /// Whether it says the same as the memory, in any case.
    fn agrees(&self, memory: &Statement) -> bool {
        self.statements
            .iter()
            .any(|own| match (&own.says, &memory.says) {
                (Says::Use(own), Says::Use(memory)) => own.covers(memory) || memory.covers(own),
                (Says::Avoid(own), Says::Avoid(memory)) => own.covers(memory),
                _ => false,
            })
    }

    /// Why the memory goes against it, and how surely by the words alone.
    fn against(&self, memory: &Statement, project: &Path) -> Option<(Sureness, String)> {
        let id = &self.id;
        for own in self.statements.iter().filter(|own| !own.partly) {
            match (&own.says, &memory.says) {
                (Says::Avoid(own), Says::Use(memory)) if own.covers(memory) => {
                    let why = format!("It says to use what {id} says not to.");
                    return Some((Sureness::Sure, why));
                }
                (Says::Use(own), Says::Avoid(memory)) if memory.words == own.words => {
                    let why = format!("It says not to use what {id} asks for.");
                    return Some((Sureness::Sure, why));
                }
                _ => {}
            }
        }
        match &memory.says {
            Says::Use(thing) => {
                let breaks = thing.command.as_ref().and_then(|command| {
                    let input = json!({ "command": command });
                    let call = Call {
                        tool: "Bash",
                        input: &input,
                    };
                    let check = self.check.as_ref()?;
                    // Order checks need to know what ran before.
                    check.check(&call, project, &mut OrderState { first_seen: true })
                });
                if breaks.is_some() {
                    let why = format!("It gives a command that breaks {id}.");
                    return Some((Sureness::Sure, why));
                }
                if memory.partly {
                    return None;
                }
                let (group, name) = thing.rival()?;
                self.statements.iter().find_map(|own| match &own.says {
                    Says::Use(own_thing) if !own.partly => {
                        let (own_group, own_name) = own_thing.rival()?;
                        (own_group == group && own_name != name).then(|| {
                            let why =
                                format!("{id} asks for {own_name}, and {name} does the same job.");
                            (Sureness::Likely, why)
                        })
                    }
                    _ => None,
                })
            }
            Says::Edit(place) => {
                let check = self.check.as_ref()?;
                let folder = format!("{}/x", place.trim_end_matches('/'));
                let found = [place, &folder].into_iter().any(|path| {
                    let input = json!({ "file_path": path });
                    let call = Call {
                        tool: "Edit",
                        input: &input,
                    };
                    check
                        .check(&call, project, &mut OrderState::default())
                        .is_some()
                });
                found.then(|| {
                    let why = format!("It says to edit files that {id} protects.");
                    (Sureness::Likely, why)
                })
            }
            Says::Avoid(_) => None,
        }
    }
}

/// The entries that go against a rule or a decision in `keep`, the surest
/// first. At most one finding for an entry and a rule.
pub fn compare(entries: &[Entry], keep: &Keep, project: &Path) -> Result<Vec<Finding>> {
    let mut guides: Vec<Guide> = Vec::new();
    for rule in keep.rules()? {
        let check = rule.check.as_ref().map(|check| &check.kind);
        guides.push(Guide::new(&rule.id, &rule.text, check, &rule.applies_to));
    }
    for decision in keep.decisions()? {
        guides.push(Guide::new(&decision.id, &decision.text, None, &[]));
    }
    let keep_text = keep.to_text();
    let mut findings = Vec::new();
    for entry in entries {
        findings.extend(compare_entry(entry, &guides, keep, &keep_text, project));
    }
    // A line in the index and the memory it leads to are one thing to fix.
    let linked: HashMap<&str, String> = entries
        .iter()
        .filter_map(|entry| {
            let link = entry.spot.link.as_ref()?;
            let file = Path::new(&entry.path).with_file_name(link);
            Some((entry.key.as_str(), file.display().to_string()))
        })
        .collect();
    let found: BTreeSet<(String, String)> = findings
        .iter()
        .map(|one| (one.memory.path.clone(), one.rule_id.clone()))
        .collect();
    findings.retain(|one| {
        !linked
            .get(one.key.as_str())
            .is_some_and(|file| found.contains(&(file.clone(), one.rule_id.clone())))
    });
    findings.sort_by_key(|one| one.sureness);
    Ok(findings)
}

fn compare_entry(
    entry: &Entry,
    guides: &[Guide],
    keep: &Keep,
    keep_text: &str,
    project: &Path,
) -> Vec<Finding> {
    let says: Vec<(&Unit, Statement)> = entry
        .spot
        .units
        .iter()
        .flat_map(|unit| {
            let found = statements(&unit.text, true).into_iter();
            found.map(move |statement| (unit, statement))
        })
        .collect();
    let mut best: Vec<(usize, Finding)> = Vec::new();
    for (unit, statement) in &says {
        // An entry that says both, or that another rule backs, is no alarm.
        let both = says
            .iter()
            .any(|(_, other)| match (&statement.says, &other.says) {
                (Says::Use(a), Says::Avoid(b)) => b.covers(a),
                (Says::Avoid(a), Says::Use(b)) => a.covers(b),
                _ => false,
            });
        if both || guides.iter().any(|guide| guide.agrees(statement)) {
            continue;
        }
        for (n, guide) in guides.iter().enumerate() {
            let Some((mut sureness, mut because)) = guide.against(statement, project) else {
                continue;
            };
            let doubts = [
                (statement.partly, "It may hold in some cases only."),
                (
                    guide.partly,
                    "The rule covers some of the project's files only.",
                ),
                (
                    entry.shared,
                    "It's kept with other projects' memories, so it may not be meant for this one.",
                ),
            ];
            for (_, doubt) in doubts.iter().filter(|(holds, _)| *holds) {
                sureness = Sureness::Likely;
                because = format!("{because} {doubt}");
            }
            let known = best.iter().position(|(rule, _)| *rule == n);
            if known.is_some_and(|known| best[known].1.sureness <= sureness) {
                continue;
            }
            let finding = Finding {
                key: entry.key.clone(),
                source: entry.source,
                rule_id: guide.id.clone(),
                sureness,
                summary: format!(
                    "{}'s memory says “{}”, but {} says “{}”",
                    entry.source.display_name(),
                    quote(&unit.text),
                    guide.id,
                    quote(&guide.text)
                ),
                says: quote(&unit.text),
                rule_says: quote(&guide.text),
                because,
                memory: Cite {
                    path: entry.path.clone(),
                    line: unit.line,
                    row: entry.row,
                },
                rule: Cite {
                    path: keep.path().display().to_string(),
                    line: id_line(keep_text, &guide.id),
                    row: None,
                },
                can_take_out: entry.spot.bytes.is_some(),
            };
            match known {
                Some(known) => best[known].1 = finding,
                None => best.push((n, finding)),
            }
        }
    }
    best.into_iter().map(|(_, finding)| finding).collect()
}

/// On one line, redacted before it's cut, so no half of a secret is left.
fn quote(text: &str) -> String {
    let line = crate::redact::one_line(&redacted(text));
    crate::redact::truncate_chars(&line, QUOTE_CHARS)
}

/// The line in keep.toml that holds a rule's ID.
fn id_line(text: &str, id: &str) -> Option<usize> {
    let found = text.lines().position(|line| {
        line.split_once('=').is_some_and(|(name, value)| {
            let value = value.split('#').next().unwrap_or_default().trim();
            name.trim() == "id" && value.trim_matches(['"', '\'']) == id
        })
    });
    found.map(|line| line + 1)
}

// Taking an entry out.

/// What taking an entry out would change, as shown before anything is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Removal {
    /// Stands for exactly this change to the files as they are now. Handing
    /// it to [`remove`] is the person's yes.
    pub token: String,
    pub summary: String,
    /// What goes, file by file.
    pub parts: Vec<Part>,
    /// What to know first.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub file: String,
    pub path: String,
    /// The first and last line that go.
    pub lines: (usize, usize),
    /// Redacted.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Removed {
    /// For `changes::undo_group`.
    pub group_id: i64,
    pub changes: Vec<Change>,
}

/// One file's change, with its text as it is and as it will be.
struct Cut {
    path: PathBuf,
    before: String,
    after: String,
    structural: Option<Structural>,
}

/// For another change than the one the person said yes to.
pub const CHANGED: &str = "The memory changed after Grace showed it to you, so she changed nothing. Take another look first.";

/// Shows what taking the entry `key` out would change. Writes nothing.
pub fn plan_removal(places: &Places, project: &Path, key: &str) -> Result<Removal> {
    Ok(build_removal(places, project, key)?.0)
}

/// Takes the entry out, as one group of changes with Undo. `agreed` is the
/// token of the plan the person said yes to; if a file changed since then,
/// nothing is written.
pub fn remove(
    store: &mut Store,
    grace_home: &Path,
    places: &Places,
    project: &Path,
    key: &str,
    agreed: &str,
) -> Result<Removed> {
    let (plan, cuts) = build_removal(places, project, key)?;
    if plan.token != agreed {
        bail!(CHANGED);
    }
    let group = changes::begin_group(store, &plan.summary)?;
    let mut written = Vec::new();
    for cut in &cuts {
        let done = fs::read(&cut.path)
            .with_context(|| format!("couldn't read {}", cut.path.display()))
            .and_then(|now| {
                if now != cut.before.as_bytes() {
                    bail!("The memory changed just now, so Grace left it as it is.");
                }
                let write = Write {
                    path: &cut.path,
                    contents: &cut.after,
                    summary: &plan.summary,
                    group: Some(group),
                    structural: cut.structural.clone(),
                };
                changes::write(store, grace_home, &write)
            });
        match done {
            Ok(change) => written.extend(change),
            Err(err) => {
                return Err(match changes::undo_group(store, grace_home, group) {
                    Ok(_) => err,
                    Err(undo) => err.context(format!(
                        "Grace couldn't put back what she had already taken out: {undo:#}"
                    )),
                });
            }
        }
    }
    Ok(Removed {
        group_id: group,
        changes: written,
    })
}

fn build_removal(places: &Places, project: &Path, key: &str) -> Result<(Removal, Vec<Cut>)> {
    let entries = read(places, project).entries;
    let entry = entries
        .iter()
        .find(|entry| entry.key == key)
        .ok_or_else(|| anyhow!("That memory isn't there any more, or it reads differently now."))?;
    if entry.source == Source::ClaudeMem {
        bail!("Grace can't change claude-mem's database. Delete this memory in claude-mem.");
    }
    let mut going = vec![entry];
    if entry.source == Source::ClaudeCode {
        let beside =
            |one: &&Entry| Path::new(&one.path).parent() == Path::new(&entry.path).parent();
        let name = Path::new(&entry.path)
            .file_name()
            .map(|name| name.to_string_lossy());
        // A memory with its own file goes with its line in the index, and the
        // other way round.
        going.extend(entries.iter().filter(beside).filter(|one| {
            let link = |from: &Entry| from.spot.link.clone();
            let file = Path::new(&one.path)
                .file_name()
                .map(|name| name.to_string_lossy());
            entry.spot.whole_file && link(one).as_deref() == name.as_deref() && one.key != entry.key
                || one.spot.whole_file
                    && link(entry).is_some()
                    && link(entry).as_deref() == file.as_deref()
        }));
    }
    let mut parts = Vec::new();
    let mut cuts: Vec<Cut> = Vec::new();
    going.sort_by_key(|one| {
        let start = one.spot.bytes.as_ref().map(|bytes| bytes.start);
        (
            one.path != entry.path,
            one.path.clone(),
            std::cmp::Reverse(start),
        )
    });
    for one in going {
        let path = PathBuf::from(&one.path);
        let (Some(bytes), Some(lines)) = (one.spot.bytes.clone(), one.lines) else {
            continue;
        };
        let known = cuts.iter().position(|cut| cut.path == path);
        let at = match known {
            Some(at) => at,
            None => {
                let before = fs::read_to_string(&path)
                    .with_context(|| format!("couldn't read {}", path.display()))?;
                cuts.push(Cut {
                    path: path.clone(),
                    after: before.clone(),
                    before,
                    structural: None,
                });
                cuts.len() - 1
            }
        };
        let cut = &mut cuts[at];
        // From the last to the first, so the earlier places still hold.
        let gone = cut.after.get(bytes.clone()).map(str::to_string);
        let gone = gone.filter(|gone| redacted(&gone.trim_end().replace("\r\n", "\n")) == one.text);
        let Some(gone) = gone else {
            bail!("The memory changed while Grace was reading it. Try again.");
        };
        cut.after.replace_range(bytes, "");
        let line = gone.trim_end();
        // A single line can go back even after the AI wrote more.
        cut.structural = (known.is_none() && !line.contains('\n') && redacted(line) == line)
            .then(|| Structural::AddLine(line.to_string()));
        parts.push(Part {
            file: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: one.path.clone(),
            lines,
            text: one.text.clone(),
        });
    }
    let mut all = String::new();
    for cut in &cuts {
        let (path, before, after) = (cut.path.display(), &cut.before, &cut.after);
        all.push_str(&format!("{path}\0{before}\0{after}\0"));
    }
    let app = entry.source.display_name();
    Ok((
        Removal {
            token: fnv1a64(all.as_bytes()),
            summary: format!("Take this out of {app}'s memory."),
            parts,
            note: (entry.source == Source::Codex).then(|| {
                "Codex writes its memory again from your past chats, so this may come back. If it does, tell Codex to forget it."
                    .to_string()
            }),
        },
        cuts,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_claude_codes_folder_as_documented() {
        assert_eq!(
            claude_folder_name("/home/maple/my.app_2"),
            "-home-maple-my-app-2"
        );
        assert_eq!(claude_folder_name(r"C:\dev\Moss"), "C--dev-Moss");
        assert_eq!(claude_folder_name("/café"), "-caf-");
    }

    #[test]
    fn finds_the_line_of_an_id() {
        let text = "[[rules]]\nid = \"R10\"\n\n[[rules]]\n  id = 'R1' # the first\n";
        assert_eq!(id_line(text, "R1"), Some(5));
        assert_eq!(id_line(text, "R2"), None);
    }
}
