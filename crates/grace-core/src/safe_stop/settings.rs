//! Safe stop's entries in the files that hold an AI's hooks. They're apart
//! from Grace's others, so those cost nothing more where Safe stop is off,
//! and turning one thing off leaves the other alone.
//!
//! Codex knows a hook by its place in the file, and asks for Trust again when
//! it moves. So these go last, and leave an empty group behind there.

use crate::changes::Structural;
use crate::checks::COMMAND_TOOLS;
use crate::codex_settings::{self, HookState};
use crate::connect::PlannedChange;
use crate::hooks_file::{self, Style, command, group_hooks, read_text};
use crate::{ToolId, claude_settings};
use anyhow::{Result, bail};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

/// What marks a hook as one of these: `grace safe-stop-for claude-code …`.
const MARK: &str = "safe-stop-for ";
/// How many seconds the AI waits at most. Grace waits for less.
const TIMEOUT: u64 = 5;
/// For the checkpoint when a session starts, which nobody waits for.
const IN_BACKGROUND: u64 = 300;

struct Entry {
    event: &'static str,
    /// The event in Codex's own settings.
    key: &'static str,
    argument: &'static str,
    matcher: Option<String>,
    background: bool,
    /// What Codex says while it runs, and beside its Trust button.
    says: &'static str,
}

fn entries(ai: ToolId) -> [Entry; 3] {
    let tools = match ai {
        // Every shell is `Bash` there.
        ToolId::Codex => "Bash".into(),
        _ => COMMAND_TOOLS.join("|"),
    };
    let starts = (ai != ToolId::Codex).then(|| "startup|resume|clear|fork".to_string());
    [
        Entry {
            event: "SessionStart",
            key: "session_start",
            argument: "session-start",
            matcher: starts,
            background: true,
            says: "Saving your files with Grace",
        },
        Entry {
            event: "PreToolUse",
            key: "pre_tool_use",
            argument: "pre-tool-use",
            matcher: Some(tools),
            background: false,
            says: "Saving your files with Grace before a risky command",
        },
        Entry {
            event: "UserPromptSubmit",
            key: "user_prompt_submit",
            argument: "user-prompt-submit",
            matcher: None,
            background: false,
            says: "Asking Grace whether you went back",
        },
    ]
}

impl Entry {
    fn group(&self, ai: ToolId, cli: &Path) -> Value {
        let mut hook = json!({
            "type": "command",
            "command": hook_command(ai, cli, self.argument),
            "timeout": if self.background { IN_BACKGROUND } else { TIMEOUT },
        });
        if self.background {
            hook["async"] = json!(true);
        }
        if ai == ToolId::Codex {
            hook["statusMessage"] = json!(self.says);
        }
        match &self.matcher {
            Some(matcher) => json!({ "matcher": matcher, "hooks": [hook] }),
            None => json!({ "hooks": [hook] }),
        }
    }
}

/// As Grace's other hooks start her program, in the way each AI's shell needs.
fn hook_command(ai: ToolId, cli: &Path, argument: &str) -> String {
    let (other, name) = match ai {
        ToolId::Codex => (codex_settings::hook_command(cli, ""), "codex"),
        _ => (claude_settings::hook_command(cli, ""), "claude-code"),
    };
    let program = other
        .strip_suffix(&format!("hook {name} "))
        .unwrap_or(&other);
    format!("{program}{MARK}{name} {argument}")
}

/// The file with an AI's hooks for `project`.
pub fn path(ai: ToolId, project: &Path, codex_home: &Path) -> PathBuf {
    match ai {
        ToolId::Codex => codex_settings::hooks_path(codex_home),
        _ => claude_settings::settings_path(project),
    }
}

fn parse(ai: ToolId, current: Option<&str>) -> Result<Map<String, Value>> {
    match ai {
        ToolId::Codex => hooks_file::parse(current, "hooks.json", "Codex"),
        _ => hooks_file::parse(current, "settings.local.json", "Claude Code"),
    }
}

fn is_own(hook: &Value) -> bool {
    command(hook).is_some_and(|command| command.contains(MARK))
}

/// Whether any of these hooks is in the file.
pub(crate) fn has_any(ai: ToolId, current: &str) -> bool {
    let root = parse(ai, Some(current)).unwrap_or_default();
    let events = root.get("hooks").and_then(Value::as_object);
    let groups = events.into_iter().flat_map(Map::values);
    groups
        .filter_map(Value::as_array)
        .flatten()
        .flat_map(group_hooks)
        .any(is_own)
}

/// The file with these hooks as they should be, or with none of them. `None`
/// when it's so already.
pub(crate) fn with(
    ai: ToolId,
    current: Option<&str>,
    cli: &Path,
    on: bool,
) -> Result<Option<String>> {
    if !on && !current.is_some_and(|current| current.contains(MARK)) {
        return Ok(None);
    }
    let mut root = parse(ai, current)?;
    let before = root.clone();
    let wanted = match on {
        true => entries(ai)
            .map(|entry| (entry.event, entry.group(ai, cli)))
            .into(),
        false => Vec::new(),
    };
    let missing = |(event, group): &&(&str, Value)| !put(&mut root, event, group);
    let missing: Vec<&(&str, Value)> = wanted.iter().filter(missing).collect();
    take_out(&mut root, ai, &wanted);
    for (event, group) in missing {
        let events = root.entry("hooks").or_insert_with(|| json!({}));
        let Some(events) = events.as_object_mut() else {
            bail!("the hooks aren't laid out as Grace knows them");
        };
        if let Value::Array(groups) = events.entry(*event).or_insert_with(|| json!([])) {
            groups.push(group.clone());
        }
    }
    match root == before {
        true => Ok(None),
        false => Style::of(current).write(&root).map(Some),
    }
}

/// Updates the group of Grace's own that is there for `event`, in its place.
/// Whether there was one.
fn put(root: &mut Map<String, Value>, event: &str, wanted: &Value) -> bool {
    let groups = root
        .get_mut("hooks")
        .and_then(|events| events.get_mut(event));
    let groups = groups.and_then(Value::as_array_mut).into_iter().flatten();
    let all_own = |group: &&mut Value| {
        let mut hooks = group_hooks(group).peekable();
        hooks.peek().is_some() && hooks.all(is_own)
    };
    match groups.into_iter().find(all_own) {
        Some(group) => {
            *group = wanted.clone();
            true
        }
        None => false,
    }
}

/// Takes out every one of these hooks that isn't in `but`, and what was only
/// there for them.
fn take_out(root: &mut Map<String, Value>, ai: ToolId, but: &[(&str, Value)]) {
    let empty = json!({ "hooks": [] });
    let Some(Value::Object(events)) = root.get_mut("hooks") else {
        return;
    };
    let mut changed = false;
    events.retain(|event, groups| {
        let Value::Array(groups) = groups else {
            return true;
        };
        let had = groups.len();
        let mut stays = but.iter().filter(|(other, _)| other == event);
        let mut stays = stays.next().map(|(_, group)| group);
        let mut out = Vec::new();
        for mut group in std::mem::take(groups) {
            if stays == Some(&group) {
                // A second one like it goes.
                stays = None;
                out.push(group);
                continue;
            }
            let Some(Value::Array(hooks)) = group.get_mut("hooks") else {
                out.push(group);
                continue;
            };
            let before = hooks.len();
            hooks.retain(|hook| !is_own(hook));
            if hooks.len() == before || !hooks.is_empty() {
                changed |= hooks.len() != before;
                out.push(group);
                continue;
            }
            changed = true;
            if ai == ToolId::Codex {
                out.push(empty.clone());
            }
        }
        if changed && ai == ToolId::Codex {
            while out.last() == Some(&empty) {
                out.pop();
            }
        }
        *groups = out;
        !(had > 0 && groups.is_empty())
    });
    if changed && events.is_empty() {
        root.retain(|key, _| key != "hooks");
    }
}

/// An AI's file without any hook of Grace's, these or the others, or `None`
/// when there are none.
pub fn without_grace(ai: ToolId, current: &str) -> Result<Option<String>> {
    let without = with(ai, Some(current), Path::new(""), false)?;
    let text = without.as_deref().unwrap_or(current);
    let others = match ai {
        ToolId::Codex => codex_settings::without_grace_hooks(text)?,
        _ => claude_settings::without_grace_hooks(text)?,
    };
    Ok(others.or(without))
}

/// What turning these hooks on or off changes in an AI's file. Nothing when
/// it's so already.
pub(crate) fn planned(
    ai: ToolId,
    path: &Path,
    cli: &Path,
    on: bool,
) -> Result<Option<PlannedChange>> {
    let current = read_text(path)?;
    let Some(after) = with(ai, current.as_deref(), cli, on)? else {
        return Ok(None);
    };
    let before = current.as_deref().is_some_and(|text| has_any(ai, text));
    let app = ai.display_name();
    let mut summary = match on {
        true => format!(
            "Add Safe stop's hooks to {app}, to keep your files as they are when a session starts and before a risky command, and to tell {app} when you went back"
        ),
        false => format!("Take Safe stop's hooks out of {app}"),
    };
    if on && ai == ToolId::Codex {
        summary += ". Codex has one list of hooks for all your projects, so it asks Grace before every command and with every message. That takes about a quarter of a second";
    }
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    Ok(Some(PlannedChange {
        file: file.into_owned(),
        path: path.display().to_string(),
        summary,
        before: current,
        after,
        optional: false,
        structural: Some(Structural::SafeStopHooks { ai, before }),
    }))
}

/// Whether the AI runs all of these hooks for `project`.
pub(crate) fn state(ai: ToolId, project: &Path, codex_home: &Path, ran: &Path) -> HookState {
    let path = path(ai, project, codex_home);
    let current = read_text(&path).ok().flatten();
    let root = parse(ai, current.as_deref()).unwrap_or_default();
    let all = entries(ai);
    if ai == ToolId::Codex {
        let states = all.iter().map(|entry| {
            let ran = ran.join(format!("codex-{}", entry.argument));
            codex_settings::state_of(codex_home, &root, (entry.event, entry.key), &is_own, &ran)
        });
        // The first thing to do something about.
        let worst = [HookState::Off, HookState::SwitchedOff, HookState::Waiting];
        let states: Vec<HookState> = states.collect();
        return worst
            .into_iter()
            .find(|state| states.contains(state))
            .unwrap_or(HookState::On);
    }
    let there = |entry: &Entry| {
        let groups = root.get("hooks").and_then(|events| events.get(entry.event));
        let groups = groups.and_then(Value::as_array).into_iter().flatten();
        groups.flat_map(group_hooks).any(is_own)
    };
    match all.iter().all(there) {
        true => HookState::On,
        false => HookState::Off,
    }
}
