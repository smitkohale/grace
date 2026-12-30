//! Grace's entries in Codex's own `hooks.json`, in its folder (`~/.codex`).
//! They cover every project: what gets refused is up to each project's rules.
//! Their words never change, because Codex runs a hook only once the person
//! has pressed Trust for it, and asks again when it's different.
//!
//! Codex knows a hook by its place in the file. So Grace's go last, and an
//! empty group stays where one was taken out in front of someone else's.

use crate::changes::Structural;
use crate::connect::PlannedChange;
use crate::fingerprint::sha256;
use crate::hooks_file::{self, Style, command, group_hooks, read_text};
use crate::{ToolId, hooklog, paths, timefmt};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item};

const FILE: &str = "hooks.json";
/// What marks a hook as Grace's own.
const MARK: &str = "hook codex";
/// How many seconds Codex waits for Grace's hook.
const TIMEOUT: u64 = 5;

/// Which of Grace's hooks are in Codex's settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexHooks {
    /// Checks commands and edits against the rules with Block on.
    pub pre_tool_use: bool,
    /// Tells a new session where you left off, and sends pinned rules again
    /// after a compaction.
    pub session_start: bool,
}

/// Whether Codex runs one of Grace's hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookState {
    /// It isn't in Codex's settings.
    Off,
    /// Someone switched it off in Codex, or all hooks.
    SwitchedOff,
    /// Codex passes over it until someone presses Trust there.
    Waiting,
    On,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct HookStates {
    pub pre_tool_use: HookState,
    pub session_start: HookState,
}

/// One of Grace's hooks.
struct Hook {
    /// The event's name in the file, and in Codex's own settings.
    event: &'static str,
    key: &'static str,
    argument: &'static str,
    /// The tools that Codex runs it for. Every shell is `Bash` there.
    matcher: Option<&'static str>,
    /// What Codex says while it runs, and beside its Trust button.
    says: &'static str,
}

const PRE_TOOL_USE: Hook = Hook {
    event: "PreToolUse",
    key: "pre_tool_use",
    argument: "pre-tool-use",
    matcher: Some("Bash|apply_patch"),
    says: "Checking your rules with Grace",
};

const SESSION_START: Hook = Hook {
    event: "SessionStart",
    key: "session_start",
    argument: "session-start",
    matcher: None,
    says: "Getting your notes from Grace",
};

impl Hook {
    /// The hook in a group of its own, as Grace writes it.
    fn group(&self, cli: &Path) -> Value {
        let hook = json!({
            "type": "command",
            "command": hook_command(cli, self.argument),
            "timeout": TIMEOUT,
            "statusMessage": self.says,
        });
        match self.matcher {
            Some(tools) => json!({ "matcher": tools, "hooks": [hook] }),
            None => json!({ "hooks": [hook] }),
        }
    }
}

pub fn hooks_path(codex_home: &Path) -> PathBuf {
    codex_home.join(FILE)
}

/// The command Codex runs for `event`: the CLI's path, then `hook codex
/// EVENT`. Codex runs it in the chat's own shell. On Windows that can be
/// PowerShell or cmd, and only a path whose parts are quoted one by one starts
/// a program in both.
pub fn hook_command(cli: &Path, event: &str) -> String {
    let path = cli.to_string_lossy();
    let program = match cfg!(windows) {
        true => {
            let plain = |c: char| c.is_alphanumeric() || ".-_~:".contains(c);
            let parts = path.split(['/', '\\']).map(|part| match part {
                part if part.chars().all(plain) => part.to_string(),
                part => format!("\"{part}\""),
            });
            parts.collect::<Vec<_>>().join("\\")
        }
        false => hooks_file::quoted(&path),
    };
    format!("{program} {MARK} {event}")
}

/// Codex's hooks with exactly the `wanted` ones as Grace's, or `None` when
/// they're already so. `current` is the file's text, `None` when there's no
/// file yet.
pub fn with_grace_hooks(
    current: Option<&str>,
    cli: &Path,
    wanted: CodexHooks,
) -> Result<Option<String>> {
    let mut root = parse(current)?;
    let mut changed = false;
    for (hook, wanted) in [
        (PRE_TOOL_USE, wanted.pre_tool_use),
        (SESSION_START, wanted.session_start),
    ] {
        changed |= match wanted {
            true => put(&mut root, hook.event, hook.group(cli)),
            false => take_out(&mut root, hook.event),
        };
    }
    match changed {
        true => Style::of(current).write(&root).map(Some),
        false => Ok(None),
    }
}

/// Codex's hooks with one change's part of Grace's taken out. `before` and
/// `after` are hers as that change found and left them, and `needed` those
/// that the projects need once it's undone. One that someone took out since
/// stays out, unless that change did it. `None` when nothing needs to change.
pub fn with_change_undone(
    current: &str,
    cli: &Path,
    before: CodexHooks,
    after: CodexHooks,
    needed: CodexHooks,
) -> Result<Option<String>> {
    let wanted = undone(installed(current), before, after, needed);
    with_grace_hooks(Some(current), cli, wanted)
}

/// Which of the hooks that are there `now` stay, and which come back, when the
/// change from `before` to `after` is undone.
pub(crate) fn undone(
    now: CodexHooks,
    before: CodexHooks,
    after: CodexHooks,
    needed: CodexHooks,
) -> CodexHooks {
    let one = |of: fn(CodexHooks) -> bool| {
        let took_out = of(before) && !of(after);
        (of(now) || took_out) && of(needed)
    };
    CodexHooks {
        pre_tool_use: one(|hooks| hooks.pre_tool_use),
        session_start: one(|hooks| hooks.session_start),
    }
}

/// Codex's hooks without Grace's, or `None` when there are none.
pub fn without_grace_hooks(current: &str) -> Result<Option<String>> {
    let mut root = parse(Some(current))?;
    let mut changed = take_out(&mut root, PRE_TOOL_USE.event);
    changed |= take_out(&mut root, SESSION_START.event);
    match changed {
        true => Style::of(Some(current)).write(&root).map(Some),
        false => Ok(None),
    }
}

/// Grace's hooks in the file as it is. Nothing for one that Grace can't read.
pub fn installed(current: &str) -> CodexHooks {
    let root = parse(Some(current)).unwrap_or_default();
    let has = |hook: Hook| groups(&root, hook.event).iter().any(has_graces);
    CodexHooks {
        pre_tool_use: has(PRE_TOOL_USE),
        session_start: has(SESSION_START),
    }
}

/// Grace's hooks in Codex's settings as they are.
pub fn installed_in(codex_home: &Path) -> Result<CodexHooks> {
    let current = read_text(&hooks_path(codex_home))?;
    Ok(current.as_deref().map(installed).unwrap_or_default())
}

/// What giving Codex the `wanted` hooks of Grace's would change: nothing when
/// they're already so.
pub fn planned(codex_home: &Path, cli: &Path, wanted: CodexHooks) -> Result<Option<PlannedChange>> {
    let path = hooks_path(codex_home);
    let current = read_text(&path)?;
    let Some(after) = with_grace_hooks(current.as_deref(), cli, wanted)? else {
        return Ok(None);
    };
    let before = current.as_deref().map(installed).unwrap_or_default();
    Ok(Some(PlannedChange {
        file: FILE.into(),
        path: path.display().to_string(),
        summary: summary(before, wanted),
        before: current,
        after,
        optional: false,
        structural: Some(Structural::RemoveCodexHooks {
            before,
            after: wanted,
        }),
    }))
}

fn summary(before: CodexHooks, wanted: CodexHooks) -> String {
    let mut purposes = Vec::new();
    if wanted.pre_tool_use {
        purposes.push("refuse tool calls that break a blocked rule");
    }
    if wanted.session_start {
        purposes.push("tell new sessions where you left off");
    }
    if purposes.is_empty() {
        return "Take Grace's hook out of Codex".into();
    }
    let what = hooks_file::summary("Codex", before != CodexHooks::default(), &purposes);
    match wanted.pre_tool_use && !before.pre_tool_use {
        // It costs something in projects that have nothing to do with it.
        true => format!(
            "{what}. Codex has one list of hooks for all your projects, so it asks Grace before every command. That takes about a quarter of a second."
        ),
        false => what,
    }
}

/// Whether Codex runs Grace's hooks, from its own settings. Should it ever
/// tell a changed hook in another way, one that has run is trusted all the
/// same, and Grace's log says so.
pub fn states(codex_home: &Path, grace_home: &Path) -> HookStates {
    let file = hooks_path(codex_home);
    let current = read_text(&file).ok().flatten();
    let root = parse(current.as_deref()).unwrap_or_default();
    let settings = fs::read_to_string(codex_home.join("config.toml")).ok();
    let settings: DocumentMut = settings
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    let written = fs::metadata(&file).and_then(|file| file.modified()).ok();
    let written = written.and_then(timefmt::system_time_ms);
    let state = |hook: Hook| {
        let Some((place, trusted)) = find(&root, &hook) else {
            return HookState::Off;
        };
        let known = known(&settings, &file, &place);
        let says = |key: &str| known.and_then(|known| known.get(key));
        if hooks_are_off(&settings) || says("enabled").and_then(Item::as_bool) == Some(false) {
            HookState::SwitchedOff
        } else if says("trusted_hash").and_then(Item::as_str) == Some(trusted.as_str())
            || written.is_some_and(|written| has_run(&hook, grace_home, written))
        {
            HookState::On
        } else {
            HookState::Waiting
        }
    };
    HookStates {
        pre_tool_use: state(PRE_TOOL_USE),
        session_start: state(SESSION_START),
    }
}

/// Where Grace's hook is, as Codex names the place, and what Codex's settings
/// say beside it once it's trusted.
fn find(root: &Map<String, Value>, hook: &Hook) -> Option<(String, String)> {
    let groups = groups(root, hook.event).iter().enumerate();
    groups
        .flat_map(|(n, group)| group_hooks(group).enumerate().map(move |at| (n, group, at)))
        .find(|(_, _, (_, own))| is_graces(own))
        .map(|(group_no, group, (hook_no, own))| {
            let place = format!("{}:{group_no}:{hook_no}", hook.key);
            (place, fingerprint(hook.key, &group["matcher"], own))
        })
}

/// Codex's fingerprint of a hook: of its JSON with every key in order.
fn fingerprint(event: &str, matcher: &Value, hook: &Value) -> String {
    let mut own = Map::new();
    own.insert("async".into(), json!(false));
    for key in ["command", "statusMessage", "timeout"] {
        if let Some(value) = hook.get(key) {
            own.insert(key.into(), value.clone());
        }
    }
    own.insert("type".into(), json!("command"));
    let mut whole = Map::new();
    whole.insert("event_name".into(), json!(event));
    whole.insert("hooks".into(), json!([own]));
    if matcher.is_string() {
        whole.insert("matcher".into(), matcher.clone());
    }
    format!(
        "sha256:{}",
        sha256(Value::from(whole).to_string().as_bytes())
    )
}

/// What Codex's settings say about the hook at `place` in `file`.
fn known<'s>(settings: &'s DocumentMut, file: &Path, place: &str) -> Option<&'s Item> {
    let same = |path: &Path| paths::folder_key(&path.to_string_lossy());
    let files = [Some(file.to_path_buf()), fs::canonicalize(file).ok()];
    let files: Vec<String> = files.iter().flatten().map(|file| same(file)).collect();
    let states = settings.get("hooks")?.get("state")?.as_table_like()?;
    states.iter().find_map(|(key, state)| {
        let path = key.strip_suffix(place)?.strip_suffix(':')?;
        files.contains(&paths::folder_key(path)).then_some(state)
    })
}

/// Whether Codex's settings switch every hook off. It had another name for
/// the switch once, which still works.
fn hooks_are_off(settings: &DocumentMut) -> bool {
    let features = settings.get("features");
    ["hooks", "codex_hooks"].iter().any(|name| {
        features
            .and_then(|features| features.get(name)?.as_bool())
            .is_some_and(|on| !on)
    })
}

/// Whether Codex has run the hook since `since_ms`, as Grace's log has it.
fn has_run(hook: &Hook, grace_home: &Path, since_ms: i64) -> bool {
    let log = hooklog::read_since(grace_home, since_ms).unwrap_or_default();
    log.entries.iter().any(|entry| {
        entry.ai == ToolId::Codex
            && (entry.tool == SESSION_START.event) == (hook.event == SESSION_START.event)
    })
}

fn parse(current: Option<&str>) -> Result<Map<String, Value>> {
    hooks_file::parse(current, FILE, "Codex")
}

fn is_graces(hook: &Value) -> bool {
    command(hook).is_some_and(|command| command.contains(MARK))
}

fn has_graces(group: &Value) -> bool {
    group_hooks(group).any(is_graces)
}

fn groups<'r>(root: &'r Map<String, Value>, event: &str) -> &'r [Value] {
    let groups = root.get("hooks").and_then(|events| events.get(event));
    groups.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// What stays where a hook was.
fn empty() -> Value {
    json!({ "hooks": [] })
}

/// Puts Grace's hook where it is already, or in a place left empty, or else
/// last. Whether that changed anything.
fn put(root: &mut Map<String, Value>, event: &str, wanted: Value) -> bool {
    let events = root.entry("hooks").or_insert_with(|| json!({}));
    let Some(groups) = events
        .as_object_mut()
        .map(|events| events.entry(event).or_insert_with(|| json!([])))
        .and_then(Value::as_array_mut)
    else {
        return false;
    };
    let before = groups.clone();
    let own = groups.iter().position(has_graces);
    let place = own.or_else(|| groups.iter().position(|group| *group == empty()));
    match place {
        // Someone's own hook is in there too, so only Grace's changes.
        Some(place) if !group_hooks(&groups[place]).all(is_graces) => {
            let hooks = groups[place]["hooks"].as_array_mut();
            for hook in hooks.into_iter().flatten().filter(|hook| is_graces(hook)) {
                *hook = wanted["hooks"][0].clone();
            }
        }
        Some(place) => groups[place] = wanted,
        None => groups.push(wanted),
    }
    let others = groups.iter_mut().enumerate();
    for (_, group) in others.filter(|(n, _)| place.is_some_and(|place| *n != place)) {
        clear(group);
    }
    *groups != before
}

/// Takes Grace's hooks for `event` out, and what was only there for them.
/// Whether there were any.
fn take_out(root: &mut Map<String, Value>, event: &str) -> bool {
    let Some(Value::Object(events)) = root.get_mut("hooks") else {
        return false;
    };
    let Some(Value::Array(groups)) = events.get_mut(event) else {
        return false;
    };
    if !groups.iter().any(has_graces) {
        return false;
    }
    groups.iter_mut().for_each(clear);
    while groups.last() == Some(&empty()) {
        groups.pop();
    }
    if groups.is_empty() {
        events.retain(|key, _| key != event);
    }
    if events.is_empty() {
        root.retain(|key, _| key != "hooks");
    }
    true
}

/// Takes Grace's hooks out of a group. It stays, so the ones after it keep
/// their place.
fn clear(group: &mut Value) {
    if !has_graces(group) {
        return;
    }
    if let Some(Value::Array(hooks)) = group.get_mut("hooks") {
        hooks.retain(|hook| !is_graces(hook));
        if hooks.is_empty() {
            *group = empty();
        }
    }
}
