//! Grace's hook entries in Claude Code's `.claude/settings.local.json`
//! (design §6). Claude Code reads hooks from there, in the desktop app too,
//! and the file stays on this computer: Grace's entries name its own copy of
//! the CLI. Grace's entries are the ones whose command runs `grace hook
//! claude-code`. Everything else in the file stays as it was, in its order
//! and layout.

use crate::ToolId;
use crate::changes::Structural;
use crate::checks::{COMMAND_TOOLS, CheckKind, EDIT_TOOLS};
use crate::connect::PlannedChange;
use crate::files;
use crate::hook::{self, SelfTestResult};
use crate::hooks_file::{
    self, Style, command, group_hooks, program_is_there, read_text, runs_grace, split_command,
};
use crate::keep::{self, Rule};
use crate::process;
use anyhow::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// What marks a hook entry as Grace's own.
const MARK: &str = "hook claude-code";
/// The starts that re-send pinned rules, and the ones that get the brief.
const COMPACT: &str = "compact";
const BRIEF: &str = "startup|resume|clear";
/// How many seconds Claude Code waits for Grace's hook.
const TIMEOUT: u64 = 5;
/// What a self-test says of an entry that isn't really Grace's.
const FOREIGN: &str = "Claude Code's settings file for this project runs another program as Grace's hook, so Grace didn't run it.";
/// What Grace adds to `.gitignore`.
const IGNORE_LINE: &str = ".claude/settings.local.json";

/// Which of Grace's hooks a project needs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookPlan {
    /// PreToolUse, for the tools these names match, such as `Bash|PowerShell`.
    pub pre_tool_use: Option<String>,
    /// SessionStart after a compaction, to re-send the pinned rules.
    pub session_start_compact: bool,
    /// SessionStart for a new, resumed or cleared session, to say where you
    /// left off. Changes recorded before M3 don't have it.
    #[serde(default)]
    pub session_start_brief: bool,
}

/// Grace's PreToolUse hook as installed: the tools Claude Code runs it for,
/// and its command split into words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledHook {
    pub matcher: String,
    pub command: Vec<String>,
}

pub fn settings_path(project: &Path) -> PathBuf {
    project.join(".claude").join("settings.local.json")
}

/// The command Claude Code runs for `event`: the CLI's path in double
/// quotes, then `hook claude-code EVENT`. Claude Code runs hooks through
/// bash (Git Bash on Windows), so the path is written with `/` on Windows,
/// and the characters bash reads inside double quotes are escaped.
pub fn hook_command(cli: &Path, event: &str) -> String {
    let path = cli.to_string_lossy();
    let path = if cfg!(windows) {
        path.replace('\\', "/")
    } else {
        path.into_owned()
    };
    format!("{} {MARK} {event}", hooks_file::quoted(&path))
}

/// The hooks the rules need: PreToolUse for the tools their blocks cover. The
/// SessionStart hooks stay as they are in `now`.
pub fn plan_for(rules: &[Rule], now: &HookPlan) -> HookPlan {
    let blocks: Vec<&CheckKind> = rules
        .iter()
        .filter_map(|rule| rule.check.as_ref())
        .filter(|check| check.block)
        .map(|check| &check.kind)
        .collect();
    let mut tools: Vec<&str> = Vec::new();
    if blocks.iter().any(|kind| {
        matches!(
            kind,
            CheckKind::BashForbid { .. } | CheckKind::RequireBefore { .. }
        )
    }) {
        tools.extend(COMMAND_TOOLS);
    }
    if blocks.iter().any(|kind| {
        matches!(
            kind,
            CheckKind::PathForbid { .. } | CheckKind::TextForbid { .. }
        )
    }) {
        tools.extend(EDIT_TOOLS);
    }
    HookPlan {
        pre_tool_use: (!tools.is_empty()).then(|| tools.join("|")),
        ..now.clone()
    }
}

/// The settings with exactly the hooks in `plan` as Grace's, or `None` when
/// they're already so. `current` is the file's text, `None` when there's no
/// file yet.
pub fn with_grace_hooks(
    current: Option<&str>,
    cli: &Path,
    plan: &HookPlan,
) -> Result<Option<String>> {
    let mut root = parse(current)?;
    let mut wanted: Vec<(String, Value)> = Vec::new();
    let mut entry = |event: &str, matcher: &str, argument: &str| {
        let group = json!({
            "matcher": matcher,
            "hooks": [{ "type": "command", "command": hook_command(cli, argument), "timeout": TIMEOUT }],
        });
        wanted.push((event.to_string(), group));
    };
    if let Some(matcher) = &plan.pre_tool_use {
        entry("PreToolUse", matcher, "pre-tool-use");
    }
    if plan.session_start_compact {
        entry("SessionStart", COMPACT, "session-start");
    }
    if plan.session_start_brief {
        entry("SessionStart", BRIEF, "session-start");
    }
    let mut found = graces_groups(&root);
    found.sort_by(|a, b| a.0.cmp(&b.0));
    wanted.sort_by(|a, b| a.0.cmp(&b.0));
    if found == wanted {
        return Ok(None);
    }
    remove_graces(&mut root);
    if !wanted.is_empty() {
        let hooks = root
            .entry("hooks")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(events) = hooks {
            for (event, group) in wanted {
                if let Value::Array(groups) = events.entry(event).or_insert_with(|| json!([])) {
                    groups.push(group);
                }
            }
        }
    }
    let text = Style::of(current).write(&root)?;
    Ok((current != Some(text.as_str())).then_some(text))
}

/// The settings with one change's part of Grace's hooks taken out, keeping
/// what other changes did. `before` and `after` are Grace's hooks as that
/// change found and left them, and `needed` the PreToolUse matcher the blocks
/// that stay on need. A hook someone took out since stays out, unless that
/// change was what took it out. `None` when nothing needs to change.
pub fn with_change_undone(
    current: &str,
    cli: &Path,
    before: &HookPlan,
    after: &HookPlan,
    needed: Option<String>,
) -> Result<Option<String>> {
    let now = installed(current);
    let took_out = before.pre_tool_use.is_some() && after.pre_tool_use.is_none();
    let pre_tool_use = if now.pre_tool_use.is_some() || took_out {
        needed
    } else {
        None
    };
    let start_hook = |of: fn(&HookPlan) -> bool| match (of(before), of(after)) {
        (false, true) => false,
        (true, false) => true,
        _ => of(&now),
    };
    let plan = HookPlan {
        pre_tool_use,
        session_start_compact: start_hook(|plan| plan.session_start_compact),
        session_start_brief: start_hook(|plan| plan.session_start_brief),
    };
    with_grace_hooks(Some(current), cli, &plan)
}

/// The settings without Grace's hooks, or `None` when there are none.
pub fn without_grace_hooks(current: &str) -> Result<Option<String>> {
    let mut root = parse(Some(current))?;
    if !remove_graces(&mut root) {
        return Ok(None);
    }
    Style::of(Some(current)).write(&root).map(Some)
}

/// Grace's hooks in the settings as they are. Nothing for a file Grace
/// can't read.
pub fn installed(current: &str) -> HookPlan {
    installed_as(current, is_graces)
}

/// The hooks that `own` takes for Grace's.
fn installed_as(current: &str, own: impl Fn(&Value) -> bool) -> HookPlan {
    let mut plan = HookPlan::default();
    let Ok(root) = parse(Some(current)) else {
        return plan;
    };
    for (event, group) in graces_groups(&root) {
        let matcher = group["matcher"].as_str().unwrap_or_default();
        let runs = |argument: &str| {
            group_hooks(&group)
                .any(|hook| own(hook) && command(hook).is_some_and(|c| c.ends_with(argument)))
        };
        match event.as_str() {
            "PreToolUse" if runs("pre-tool-use") => plan.pre_tool_use = Some(matcher.into()),
            "SessionStart" if runs("session-start") => match matcher {
                COMPACT => plan.session_start_compact = true,
                BRIEF => plan.session_start_brief = true,
                _ => {}
            },
            _ => {}
        }
    }
    plan
}

/// Grace's hooks in the project's settings as they are.
pub fn installed_in(project: &Path) -> Result<HookPlan> {
    let current = read_text(&settings_path(project))?;
    Ok(current.as_deref().map(installed).unwrap_or_default())
}

/// Those of them that work, because the program they name is there.
pub fn running_in(project: &Path) -> Result<HookPlan> {
    let current = read_text(&settings_path(project))?;
    let works =
        |hook: &Value| is_graces(hook) && program_is_there(command(hook).and_then(split_command));
    Ok(current
        .map(|current| installed_as(&current, works))
        .unwrap_or_default())
}

/// Grace's PreToolUse hook in the settings, as Claude Code would run it.
pub fn installed_hook(current: &str) -> Option<InstalledHook> {
    installed_entry(current, "PreToolUse", |_| true)
}

/// Grace's first entry for `event` whose matcher `wanted` takes, as Claude
/// Code would run it.
fn installed_entry(
    current: &str,
    event: &str,
    wanted: impl Fn(&str) -> bool,
) -> Option<InstalledHook> {
    let root = parse(Some(current)).ok()?;
    graces_groups(&root)
        .into_iter()
        .filter(|(found, _)| found == event)
        .find_map(|(_, group)| {
            let matcher = group["matcher"].as_str().unwrap_or_default();
            if !wanted(matcher) {
                return None;
            }
            let command = group_hooks(&group)
                .filter(|hook| is_graces(hook))
                .find_map(|hook| split_command(command(hook)?))?;
            Some(InstalledHook {
                matcher: matcher.to_string(),
                command,
            })
        })
}

/// Adding `.claude/settings.local.json` to the project's `.gitignore`, when
/// the project is in a git repository that doesn't ignore it yet: Grace's
/// entries name a folder on this computer. `None` when git isn't there, the
/// folder isn't in a repository, or git already ignores the file. Git runs
/// locally.
pub fn gitignore_change(project: &Path) -> Option<PlannedChange> {
    let status = process::git(project)?
        .args(["check-ignore", "-q", "--", IGNORE_LINE])
        .stdout(Stdio::null())
        .status()
        .ok()?;
    // 0: ignored already. 1: not ignored. Anything else: not a repository.
    if status.code() != Some(1) {
        return None;
    }
    let path = project.join(".gitignore");
    let before = files::instructions(project, ".gitignore").ok()?;
    let after = keep::append_line(before.as_deref().unwrap_or_default(), IGNORE_LINE);
    Some(PlannedChange {
        file: ".gitignore".into(),
        path: path.display().to_string(),
        summary: format!(
            "Add {IGNORE_LINE} to .gitignore, so this computer's Claude Code settings stay out of git"
        ),
        before,
        after,
        optional: true,
        structural: Some(Structural::RemoveLine(IGNORE_LINE.into())),
    })
}

/// What giving the project the hooks in `plan` would change: the settings
/// file, and `.gitignore` when the settings aren't kept out of git yet.
/// Empty when the hooks are already so.
pub fn planned(project: &Path, cli: &Path, plan: &HookPlan) -> Result<Vec<PlannedChange>> {
    let path = settings_path(project);
    let current = read_text(&path)?;
    let Some(after) = with_grace_hooks(current.as_deref(), cli, plan)? else {
        return Ok(Vec::new());
    };
    let before_plan = current.as_deref().map(installed).unwrap_or_default();
    let mut planned = vec![PlannedChange {
        file: "settings.local.json".into(),
        path: path.display().to_string(),
        summary: summary(&before_plan, plan),
        before: current,
        after,
        optional: false,
        structural: Some(Structural::RemoveClaudeHooks {
            before: before_plan,
            after: plan.clone(),
        }),
    }];
    if *plan != HookPlan::default() {
        planned.extend(gitignore_change(project));
    }
    Ok(planned)
}

/// The self-test of Grace's hook as Claude Code would run it in `project`:
/// each block's sample call goes through the command in the settings, and
/// counts as let through when the entry leaves out the call's tool. A
/// settings file can name any program, so Grace runs the command only when
/// it starts Grace's own: the copy in `grace_home`, or the one running now.
pub fn self_test(project: &Path, grace_home: &Path) -> Result<Vec<SelfTestResult>> {
    let current = read_text(&settings_path(project))?;
    let found = current.as_deref().and_then(installed_hook);
    let own = found.as_ref().is_some_and(|hook| {
        let asked = format!("{MARK} pre-tool-use");
        runs_grace(&hook.command, grace_home, &asked)
    });
    hook::self_test(ToolId::ClaudeCode, project, &|tool| match &found {
        None => Err("Grace's hook isn't in Claude Code's settings for this project.".into()),
        Some(_) if !own => Err(FOREIGN.into()),
        Some(hook) if !covers(&hook.matcher, tool) => Err(format!(
            "Claude Code doesn't run Grace's hook for {tool} calls in this project."
        )),
        Some(hook) => Ok(hook.command.clone()),
    })
}

/// Whether a new session in `project` gets its brief, tried through the entry
/// in Claude Code's settings with a made-up one. `None` when the brief is off;
/// otherwise the reason when it wouldn't arrive, or couldn't be tried: by then
/// the switch is made, so that's never a failure of its own.
pub fn test_brief(project: &Path, grace_home: &Path) -> Option<Result<(), String>> {
    try_brief(project, grace_home)
        .unwrap_or_else(|err| Some(Err(format!("Grace couldn't try it: {err:#}."))))
}

fn try_brief(project: &Path, grace_home: &Path) -> Result<Option<Result<(), String>>> {
    let current = read_text(&settings_path(project))?.unwrap_or_default();
    if !installed(&current).session_start_brief {
        return Ok(None);
    }
    let asked = format!("{MARK} session-start");
    let entry = installed_entry(&current, "SessionStart", |matcher| matcher == BRIEF);
    Ok(Some(match entry {
        Some(hook) if runs_grace(&hook.command, grace_home, &asked) => {
            hook::test_brief(ToolId::ClaudeCode, project, &hook.command)?
        }
        _ => Err(FOREIGN.into()),
    }))
}

fn summary(before: &HookPlan, plan: &HookPlan) -> String {
    let mut purposes = Vec::new();
    if plan.pre_tool_use.is_some() {
        purposes.push("refuse tool calls that break a blocked rule");
    }
    if plan.session_start_compact {
        purposes.push("re-send pinned rules after a compaction");
    }
    if plan.session_start_brief {
        purposes.push("tell new sessions where you left off");
    }
    if purposes.is_empty() {
        return "Take Grace's hooks out of Claude Code".into();
    }
    hooks_file::summary("Claude Code", *before != HookPlan::default(), &purposes)
}

/// Whether a hook entry's matcher covers `tool`, as Claude Code reads it:
/// empty or `*` covers every tool; anything else is a pattern for the name.
fn covers(matcher: &str, tool: &str) -> bool {
    matcher.is_empty()
        || matcher == "*"
        || Regex::new(&format!("^(?:{matcher})$")).is_ok_and(|names| names.is_match(tool))
}

fn parse(current: Option<&str>) -> Result<Map<String, Value>> {
    hooks_file::parse(current, "settings.local.json", "Claude Code")
}

fn is_graces(hook: &Value) -> bool {
    command(hook).is_some_and(|command| hooks_file::is_graces(command, MARK))
}

/// Every group holding one of Grace's hooks, with its event, in file order.
fn graces_groups(root: &Map<String, Value>) -> Vec<(String, Value)> {
    let Some(Value::Object(events)) = root.get("hooks") else {
        return Vec::new();
    };
    events
        .iter()
        .flat_map(|(event, groups)| {
            groups
                .as_array()
                .into_iter()
                .flatten()
                .filter(|group| group_hooks(group).any(is_graces))
                .map(move |group| (event.clone(), group.clone()))
        })
        .collect()
}

/// Takes Grace's hooks out, with any group, event or `hooks` object that
/// held only them. Whether there were any.
fn remove_graces(root: &mut Map<String, Value>) -> bool {
    let Some(Value::Object(events)) = root.get_mut("hooks") else {
        return false;
    };
    let mut removed = false;
    events.retain(|_, groups| {
        let Value::Array(groups) = groups else {
            return true;
        };
        let had_groups = !groups.is_empty();
        groups.retain_mut(|group| {
            let Some(Value::Array(hooks)) = group.get_mut("hooks") else {
                return true;
            };
            let had = hooks.len();
            hooks.retain(|hook| !is_graces(hook));
            if hooks.len() == had {
                return true;
            }
            removed = true;
            !hooks.is_empty()
        });
        !(had_groups && groups.is_empty())
    });
    if removed && events.is_empty() {
        root.retain(|key, _| key != "hooks");
    }
    removed
}
