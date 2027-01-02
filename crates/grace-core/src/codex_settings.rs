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
use crate::hook::{self, SelfTestResult};
use crate::hooks_file::{
    self, Style, command, group_hooks, program_is_there, read_text, runs_grace, split_command,
};
use crate::{ToolId, hooklog, paths, timefmt};
use anyhow::Result;
use regex::Regex;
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
    /// It isn't in Codex's settings, or the program it names is gone.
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

impl HookStates {
    /// Why Codex doesn't check calls with Grace, and what to do about it.
    pub fn check_problem(self) -> Option<String> {
        PRE_TOOL_USE.problem(self.pre_tool_use)
    }

    /// Why Codex's new chats don't get Grace's note, and what to do about it.
    pub fn note_problem(self) -> Option<String> {
        SESSION_START.problem(self.session_start)
    }
}

/// One of Grace's hooks.
struct Hook {
    /// What people know it as.
    name: &'static str,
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
    name: "Grace's safety check",
    event: "PreToolUse",
    key: "pre_tool_use",
    argument: "pre-tool-use",
    matcher: Some("Bash|apply_patch"),
    says: "Checking your rules with Grace",
};

const SESSION_START: Hook = Hook {
    name: "Grace's note",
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

    /// Why Codex doesn't run it in this state, and what to do about it.
    fn problem(&self, state: HookState) -> Option<String> {
        let Hook { name, says, .. } = self;
        Some(match state {
            HookState::On => return None,
            HookState::Off => format!("{name} isn't on in Codex."),
            HookState::Waiting => format!(
                "{name} is waiting in Codex for your Trust. Open Settings > Hooks there, and press Trust beside “{says}”."
            ),
            HookState::SwitchedOff => format!(
                "{name} is switched off in Codex. Switch it on again there, under Settings > Hooks."
            ),
        })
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
    format!("{} {MARK} {event}", program(cli))
}

/// A program's path, quoted for the shells that can run a hook.
pub(crate) fn program(cli: &Path) -> String {
    let path = cli.to_string_lossy();
    match cfg!(windows) {
        true => {
            let plain = |c: char| c.is_alphanumeric() || ".-_~:".contains(c);
            let parts = path.split(['/', '\\']).map(|part| match part {
                part if part.chars().all(plain) => part.to_string(),
                part => format!("\"{part}\""),
            });
            parts.collect::<Vec<_>>().join("\\")
        }
        false => hooks_file::quoted(&path),
    }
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
    if !current.contains(MARK) {
        return Ok(None);
    }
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
    installed_as(current, &is_graces)
}

/// The hooks that `own` takes for Grace's.
fn installed_as(current: &str, own: &dyn Fn(&Value) -> bool) -> CodexHooks {
    let root = parse(Some(current)).unwrap_or_default();
    let has = |hook: Hook| {
        let mut groups = groups(&root, hook.event).iter();
        groups.any(|group| group_hooks(group).any(own))
    };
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

/// Those of them that can work, because the program they name is there.
pub(crate) fn running_in(codex_home: &Path) -> CodexHooks {
    let current = read_text(&hooks_path(codex_home)).ok().flatten();
    let works = |own: &Value| is_graces(own) && program_is_there(command(own).and_then(split));
    current
        .map(|current| installed_as(&current, &works))
        .unwrap_or_default()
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

/// The self-test of Grace's hook as Codex would run it: each block's sample
/// call goes through the command in its settings, if that starts Grace's own
/// program. Whether Codex runs it at all, [`states`] knows.
pub fn self_test(
    codex_home: &Path,
    project: &Path,
    grace_home: &Path,
) -> Result<Vec<SelfTestResult>> {
    let own = own_hook(codex_home, &PRE_TOOL_USE, grace_home)?;
    hook::self_test(ToolId::Codex, project, &|tool| match &own {
        Err(why) => Err(why.clone()),
        Ok((matcher, _)) if !covers(matcher.as_deref(), tool) => {
            Err(format!("Codex doesn't run Grace's hook for {tool} calls."))
        }
        Ok((_, command)) => Ok(command.clone()),
    })
}

/// Whether a new chat in `project` gets its note, tried through the entry in
/// Codex's settings with a made-up one. Otherwise why it wouldn't arrive, or
/// couldn't be tried.
pub fn test_brief(codex_home: &Path, project: &Path, grace_home: &Path) -> Result<(), String> {
    let tried = own_hook(codex_home, &SESSION_START, grace_home).and_then(|own| match own {
        Ok((_, command)) => hook::test_brief(ToolId::Codex, project, &command),
        Err(why) => Ok(Err(why)),
    });
    tried.unwrap_or_else(|err| Err(format!("Grace couldn't try it: {err:#}.")))
}

/// This hook of Grace's as Codex has it: its matcher, and its command split
/// into words. Or why Grace can't try it: the settings can name any program.
type OwnHook = Result<(Option<String>, Vec<String>), String>;

fn own_hook(codex_home: &Path, hook: &Hook, grace_home: &Path) -> Result<OwnHook> {
    let current = read_text(&hooks_path(codex_home))?;
    let root = parse(current.as_deref()).unwrap_or_default();
    let own = groups(&root, hook.event).iter().find_map(|group| {
        let own = group_hooks(group).find(|own| is_graces(own))?;
        Some((group["matcher"].as_str(), command(own)?))
    });
    let Some((matcher, command)) = own else {
        return Ok(Err("Grace's hook isn't in Codex's settings.".into()));
    };
    let asked = format!("{MARK} {}", hook.argument);
    let command = split(command).filter(|command| runs_grace(command, grace_home, &asked));
    Ok(command
        .map(|command| (matcher.map(str::to_string), command))
        .ok_or_else(|| {
            "Codex's settings run another program as Grace's hook, so Grace didn't run it.".into()
        }))
}

/// Whether Codex runs a hook with this matcher for `tool`: for these names,
/// or else for those that a pattern is found in. An edit has three.
fn covers(matcher: Option<&str>, tool: &str) -> bool {
    let Some(matcher) = matcher.filter(|matcher| !["", "*"].contains(matcher)) else {
        return true;
    };
    let names = match tool {
        "apply_patch" => vec![tool, "Edit", "Write"],
        _ => vec![tool],
    };
    let plain = |c: char| c.is_ascii_alphanumeric() || "_|".contains(c);
    match matcher.chars().all(plain) {
        true => matcher.split('|').any(|name| names.contains(&name)),
        false => {
            Regex::new(matcher).is_ok_and(|pattern| names.iter().any(|name| pattern.is_match(name)))
        }
    }
}

/// A command as [`hook_command`] writes it, split into words. `None` for one
/// that a shell would read something else into.
pub(crate) fn split(command: &str) -> Option<Vec<String>> {
    if !cfg!(windows) {
        return split_command(command);
    }
    let (mut words, mut word, mut quoted) = (Vec::new(), String::new(), false);
    for c in command.chars() {
        match c {
            '"' => quoted = !quoted,
            '$' | '`' | '%' => return None,
            '\'' | '&' | '|' | ';' | '<' | '>' | '(' | ')' | '^' if !quoted => return None,
            c if c.is_whitespace() && !quoted => words.push(std::mem::take(&mut word)),
            c => word.push(c),
        }
    }
    words.push(word);
    words.retain(|word| !word.is_empty());
    (!quoted && !words.is_empty()).then_some(words)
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
        let names = (hook.event, hook.key);
        let ran = || written.is_some_and(|written| has_run(&hook, grace_home, written));
        state_in(&settings, &file, &root, names, &is_graces, &ran)
    };
    HookStates {
        pre_tool_use: state(PRE_TOOL_USE),
        session_start: state(SESSION_START),
    }
}

/// The same for the hook with these names of its event that `own` picks, which
/// touches the file `ran` each time it runs.
pub(crate) fn state_of(
    codex_home: &Path,
    root: &Map<String, Value>,
    names: (&str, &str),
    own: &dyn Fn(&Value) -> bool,
    ran: &Path,
) -> HookState {
    let file = hooks_path(codex_home);
    let settings = fs::read_to_string(codex_home.join("config.toml")).ok();
    let settings: DocumentMut = settings
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    let changed = |path: &Path| fs::metadata(path).and_then(|file| file.modified()).ok();
    let has_run =
        || matches!((changed(ran), changed(&file)), (Some(ran), Some(file)) if ran > file);
    state_in(&settings, &file, root, names, own, &has_run)
}

fn state_in(
    settings: &DocumentMut,
    file: &Path,
    root: &Map<String, Value>,
    names: (&str, &str),
    own: &dyn Fn(&Value) -> bool,
    has_run: &dyn Fn() -> bool,
) -> HookState {
    let Some((place, trusted)) = find(root, names, own) else {
        return HookState::Off;
    };
    let known = known(settings, file, &place);
    let says = |key: &str| known.and_then(|known| known.get(key));
    if hooks_are_off(settings) || says("enabled").and_then(Item::as_bool) == Some(false) {
        HookState::SwitchedOff
    } else if says("trusted_hash").and_then(Item::as_str) == Some(trusted.as_str()) || has_run() {
        HookState::On
    } else {
        HookState::Waiting
    }
}

/// Where Grace's hook is, as Codex names the place, and what Codex's settings
/// say beside it once it's trusted.
fn find(
    root: &Map<String, Value>,
    (event, key): (&str, &str),
    is_own: &dyn Fn(&Value) -> bool,
) -> Option<(String, String)> {
    let groups = groups(root, event).iter().enumerate();
    groups
        .flat_map(|(n, group)| group_hooks(group).enumerate().map(move |at| (n, group, at)))
        .find(|(_, _, (_, own))| is_own(own))
        .map(|(group_no, group, (hook_no, own))| {
            let place = format!("{key}:{group_no}:{hook_no}");
            (place, fingerprint(key, &group["matcher"], own))
        })
}

/// Codex's fingerprint of a hook: of its JSON with every key in order.
fn fingerprint(event: &str, matcher: &Value, hook: &Value) -> String {
    let mut own = Map::new();
    own.insert("async".into(), json!(hook["async"] == true));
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
    command(hook).is_some_and(|command| hooks_file::is_graces(command, MARK))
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

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// Grace runs the command in a self-test, so she passes over one that a
    /// shell would read something else into.
    #[test]
    fn splits_only_plain_commands() {
        let words = split(r#""C:\Maple & Moss\grace.exe" hook codex"#).unwrap();
        assert_eq!(words, [r"C:\Maple & Moss\grace.exe", "hook", "codex"]);
        for other in [
            "\"%TEMP%\\grace.exe\" hook",
            "\"$HOME/grace.exe\" hook",
            "\"`x`\" hook",
            "grace.exe hook & del x",
            "\"grace.exe hook",
            "",
        ] {
            assert_eq!(split(other), None, "{other}");
        }
    }
}
