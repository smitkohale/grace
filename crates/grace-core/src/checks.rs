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

use crate::adapters::codex::calls::APPLY_PATCH;
use anyhow::{Result, anyhow, bail};
use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;
use std::sync::LazyLock;

/// Claude Code's tools that run commands. Codex's commands go by the same
/// names, for the shell that runs them.
pub const COMMAND_TOOLS: [&str; 2] = ["Bash", "PowerShell"];
/// Claude Code's tools that change files.
pub const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];
/// Those, and Codex's.
const ALL_EDIT_TOOLS: [&str; 5] = ["Edit", "Write", "MultiEdit", "NotebookEdit", APPLY_PATCH];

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
    Command(Commands),
    Path(GlobMatcher),
    Text(Regex),
    Order { first: Commands, then: Commands },
}

/// A command check's pattern. Plain words, as `plain_to_pattern` writes
/// them, match only where a command starts, so `npm` isn't found in `pnpm
/// add npm-run-all`, a commit message or `grep npm`. A pattern someone wrote
/// matches anywhere, as written.
struct Commands {
    /// The pattern as written, for plain text and for written patterns.
    anywhere: Regex,
    /// For plain words: the same, held to a command's start.
    at_start: Option<Regex>,
}

impl Commands {
    fn new(pattern: &str) -> Result<Commands> {
        let anywhere = regex(pattern)?;
        let at_start = match pattern_to_plain(pattern) {
            Some(_) => Some(regex(&format!("^(?:{pattern})"))?),
            None => None,
        };
        Ok(Commands { anywhere, at_start })
    }

    /// Where the pattern matches in `command`, run by `shell`, as (byte
    /// offset, matched text), in order.
    fn find_iter<'a>(&self, command: &'a str, shell: Shell) -> Vec<(usize, &'a str)> {
        match &self.at_start {
            None => self
                .anywhere
                .find_iter(command)
                .map(|m| (m.start(), m.as_str()))
                .collect(),
            Some(at_start) => command_starts(command, shell)
                .into_iter()
                .filter_map(|(word, name, end)| {
                    [word, name].into_iter().find_map(|start| {
                        at_start
                            .find(&command[start..end])
                            .map(|m| (start, m.as_str()))
                    })
                })
                .collect(),
        }
    }
}

impl Compiled {
    /// Errors name the pattern that can't be used and why, in one line.
    pub fn new(check: &Check, applies_to: &[String]) -> Result<Compiled> {
        let kind = match &check.kind {
            CheckKind::BashForbid { pattern } => Kind::Command(Commands::new(pattern)?),
            CheckKind::PathForbid { glob: text } => Kind::Path(glob(text)?.compile_matcher()),
            CheckKind::TextForbid { pattern } => Kind::Text(regex(pattern)?),
            CheckKind::RequireBefore { first, then } => Kind::Order {
                first: Commands::new(first)?,
                then: Commands::new(then)?,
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
            Kind::Path(_) | Kind::Text(_) => &ALL_EDIT_TOOLS,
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
                .find_iter(command(call.input)?, Shell::of(call.tool))
                .first()
                .map(|(_, part)| matched(part)),
            Kind::Order { first, then } => order_break(
                first,
                then,
                command(call.input)?,
                Shell::of(call.tool),
                order,
            ),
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
            Kind::Command(Commands { anywhere, .. }) | Kind::Text(anywhere) => {
                anywhere.find(text).map(|m| m.as_str().to_string())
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
        // Grace hands over one file of a patch at a time, new or changed.
        APPLY_PATCH => [&input["content"], &input["new_string"]]
            .into_iter()
            .filter_map(Value::as_str)
            .collect(),
        _ => Vec::new(),
    }
}

/// Walks a command's `first` and `then` matches in order. A `then` with no
/// `first` since the last `then` breaks the rule; the state carries over to
/// the next command.
fn order_break(
    first: &Commands,
    then: &Commands,
    command: &str,
    shell: Shell,
    order: &mut OrderState,
) -> Option<Matched> {
    let mut marks: Vec<(usize, bool, &str)> = first
        .find_iter(command, shell)
        .into_iter()
        .map(|(start, text)| (start, true, text))
        .chain(
            then.find_iter(command, shell)
                .into_iter()
                .map(|(start, text)| (start, false, text)),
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

/// Which shell runs a command tool's commands: PowerShell for Claude Code's
/// `PowerShell` tool, and a POSIX shell (Git Bash on Windows) for `Bash`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shell {
    Posix,
    PowerShell,
}

impl Shell {
    fn of(tool: &str) -> Shell {
        if tool == "PowerShell" {
            Shell::PowerShell
        } else {
            Shell::Posix
        }
    }
}

/// Words that run the word after them as the command: `sudo npm`, `if npm
/// test`, `xargs npm`. With the options that take the next word as their
/// value: `sudo -u me npm`.
const LEAD_WORDS: [(&str, &str, &[&str]); 19] = [
    (
        "sudo",
        "ugpCThUrtDR",
        &["user", "group", "prompt", "host", "chdir", "chroot"],
    ),
    ("env", "uCS", &["unset", "chdir", "split-string"]),
    ("timeout", "sk", &["signal", "kill-after"]),
    ("nice", "n", &["adjustment"]),
    (
        "xargs",
        "nPILsadE",
        &[
            "max-args",
            "max-procs",
            "max-chars",
            "arg-file",
            "delimiter",
        ],
    ),
    ("time", "fo", &["format", "output"]),
    ("exec", "a", &[]),
    ("command", "", &[]),
    ("nohup", "", &[]),
    ("builtin", "", &[]),
    ("!", "", &[]),
    ("{", "", &[]),
    ("if", "", &[]),
    ("then", "", &[]),
    ("elif", "", &[]),
    ("else", "", &[]),
    ("while", "", &[]),
    ("until", "", &[]),
    ("do", "", &[]),
];

/// How deep commands inside each other are followed: `bash -c "sh -c …"`.
const DEPTH: u32 = 4;

/// Each command in a shell line, as byte offsets: where its first word
/// starts, where the program's name in that word starts (past any folders),
/// and where its simple command ends. The first word comes past variable
/// settings, and past words that run the next one, with their options. What
/// another shell is asked to run (`bash -c "…"`) has its commands here too.
fn command_starts(text: &str, shell: Shell) -> Vec<(usize, usize, usize)> {
    let mut starts = Vec::new();
    add_starts(text, shell, DEPTH, &|at| at, &mut starts);
    starts
}

/// `place` says where a byte of `text` is in the line as a whole.
fn add_starts(
    text: &str,
    shell: Shell,
    depth: u32,
    place: &dyn Fn(usize) -> usize,
    starts: &mut Vec<(usize, usize, usize)>,
) {
    for (start, end) in simple_commands(text.as_bytes(), shell) {
        let Some((word, name)) = first_word(text, start, end, shell) else {
            continue;
        };
        starts.push((place(word), place(name), place(end)));
        if depth == 0 {
            continue;
        }
        if let Some((asked, from, inner)) = asked_of_a_shell(text, name, end, shell) {
            match unquoted(&text[from..end], shell) {
                Some((asked_text, places)) => {
                    let place = |at: usize| place(from + places[at]);
                    add_starts(&asked_text, inner, depth - 1, &place, starts);
                }
                None => {
                    let to = match asked {
                        Asked::Word => word_end(text, from, end, shell),
                        Asked::Rest => end,
                    };
                    let place = |at: usize| place(from + at);
                    add_starts(&text[from..to], inner, depth - 1, &place, starts);
                }
            }
        }
    }
}

/// What a shell reads as the command it's asked to run, when that isn't
/// quoted: one word, or everything that follows.
enum Asked {
    Word,
    Rest,
}

/// Where the command starts that the program at `name` is asked to run, when
/// it's a shell, and which one runs it.
fn asked_of_a_shell(
    text: &str,
    name: usize,
    end: usize,
    shell: Shell,
) -> Option<(Asked, usize, Shell)> {
    let mut at = word_end(text, name, end, shell);
    let program = text[name..at].to_ascii_lowercase();
    let program = program.strip_suffix(".exe").unwrap_or(&program);
    let mut next = || {
        let start = at + (text[at..end].len() - text[at..end].trim_start().len());
        at = word_end(text, start, end, shell);
        (start < at).then(|| (start, &text[start..at]))
    };
    match program {
        "sh" | "bash" | "zsh" | "dash" => {
            let mut asked = false;
            loop {
                let (start, word) = next()?;
                let Some(options) = word.strip_prefix(['-', '+']) else {
                    return asked.then_some((Asked::Word, start, Shell::Posix));
                };
                if matches!(word, "--rcfile" | "--init-file") || takes_next(options, "oO") {
                    next()?;
                }
                asked |= !options.starts_with('-') && options.contains('c');
            }
        }
        "cmd" => loop {
            let (_, word) = next()?;
            match word.to_ascii_lowercase().trim_start_matches('/') {
                "c" | "k" => return next().map(|(start, _)| (Asked::Rest, start, Shell::Posix)),
                _ if word.starts_with('/') => {}
                _ => return None,
            }
        },
        "powershell" | "pwsh" => loop {
            let (start, word) = next()?;
            let word = word.to_ascii_lowercase();
            let Some(option) = word.strip_prefix('-') else {
                // Windows PowerShell runs what it's given. The newer one
                // reads it as a script's name.
                return (program == "powershell").then_some((
                    Asked::Rest,
                    start,
                    Shell::PowerShell,
                ));
            };
            match option {
                _ if !option.is_empty() && "command".starts_with(option) => {
                    return next().map(|(start, _)| (Asked::Rest, start, Shell::PowerShell));
                }
                "sta" | "mta" | "l" | "login" | "i" | "interactive" => {}
                _ if option.starts_with("no") => {}
                // A script, or a command nobody can read.
                "e" | "ec" => return None,
                _ if option.starts_with('f') || option.starts_with("en") => return None,
                _ => {
                    next()?;
                }
            }
        },
        _ => None,
    }
}

/// Whether the last of these short options, written as one word without the
/// dash, takes the next word: `Eu` does when `u` takes a value, `n10` has it.
fn takes_next(options: &str, with_value: &str) -> bool {
    options
        .find(|option| with_value.contains(option))
        .is_some_and(|at| at + 1 == options.len())
}

/// Where the word that starts at `at` ends. A space in quotes doesn't end it.
fn word_end(text: &str, mut at: usize, end: usize, shell: Shell) -> usize {
    let bytes = &text.as_bytes()[..end];
    let posix = shell == Shell::Posix;
    while at < end {
        // Just past an escape, which can come before a wide character.
        if !text.is_char_boundary(at) {
            at += 1;
            continue;
        }
        match bytes[at] {
            b'\\' if posix => at += 2,
            b'`' if !posix => at += 2,
            b'\'' => at = past(bytes, at + 1, b"'"),
            b'"' => at = past_double_quotes(bytes, at + 1, if posix { b'\\' } else { b'`' }),
            _ if text[at..end].starts_with(char::is_whitespace) => return at,
            _ => at += 1,
        }
    }
    end
}

/// What the quotes at the start of `text` hold, as the shell reads it, and
/// where each byte of it is in `text`, with one more for its end. `None`
/// when it doesn't start with quotes that end.
fn unquoted(text: &str, shell: Shell) -> Option<(String, Vec<usize>)> {
    let quote = text.chars().next().filter(|first| "'\"".contains(*first))?;
    let (mut held, mut places) = (String::new(), Vec::new());
    let mut chars = text.char_indices().skip(1).peekable();
    while let Some((at, mut c)) = chars.next() {
        let next = chars.peek().map(|(_, next)| *next);
        let escapes = match (shell, quote) {
            (Shell::Posix, '"') => c == '\\' && next.is_some_and(|next| "\"\\$`".contains(next)),
            (Shell::Posix, _) => false,
            (Shell::PowerShell, _) => {
                (c == '`' && quote == '"') || (c == quote && next == Some(quote))
            }
        };
        if escapes {
            c = chars.next()?.1;
        } else if c == quote {
            places.push(at);
            return Some((held, places));
        }
        held.push(c);
        places.extend(std::iter::repeat_n(at, c.len_utf8()));
    }
    None
}

/// The byte ranges of a shell line's simple commands, split at `;`, `&`,
/// `|`, newlines and brackets. Quoted text, comments and here-documents hold
/// no commands. Every range starts and ends next to an ASCII byte or at an
/// end of the text, so it never splits a character.
fn simple_commands(bytes: &[u8], shell: Shell) -> Vec<(usize, usize)> {
    let posix = shell == Shell::Posix;
    let mut ranges = Vec::new();
    let mut heredocs: Vec<Vec<u8>> = Vec::new();
    let (mut start, mut at) = (0, 0);
    while at < bytes.len() {
        let after = |byte: u8| at > 0 && bytes[at - 1] == byte;
        let word_start = at == 0
            || bytes[at - 1].is_ascii_whitespace()
            || b";&|()".contains(&bytes[at - 1])
            || (!posix && b"{}".contains(&bytes[at - 1]));
        let mut split = false;
        match bytes[at] {
            b'\\' if posix => at += 2,
            b'`' if !posix => at += 2,
            b'\'' if !posix && after(b'@') => at = past(bytes, at + 1, b"\n'@"),
            b'"' if !posix && after(b'@') => at = past(bytes, at + 1, b"\n\"@"),
            b'\'' => at = past(bytes, at + 1, b"'"),
            b'"' => at = past_double_quotes(bytes, at + 1, if posix { b'\\' } else { b'`' }),
            b'#' if !posix && after(b'<') => at = past(bytes, at + 1, b"#>"),
            b'#' if word_start => at = line_end(bytes, at),
            b'<' if posix && bytes.get(at..at + 3) == Some(b"<<<") => at += 3,
            b'<' if posix && bytes.get(at..at + 2) == Some(b"<<") => {
                let (delimiter, next) = heredoc_delimiter(bytes, at + 2);
                heredocs.extend(delimiter);
                at = next;
            }
            b'\n' => {
                ranges.push((start, at));
                at += 1;
                for delimiter in heredocs.drain(..) {
                    at = past_heredoc(bytes, at, &delimiter);
                }
                start = at;
            }
            b';' | b'&' | b'|' | b'(' | b')' => split = true,
            b'`' => split = true,
            b'{' | b'}' if !posix => split = true,
            _ => at += 1,
        }
        if split {
            ranges.push((start, at));
            at += 1;
            start = at;
        }
    }
    ranges.push((start.min(bytes.len()), bytes.len()));
    ranges
}

/// Just past the first `end` at or after `from`, or the end of the text.
fn past(bytes: &[u8], from: usize, end: &[u8]) -> usize {
    bytes
        .get(from..)
        .and_then(|rest| rest.windows(end.len()).position(|window| window == end))
        .map_or(bytes.len(), |n| from + n + end.len())
}

/// Just past a double-quoted string's closing quote; `escape` skips the byte
/// after it.
fn past_double_quotes(bytes: &[u8], mut at: usize, escape: u8) -> usize {
    while let Some(&byte) = bytes.get(at) {
        if byte == escape {
            at += 2;
        } else if byte == b'"' {
            return at + 1;
        } else {
            at += 1;
        }
    }
    bytes.len()
}

/// The newline ending the line `at` is on, or the end of the text.
fn line_end(bytes: &[u8], at: usize) -> usize {
    bytes
        .get(at..)
        .and_then(|rest| rest.iter().position(|&byte| byte == b'\n'))
        .map_or(bytes.len(), |n| at + n)
}

/// A here-document's delimiter, read after `<<`, quotes and backslashes
/// taken off, and where reading stopped.
fn heredoc_delimiter(bytes: &[u8], mut at: usize) -> (Option<Vec<u8>>, usize) {
    if bytes.get(at) == Some(&b'-') {
        at += 1;
    }
    while matches!(bytes.get(at), Some(b' ' | b'\t')) {
        at += 1;
    }
    let mut word = Vec::new();
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\'' | b'"' => {
                let rest = &bytes[at + 1..];
                let close = rest.iter().position(|&b| b == byte).unwrap_or(rest.len());
                word.extend_from_slice(&rest[..close]);
                at += close + 2;
            }
            b'\\' => at += 1,
            b if b.is_ascii_whitespace() || b";&|()<>".contains(&b) => break,
            b => {
                word.push(b);
                at += 1;
            }
        }
    }
    ((!word.is_empty()).then_some(word), at.min(bytes.len()))
}

/// Just past the line that ends a here-document started at `at`, or the end
/// of the text.
fn past_heredoc(bytes: &[u8], mut at: usize, delimiter: &[u8]) -> usize {
    while at < bytes.len() {
        let end = line_end(bytes, at);
        let line = bytes[at..end].trim_ascii();
        at = (end + 1).min(bytes.len());
        if line == delimiter {
            return at;
        }
    }
    bytes.len()
}

/// Where the command in `text[start..end]` starts, as (first word, program
/// name), or `None` when there's none.
fn first_word(text: &str, start: usize, end: usize, shell: Shell) -> Option<(usize, usize)> {
    // The word before that runs this one: which of its options take a value.
    let mut lead: Option<(&str, &[&str])> = None;
    let mut time_to_come = false;
    let mut at = start;
    loop {
        let rest = &text[at..end];
        let word_start = at + (rest.len() - rest.trim_start().len());
        if word_start == end {
            return None;
        }
        at = word_end(text, word_start, end, shell);
        let word = &text[word_start..at];
        if shell == Shell::PowerShell && word.starts_with('$') {
            // `$out = npm install` runs the command and keeps what it prints.
            if let Some(value) = text[at..end].trim_start().strip_prefix('=') {
                at = end - value.len();
                lead = None;
                continue;
            }
        }
        if let (Some((short, long)), Some(option)) = (lead, word.strip_prefix('-')) {
            let has_value = match option.strip_prefix('-') {
                Some(option) => long.contains(&option),
                None => takes_next(option, short),
            };
            if has_value {
                let rest = &text[at..end];
                at += rest.len() - rest.trim_start().len();
                at = word_end(text, at, end, shell);
            }
            continue;
        }
        if std::mem::take(&mut time_to_come) {
            // `timeout 60 npm test`
            continue;
        }
        if let Some((name, short, long)) = LEAD_WORDS.iter().find(|(name, ..)| *name == word) {
            lead = Some((short, long));
            time_to_come = *name == "timeout";
            continue;
        }
        if shell == Shell::Posix && is_setting(word) {
            lead = None;
            continue;
        }
        let name = word
            .rfind(['/', '\\'])
            .map_or(word_start, |n| word_start + n + 1);
        return (name < at).then_some((word_start, name));
    }
}

/// `NAME=value`: a variable set for the command after it.
fn is_setting(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        let mut chars = name.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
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
