//! Checks on rules (spec §8.1): what counts as breaking a rule, in a form
//! Grace can test without AI. A check is watched (scans find breaks later)
//! unless `block` is on; then Grace's hook also refuses the tool call first.
//!
//! - `bash_forbid`: a command (Bash or PowerShell) matching a pattern;
//! - `path_forbid`: an edit to a file matching a glob;
//! - `text_forbid`: text matching a pattern, written into a file;
//! - `require_before`: a command matching `then` with no `first` since the
//!   last one.
//!
//! Patterns are regular expressions, and they're case-sensitive. Globs match
//! paths relative to the project, with `/` between folders, and ignore case on
//! Windows.

use anyhow::{Result, anyhow, bail};
use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

/// Claude Code's tools that run commands.
pub const COMMAND_TOOLS: [&str; 2] = ["Bash", "PowerShell"];
/// Claude Code's tools that change files.
pub const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CheckKind {
    BashForbid { pattern: String },
    PathForbid { glob: String },
    TextForbid { pattern: String },
    RequireBefore { first: String, then: String },
}

impl CheckKind {
    /// The name used in `keep.toml` and the API.
    pub fn type_name(&self) -> &'static str {
        match self {
            CheckKind::BashForbid { .. } => "bash_forbid",
            CheckKind::PathForbid { .. } => "path_forbid",
            CheckKind::TextForbid { .. } => "text_forbid",
            CheckKind::RequireBefore { .. } => "require_before",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    #[serde(flatten)]
    pub kind: CheckKind,
    /// Also refuse the tool call before it runs (Grace's hook).
    #[serde(default)]
    pub block: bool,
}

/// A tool call as the model sent it.
#[derive(Debug, Clone, Copy)]
pub struct Call<'a> {
    pub tool: &'a str,
    pub input: &'a Value,
}

/// What broke the rule: the text that matched, or the project-relative path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Matched {
    pub part: String,
}

/// For `require_before`, per session and rule: whether `first` ran since the
/// last `then`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderState {
    pub first_seen: bool,
}

/// A check, ready to test tool calls with.
pub struct Compiled {
    kind: Kind,
    /// For text checks: the files the rule covers (`None` is every file).
    applies_to: Option<GlobSet>,
}

enum Kind {
    Command(Regex),
    Path(GlobMatcher),
    Text(Regex),
    Order { first: Regex, then: Regex },
}

impl Compiled {
    /// Errors name the pattern that can't be used and why, in one line.
    pub fn new(check: &Check, applies_to: &[String]) -> Result<Compiled> {
        let kind = match &check.kind {
            CheckKind::BashForbid { pattern } => Kind::Command(regex(pattern)?),
            CheckKind::PathForbid { glob: text } => Kind::Path(glob(text)?.compile_matcher()),
            CheckKind::TextForbid { pattern } => Kind::Text(regex(pattern)?),
            CheckKind::RequireBefore { first, then } => Kind::Order {
                first: regex(first)?,
                then: regex(then)?,
            },
        };
        let applies_to = if applies_to.is_empty() {
            None
        } else {
            let mut set = GlobSetBuilder::new();
            for text in applies_to {
                set.add(glob(text)?);
            }
            Some(
                set.build()
                    .map_err(|err| anyhow!("`applies_to` ({})", err.kind()))?,
            )
        };
        Ok(Compiled { kind, applies_to })
    }

    /// The tools this check looks at.
    pub fn tools(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Command(_) | Kind::Order { .. } => &COMMAND_TOOLS,
            Kind::Path(_) | Kind::Text(_) => &EDIT_TOOLS,
        }
    }

    /// What in `call` breaks the rule, if anything. `project` is the folder
    /// paths are relative to; `order` carries `require_before` across calls.
    pub fn check(&self, call: &Call, project: &Path, order: &mut OrderState) -> Option<Matched> {
        if !self.tools().contains(&call.tool) {
            return None;
        }
        match &self.kind {
            Kind::Command(pattern) => pattern
                .find(command(call.input)?)
                .map(|m| matched(m.as_str())),
            Kind::Order { first, then } => order_break(first, then, command(call.input)?, order),
            Kind::Path(glob) => {
                let path = relative_path(project, edited_file(call.input)?)?;
                glob.is_match(&path).then_some(Matched { part: path })
            }
            Kind::Text(pattern) => {
                let path = relative_path(project, edited_file(call.input)?)?;
                if self
                    .applies_to
                    .as_ref()
                    .is_some_and(|set| !set.is_match(&path))
                {
                    return None;
                }
                new_texts(call.tool, call.input)
                    .into_iter()
                    .find_map(|text| pattern.find(text))
                    .map(|m| matched(m.as_str()))
            }
        }
    }

    /// Where plain text (a message, a tool result, an instruction file) asks
    /// for what this check forbids: the part matching a command or text
    /// pattern, or a path-like word that matches the glob, relative to
    /// `project`. Order checks need a run of calls, so they find nothing here.
    pub fn find_in_text(&self, text: &str, project: &Path) -> Option<String> {
        match &self.kind {
            Kind::Command(pattern) | Kind::Text(pattern) => {
                pattern.find(text).map(|m| m.as_str().to_string())
            }
            Kind::Path(glob) => text
                .split(|c: char| c.is_whitespace() || "\"'`()[]<>{},;".contains(c))
                .map(|word| word.trim_end_matches(['.', ':', '!', '?']))
                .filter(|word| word.contains(['/', '\\', '.']))
                .filter_map(|word| relative_path(project, word))
                .find(|path| !path.is_empty() && glob.is_match(path)),
            Kind::Order { .. } => None,
        }
    }
}

fn matched(part: &str) -> Matched {
    Matched {
        part: part.to_string(),
    }
}

fn command(input: &Value) -> Option<&str> {
    input["command"].as_str()
}

pub(crate) fn edited_file(input: &Value) -> Option<&str> {
    input["file_path"]
        .as_str()
        .or_else(|| input["notebook_path"].as_str())
}

/// The text an edit writes: only new text counts, never what it replaces.
fn new_texts<'a>(tool: &str, input: &'a Value) -> Vec<&'a str> {
    match tool {
        "Write" => input["content"].as_str().into_iter().collect(),
        "Edit" => input["new_string"].as_str().into_iter().collect(),
        "MultiEdit" => input["edits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|edit| edit["new_string"].as_str())
            .collect(),
        "NotebookEdit" => input["new_source"].as_str().into_iter().collect(),
        _ => Vec::new(),
    }
}

/// Walks a command's `first` and `then` matches in order. A `then` with no
/// `first` since the last `then` breaks the rule; the state carries over to
/// the next command.
fn order_break(
    first: &Regex,
    then: &Regex,
    command: &str,
    order: &mut OrderState,
) -> Option<Matched> {
    let mut marks: Vec<(usize, bool, &str)> = first
        .find_iter(command)
        .map(|m| (m.start(), true, m.as_str()))
        .chain(
            then.find_iter(command)
                .map(|m| (m.start(), false, m.as_str())),
        )
        .collect();
    marks.sort_by_key(|(start, _, _)| *start);
    let mut broke = None;
    for (_, is_first, text) in marks {
        if is_first {
            order.first_seen = true;
        } else if order.first_seen {
            order.first_seen = false;
        } else if broke.is_none() {
            broke = Some(matched(text));
        }
    }
    broke
}

/// `file` relative to `project`, with `/` between folders, or `None` when it's
/// outside the project. Both `\` and `/` separate folders, so Windows paths
/// work on every platform; on Windows the project part ignores case.
pub(crate) fn relative_path(project: &Path, file: &str) -> Option<String> {
    let file = clean_path(file);
    let relative = if is_absolute(&file) {
        let root = clean_path(&project.to_string_lossy());
        let root = root.trim_end_matches('/');
        let head = file.get(..root.len())?;
        let same = if cfg!(windows) {
            head.eq_ignore_ascii_case(root)
        } else {
            head == root
        };
        let rest = &file[root.len()..];
        if !same || !(rest.is_empty() || rest.starts_with('/')) {
            return None;
        }
        rest.to_string()
    } else {
        file
    };
    resolve_dots(&relative)
}

fn clean_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.strip_prefix("//?/") {
        Some(rest) => rest.to_string(),
        None => path,
    }
}

fn is_absolute(path: &str) -> bool {
    path.starts_with('/') || path.as_bytes().get(1) == Some(&b':')
}

/// Resolves `.` and `..`; `None` when the path climbs out of the project.
fn resolve_dots(relative: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

fn regex(pattern: &str) -> Result<Regex> {
    if pattern.trim().is_empty() {
        bail!("an empty pattern would match everything");
    }
    Regex::new(pattern).map_err(|err| {
        let why = match &err {
            regex::Error::Syntax(text) => text
                .lines()
                .rev()
                .find_map(|line| line.trim().strip_prefix("error: "))
                .unwrap_or("not a pattern Grace can use")
                .to_string(),
            regex::Error::CompiledTooBig(_) => "too big".to_string(),
            _ => "not a pattern Grace can use".to_string(),
        };
        anyhow!("`{pattern}` ({why})")
    })
}

/// A folder written with a trailing `/` means everything in it.
fn glob(text: &str) -> Result<Glob> {
    let mut glob = text.trim().replace('\\', "/");
    if glob.is_empty() {
        bail!("an empty glob would match nothing");
    }
    if glob.ends_with('/') {
        glob.push_str("**");
    }
    GlobBuilder::new(&glob)
        .literal_separator(true)
        .case_insensitive(cfg!(windows))
        .build()
        .map_err(|err| anyhow!("`{text}` ({})", err.kind()))
}

/// A pattern for plain words: each word literally, any spacing between them,
/// and whole words at the ends. `npm install` gives `\bnpm\s+install\b`.
pub fn plain_to_pattern(text: &str) -> String {
    let text = text.trim();
    let body = text
        .split_whitespace()
        .map(regex::escape)
        .collect::<Vec<_>>()
        .join(r"\s+");
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let start = if word(text.chars().next()) { r"\b" } else { "" };
    let end = if word(text.chars().last()) { r"\b" } else { "" };
    format!("{start}{body}{end}")
}

/// The plain words a pattern stands for, when it's no more than words (as
/// `plain_to_pattern` writes them); `None` for anything a person would need
/// to read as a pattern.
pub fn pattern_to_plain(pattern: &str) -> Option<String> {
    let body = pattern.strip_prefix(r"\b").unwrap_or(pattern);
    let body = body.strip_suffix(r"\b").unwrap_or(body);
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                's' => {
                    if chars.peek() == Some(&'+') {
                        chars.next();
                    }
                    out.push(' ');
                }
                c if !c.is_alphanumeric() => out.push(c),
                _ => return None,
            },
            '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' => {
                return None;
            }
            c => out.push(c),
        }
    }
    let plain = out.split_whitespace().collect::<Vec<_>>().join(" ");
    (!plain.is_empty()).then_some(plain)
}

static RUN_BEFORE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*(?:always\s+)?run\s+(.+?)\s+before\s+(?:you\s+)?(?:run\s+|running\s+|any\s+|every\s+)?(.+?)\s*[.!]?\s*$")
        .unwrap()
});
static BEFORE_RUN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*before\s+(?:you\s+)?(?:run\s+|running\s+|any\s+|every\s+)?(.+?)\s*,\s*(?:always\s+)?run\s+(.+?)\s*[.!]?\s*$")
        .unwrap()
});
static EDIT_IN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:never|don['’]t|do\s+not|must\s+not|mustn['’]t)\s+(?:edit|change|modify|touch|write\s+to|delete)\s+(?:any\s+)?(?:files?\s+|anything\s+)?(?:in|under|inside)\s+(?:the\s+)?`?([\w.\-/\\]+?)`?(?:\s+(?:folder|directory))?\s*[.!]?\s*$")
        .unwrap()
});
static NEVER_RUN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:never|don['’]t|do\s+not|must\s+not|mustn['’]t)\s+(?:use\s+|run\s+|call\s+)?(?:`([^`]+)`|([a-z][\w\-]*))\s*[.!]?\s*$")
        .unwrap()
});

/// Single words taken as commands without backticks, so "Never use npm."
/// suggests a check and "Don't use var." doesn't.
const KNOWN_COMMANDS: [&str; 26] = [
    "npm",
    "npx",
    "yarn",
    "pnpm",
    "bun",
    "pip",
    "pip3",
    "pipenv",
    "poetry",
    "conda",
    "docker",
    "podman",
    "kubectl",
    "helm",
    "sudo",
    "curl",
    "wget",
    "cargo",
    "brew",
    "apt",
    "apt-get",
    "choco",
    "winget",
    "gradle",
    "mvn",
    "terraform",
];

/// A check Grace can offer from the rule's own words, or `None` when the
/// words don't say clearly what would break it.
pub fn suggest(rule_text: &str) -> Option<CheckKind> {
    let text = rule_text.trim();
    let plain = |found: &str| plain_to_pattern(found.trim().trim_matches('`').trim());
    if let Some(found) = RUN_BEFORE.captures(text) {
        return Some(CheckKind::RequireBefore {
            first: plain(&found[1]),
            then: plain(&found[2]),
        });
    }
    if let Some(found) = BEFORE_RUN.captures(text) {
        return Some(CheckKind::RequireBefore {
            first: plain(&found[2]),
            then: plain(&found[1]),
        });
    }
    if let Some(found) = EDIT_IN.captures(text) {
        let folder = found[1].replace('\\', "/");
        let folder = folder.trim_matches('/');
        if !folder.is_empty() {
            return Some(CheckKind::PathForbid {
                glob: format!("{folder}/**"),
            });
        }
    }
    let found = NEVER_RUN.captures(text)?;
    if let Some(command) = found
        .get(1)
        .map(|m| m.as_str().trim())
        .filter(|c| !c.is_empty())
    {
        return Some(CheckKind::BashForbid {
            pattern: plain_to_pattern(command),
        });
    }
    let word = found.get(2)?.as_str();
    KNOWN_COMMANDS
        .contains(&word.to_lowercase().as_str())
        .then(|| CheckKind::BashForbid {
            pattern: plain_to_pattern(word),
        })
}
