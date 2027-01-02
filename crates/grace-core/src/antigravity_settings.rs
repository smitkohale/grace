//! Grace's hooks in Antigravity's own `hooks.json`, in `~/.gemini/config`:
//! once for all projects, in a group of their own. Off until the person turns
//! them on. They follow Antigravity's guide, and nobody has tried them in the
//! real app, so everything that offers them says so.

use crate::adapters::antigravity::tools;
use crate::changes::{self, Structural};
use crate::connect::PlannedChange;
use crate::discover::DiscoveryEnv;
use crate::fixes::{AppliedSwitch, SwitchPlan};
use crate::hook::{self, SelfTestResult};
use crate::hooks::Hooks;
use crate::hooks_file::{self, read_text, runs_grace};
use crate::store::Store;
use crate::{ToolId, codex_settings, json_text, sidecar};
use anyhow::{Result, bail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const FILE: &str = "hooks.json";
/// The group's name, which Antigravity's guide leaves to whoever adds it.
const GROUP: &str = "grace";
/// What marks a hook as Grace's own.
const MARK: &str = "hook antigravity";
/// How many seconds Antigravity waits for Grace's hook.
const TIMEOUT: u64 = 5;
pub const UNTRIED: &str = "Not tried in the real app yet.";

pub fn hooks_path(gemini_home: &Path) -> PathBuf {
    gemini_home.join("config").join(FILE)
}

/// The hooks as Grace writes them. Antigravity runs them through `cmd /c` on
/// Windows, which reads a path quoted part by part like Codex's shells do.
fn group(cli: &Path) -> Value {
    let hook = |event: &str| {
        json!({
            "type": "command",
            "command": format!("{} {MARK} {event}", codex_settings::program(cli)),
            "timeout": TIMEOUT,
        })
    };
    let calls = [&[tools::RUN_COMMAND][..], &tools::EDITS]
        .concat()
        .join("|");
    json!({
        "PreToolUse": [{ "matcher": calls, "hooks": [hook("pre-tool-use")] }],
        "PreInvocation": [hook("pre-invocation")],
    })
}

/// What's under Grace's name in the file, if it's hers.
fn own(current: Option<&str>) -> Result<Option<Value>> {
    // Its groups have no "hooks" around them, so only the JSON is checked.
    let root = hooks_file::parse(current, FILE, "Antigravity")?;
    let Some(there) = root.get(GROUP) else {
        return Ok(None);
    };
    match there.to_string().contains(MARK) {
        true => Ok(Some(there.clone())),
        false => {
            bail!("Antigravity already has other hooks called “{GROUP}”, so Grace changed nothing.")
        }
    }
}

/// The file with Grace's hooks, or without them. `None` when it's so already.
pub(crate) fn with_hooks(current: Option<&str>, cli: &Path, on: bool) -> Result<Option<String>> {
    let there = own(current);
    if !on {
        // Someone else's, or none: nothing of Grace's to take out.
        let text = current.filter(|_| matches!(there, Ok(Some(_))));
        return Ok(text.and_then(|text| json_text::take(text, &[], GROUP)));
    }
    let wanted = group(cli);
    if there?.as_ref() == Some(&wanted) {
        return Ok(None);
    }
    let text = current.filter(|text| !text.trim().is_empty());
    Ok(json_text::put(text.unwrap_or("{}\n"), &[], GROUP, &wanted))
}

/// The file without Grace's hooks, or `None` when they aren't in it.
pub fn without_grace_hooks(current: &str) -> Result<Option<String>> {
    with_hooks(Some(current), Path::new(""), false)
}

/// Whether Grace's hooks are in Antigravity's settings. Whether it runs them,
/// only its own log or Grace's can show.
pub fn is_on(gemini_home: &Path) -> Result<bool> {
    let current = read_text(&hooks_path(gemini_home))?;
    Ok(own(current.as_deref()).is_ok_and(|own| own.is_some()))
}

/// What turning the hooks on or off changes: nothing when they're so already.
pub(crate) fn planned(gemini_home: &Path, cli: &Path, on: bool) -> Result<Option<PlannedChange>> {
    let path = hooks_path(gemini_home);
    let current = read_text(&path)?;
    let Some(after) = with_hooks(current.as_deref(), cli, on)? else {
        return Ok(None);
    };
    let before = own(current.as_deref()).is_ok_and(|own| own.is_some());
    Ok(Some(PlannedChange {
        file: FILE.into(),
        path: path.display().to_string(),
        summary: match on {
            true => format!(
                "Add Grace's hooks to Antigravity, to refuse tool calls that break a blocked rule and tell new chats where you left off. They cover all your projects. {UNTRIED}"
            ),
            false => "Take Grace's hooks out of Antigravity".to_string(),
        },
        before: current,
        after,
        optional: false,
        structural: Some(Structural::AntigravityHooks { before }),
    }))
}

pub fn plan(env: &DiscoveryEnv, hooks: &Hooks, on: bool) -> Result<SwitchPlan> {
    if on {
        hooks.ready()?;
    }
    let cli = sidecar::installed_cli(&env.grace_home);
    let change = planned(&env.gemini_home, &cli, on)?;
    Ok(SwitchPlan {
        on,
        summary: match on {
            true => format!(
                "Have Antigravity ask Grace before it runs a command or changes a file, in all your projects. {UNTRIED}"
            ),
            false => "Stop Antigravity asking Grace before it runs something.".to_string(),
        },
        changes: change.into_iter().collect(),
    })
}

pub fn apply(
    store: &mut Store,
    env: &DiscoveryEnv,
    hooks: &Hooks,
    on: bool,
) -> Result<AppliedSwitch> {
    let plan = plan(env, hooks, on)?;
    let Some(change) = plan.changes.into_iter().next() else {
        return Ok(AppliedSwitch {
            group_id: None,
            changes: Vec::new(),
        });
    };
    if on {
        hooks.install_program()?;
    }
    let group = changes::begin_group(store, &change.summary)?;
    let write = changes::Write {
        path: Path::new(&change.path),
        contents: &change.after,
        summary: &change.summary,
        group: Some(group),
        structural: change.structural.clone(),
    };
    let change = changes::write(store, &env.grace_home, &write)?;
    Ok(AppliedSwitch {
        group_id: change.is_some().then_some(group),
        changes: change.into_iter().collect(),
    })
}

/// Sends each block's sample call through the hook as Antigravity's settings
/// have it. That shows Grace's side works, not that Antigravity runs it.
pub fn self_test(
    gemini_home: &Path,
    project: &Path,
    grace_home: &Path,
) -> Result<Vec<SelfTestResult>> {
    let current = read_text(&hooks_path(gemini_home))?;
    let own = own(current.as_deref())?.unwrap_or_default();
    let command = own["PreToolUse"][0]["hooks"][0]["command"].as_str();
    let installed = match command.map(codex_settings::split) {
        None => Err("Grace's hook isn't in Antigravity's settings.".to_string()),
        Some(words) => words.filter(|words| runs_grace(words, grace_home, &format!("{MARK} pre-tool-use"))).ok_or_else(|| {
            "Antigravity's settings run another program as Grace's hook, so Grace didn't run it."
                .to_string()
        }),
    };
    hook::self_test(ToolId::Antigravity, project, &|_| installed.clone())
}
