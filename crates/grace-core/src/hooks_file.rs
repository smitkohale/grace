//! What the files that hold an AI's hooks have in common: Claude Code's
//! `settings.local.json` and Codex's `hooks.json`. Both keep them as
//! `{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [{"command": …}]}]}}`.

use crate::{files, listed, sidecar};
use anyhow::{Result, anyhow};
use serde::Serialize;
use serde_json::ser::PrettyFormatter;
use serde_json::{Map, Value};
use std::path::Path;

/// The settings in `file` as an object, for `app`; `None` or a blank file is no
/// settings yet.
pub(crate) fn parse(current: Option<&str>, file: &str, app: &str) -> Result<Map<String, Value>> {
    let layout =
        || anyhow!("{file} isn't laid out the way {app} reads it, so Grace changed nothing.");
    let text = current.unwrap_or_default();
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    let value: Value = serde_json::from_str(text)
        .map_err(|_| anyhow!("{file} isn't valid JSON, so Grace changed nothing."))?;
    let Value::Object(root) = value else {
        return Err(layout());
    };
    match root.get("hooks") {
        None => {}
        Some(Value::Object(events)) if events.values().all(Value::is_array) => {}
        Some(_) => return Err(layout()),
    }
    Ok(root)
}

pub(crate) fn command(hook: &Value) -> Option<&str> {
    hook["command"].as_str()
}

pub(crate) fn group_hooks(group: &Value) -> impl Iterator<Item = &Value> {
    group["hooks"].as_array().into_iter().flatten()
}

/// Whether `command` has Grace's own program before `mark`, such as `hook
/// codex`: one called `grace`, in any folder. Another program can take the
/// same words.
pub(crate) fn is_graces(command: &str, mark: &str) -> bool {
    command.match_indices(mark).any(|(at, _)| {
        let ends = command[at + mark.len()..].chars().next();
        let program = command[..at].trim_end();
        // Within quotes, a space belongs to the name.
        let name = match program.strip_suffix('"') {
            Some(quoted) => quoted.rsplit(['/', '\\', '"']).next(),
            None => program
                .rsplit(|c: char| c.is_whitespace() || "/\\\"".contains(c))
                .next(),
        };
        let name = name.unwrap_or_default();
        ends.is_none_or(char::is_whitespace)
            && (name == "grace" || name.eq_ignore_ascii_case("grace.exe"))
    })
}

/// Whether `command` starts Grace's own program: the copy in `grace_home`,
/// or the one running now. And starts it as `asked`, such as `hook codex
/// pre-tool-use`: a settings file can come with a project, and Grace's program
/// can do other things.
pub(crate) fn runs_grace(command: &[String], grace_home: &Path, asked: &str) -> bool {
    let Some((program, args)) = command.split_first() else {
        return false;
    };
    if !args.iter().map(String::as_str).eq(asked.split(' ')) {
        return false;
    }
    let Ok(program) = std::fs::canonicalize(program) else {
        return false;
    };
    [
        Some(sidecar::installed_cli(grace_home)),
        std::env::current_exe().ok(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|own| std::fs::canonicalize(own).ok())
    .any(|own| own == program)
}

/// Whether the program that `command` starts is there.
pub(crate) fn program_is_there(command: Option<Vec<String>>) -> bool {
    command.is_some_and(|command| Path::new(&command[0]).is_file())
}

/// A program's path in double quotes, with the characters escaped that bash
/// reads inside them.
pub(crate) fn quoted(path: &str) -> String {
    let mut quoted = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '$' | '`' | '\\') {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted.push('"');
    quoted
}

/// A command split into words as bash would, for the plain forms Grace
/// writes: words between spaces, and double quotes in which `\` escapes
/// `"`, `$`, `` ` `` and `\`. `None` for anything else, such as single
/// quotes, variables or `&&`.
pub(crate) fn split_command(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut in_word = false;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => {
                            let next = chars.next()?;
                            if !matches!(next, '"' | '$' | '`' | '\\') {
                                word.push('\\');
                            }
                            word.push(next);
                        }
                        '$' | '`' => return None,
                        other => word.push(other),
                    }
                }
            }
            c if c.is_whitespace() => {
                if in_word {
                    words.push(std::mem::take(&mut word));
                    in_word = false;
                }
            }
            '\'' | '$' | '`' | '\\' | ';' | '&' | '|' | '<' | '>' | '(' | ')' => return None,
            c => {
                in_word = true;
                word.push(c);
            }
        }
    }
    if in_word {
        words.push(word);
    }
    (!words.is_empty()).then_some(words)
}

/// What a change to Grace's hooks in `app`'s settings does. `purposes` are
/// those of the hooks it leaves there, and `had_some` that there were any.
pub(crate) fn summary(app: &str, had_some: bool, purposes: &[&str]) -> String {
    let hooks = if purposes.len() == 1 { "hook" } else { "hooks" };
    let start = match had_some {
        true => format!("Update Grace's {hooks} in {app}"),
        false => format!("Add Grace's {hooks} to {app}"),
    };
    format!("{start}, to {}", listed(purposes))
}

/// The file's text; `None` when there's no file.
pub(crate) fn read_text(path: &Path) -> Result<Option<String>> {
    files::text(path)
}

/// How a settings file is laid out, so Grace writes it back the same way.
pub(crate) struct Style {
    /// One level of indent; `None` keeps it all on one line.
    indent: Option<String>,
    crlf: bool,
    final_newline: bool,
    bom: bool,
}

impl Style {
    pub(crate) fn of(current: Option<&str>) -> Style {
        let Some(text) = current.filter(|text| !text.trim().is_empty()) else {
            // Claude Code's own layout.
            return Style {
                indent: Some("  ".into()),
                crlf: false,
                final_newline: true,
                bom: false,
            };
        };
        let indent = text.trim().contains('\n').then(|| {
            text.lines()
                .skip(1)
                .map(|line| &line[..line.len() - line.trim_start().len()])
                .find(|space| !space.is_empty())
                .unwrap_or("  ")
                .to_string()
        });
        Style {
            indent,
            crlf: text.contains("\r\n"),
            final_newline: text.ends_with('\n'),
            bom: text.starts_with('\u{feff}'),
        }
    }

    pub(crate) fn write(&self, root: &Map<String, Value>) -> Result<String> {
        let mut text = match &self.indent {
            Some(indent) => {
                let mut out = Vec::new();
                let formatter = PrettyFormatter::with_indent(indent.as_bytes());
                let mut writer = serde_json::Serializer::with_formatter(&mut out, formatter);
                root.serialize(&mut writer)?;
                String::from_utf8(out)?
            }
            None => serde_json::to_string(root)?,
        };
        if self.final_newline {
            text.push('\n');
        }
        if self.crlf {
            text = text.replace('\n', "\r\n");
        }
        if self.bom {
            text.insert(0, '\u{feff}');
        }
        Ok(text)
    }
}
