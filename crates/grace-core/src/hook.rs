//! Grace's hook for Claude Code (design §6). Claude Code runs `grace hook
//! claude-code pre-tool-use` before each tool call the project's blocks
//! cover, and `grace hook claude-code session-start` after a compaction, or
//! when a session starts in a project with the brief on. What's different for
//! Codex is in [`codex`], and for Antigravity in [`antigravity`].
//!
//! The hook reads only the project's `.grace/keep.toml` and its brief, writes
//! only its log and per-session notes under `~/.grace`, and never opens the
//! database.
//! When something of Grace's own goes wrong, the call goes ahead and the
//! error goes to the log: a broken Grace never stops someone's work.

pub mod antigravity;
pub mod codex;
mod sample;

use crate::briefs;
use crate::checks::{COMMAND_TOOLS, Call, Check, CheckKind, Compiled, OrderState};
use crate::hooklog::{self, Decision, Entry};
use crate::keep::{self, Keep, Rule};
use crate::process;
use crate::redact::{Redactor, truncate_chars};
use crate::{ToolId, timefmt};
use anyhow::{Context as _, Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What Claude Code and Codex send a hook on stdin: the fields Grace uses.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct HookInput {
    pub session_id: String,
    /// The session's own file.
    pub transcript_path: Option<PathBuf>,
    /// In Codex, the folder the command runs in, not always the chat's own.
    pub cwd: Option<PathBuf>,
    pub hook_event_name: String,
    pub tool_name: Option<String>,
    pub tool_input: Value,
    pub tool_use_id: Option<String>,
    /// For SessionStart: `startup`, `resume`, `clear` or `compact`, and
    /// `fork` in Codex.
    pub source: Option<String>,
}

/// What the hook tells the AI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Refuse the call, in the rule's own words: "R1: Use pnpm, never npm.".
    Deny {
        rule_id: String,
        reason: String,
        matched: String,
    },
    /// Say nothing, so the call goes ahead.
    Allow,
    /// Add this to the model's context.
    Context(String),
}

/// The nearest folder at or above `start` that has `.grace/keep.toml`.
pub fn find_project(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| Keep::path_for(dir).is_file())
        .map(Path::to_path_buf)
}

/// Decides one PreToolUse call: refuses it when a rule with Block on forbids
/// it, and logs the decision. An error of Grace's own lets the call through.
pub fn pre_tool_use(input: &HookInput, grace_home: &Path) -> Reply {
    let started = Instant::now();
    let tool = input.tool_name.as_deref().unwrap_or_default();
    let project = input.cwd.as_deref().and_then(find_project);
    let outcome = match &project {
        Some(project) => decide(input, tool, project, grace_home),
        None => Ok(Reply::Allow),
    };
    let project = project.as_deref();
    let ai = ToolId::ClaudeCode;
    log(grace_home, ai, input, tool, project, &outcome, started);
    outcome.unwrap_or(Reply::Allow)
}

/// After a compaction, sends the project's pinned rules back to the model in
/// the block's format. Other starts get the project's brief, when it's on.
pub fn session_start(input: &HookInput, grace_home: &Path) -> Reply {
    started(ToolId::ClaudeCode, input, grace_home)
}

fn started(ai: ToolId, input: &HookInput, grace_home: &Path) -> Reply {
    let started = Instant::now();
    let project = input.cwd.as_deref().and_then(find_project);
    let outcome = match (input.source.as_deref(), &project, &input.cwd) {
        (Some("compact"), Some(project), _) => pinned_block(project),
        (Some("startup" | "resume" | "clear"), _, Some(cwd)) => {
            briefs::read(grace_home, cwd).map(|brief| brief.map_or(Reply::Allow, Reply::Context))
        }
        _ => Ok(Reply::Allow),
    };
    let project = project.as_deref();
    let event = "SessionStart";
    log(grace_home, ai, input, event, project, &outcome, started);
    outcome.unwrap_or(Reply::Allow)
}

/// Logs input from the AI that Grace couldn't read. The hook then says
/// nothing, so the call goes ahead.
pub fn unreadable(ai: ToolId, event: &str, error: anyhow::Error, grace_home: &Path) {
    let (input, now) = (HookInput::default(), Instant::now());
    log(grace_home, ai, &input, event, None, &Err(error), now);
}

/// The JSON for a reply to `event` (`PreToolUse` or `SessionStart`), the same
/// for Claude Code and Codex, or `None` when the hook prints nothing.
pub fn reply_json(reply: &Reply, event: &str) -> Option<String> {
    let output = match reply {
        Reply::Deny { reason, .. } if event == "PreToolUse" => json!({
            "hookEventName": event,
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }),
        Reply::Context(text) => json!({ "hookEventName": event, "additionalContext": text }),
        _ => return None,
    };
    Some(json!({ "hookSpecificOutput": output }).to_string())
}

/// One block's self-test: the sample call and whether the hook refused it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SelfTestResult {
    pub rule_id: String,
    /// The sample call's tool, such as `Bash`; empty when there's no sample.
    pub tool: String,
    pub sample: String,
    pub refused: bool,
    pub message: String,
}

/// The command that an AI's settings have as Grace's hook for a tool, or why
/// it runs none.
pub type Installed<'i> = &'i dyn Fn(&str) -> Result<Vec<String>, String>;

/// Sends a sample call for each rule with Block on through the hook as `ai`
/// has it `installed`, and reports whether it refused each one. `GRACE_HOME`
/// points at a temporary folder meanwhile, so the samples don't count as
/// blocks.
pub fn self_test(ai: ToolId, project: &Path, installed: Installed) -> Result<Vec<SelfTestResult>> {
    let blocks = blocks(project)?;
    let home = TempHome::new()?;
    let results = blocks
        .iter()
        .enumerate()
        .map(|(n, block)| {
            let rule_id = block.rule.id.clone();
            let Some((tool, tool_input, sample)) =
                sample::call(&block.check.kind, &block.rule.applies_to, project, &block.compiled)
            else {
                return SelfTestResult {
                    rule_id,
                    tool: String::new(),
                    sample: String::new(),
                    refused: false,
                    message: "Grace couldn't make a sample call from this check, so it can't show the block works.".into(),
                };
            };
            let (tool, tool_input) = match ai {
                ToolId::Codex => codex::as_codex_asks(tool, &tool_input),
                ToolId::Antigravity => antigravity::as_antigravity_asks(tool, &tool_input),
                _ => (tool, tool_input),
            };
            let id = format!("grace-self-test-{n}");
            let input = match ai {
                ToolId::Antigravity => json!({
                    "conversationId": id, "transcriptPath": "", "workspacePaths": [project],
                    "toolCall": { "name": tool, "args": tool_input },
                }),
                _ => json!({
                    "session_id": id, "transcript_path": "", "cwd": project,
                    "hook_event_name": "PreToolUse", "permission_mode": "default",
                    "tool_name": tool, "tool_input": tool_input, "tool_use_id": id,
                }),
            };
            let (refused, message) = match installed(tool) {
                Ok(command) => run_hook(ai, &command, &input, &home.0),
                Err(why) => (false, why),
            };
            SelfTestResult {
                rule_id,
                tool: tool.to_string(),
                sample,
                refused,
                message,
            }
        })
        .collect();
    Ok(results)
}

/// Runs `command`, the hook as `ai` has it installed, as if a session started
/// in `project`, with a made-up brief in a temporary Grace folder. The error
/// says why a real one wouldn't arrive.
pub fn test_brief(ai: ToolId, project: &Path, command: &[String]) -> Result<Result<(), String>> {
    const SAMPLE: &str = "Grace's self-test: where you left off.";
    let home = TempHome::new()?;
    briefs::write(&home.0, project, SAMPLE)?;
    let input = json!({
        "session_id": "grace-self-test", "transcript_path": "", "cwd": project,
        "hook_event_name": "SessionStart", "source": "startup",
    });
    let answer = match run_command(ai, command, &input, &home.0) {
        Ok(answer) => answer,
        Err(why) => return Ok(Err(why)),
    };
    let reply: Value = serde_json::from_str(&answer.stdout).unwrap_or_default();
    Ok(
        match reply["hookSpecificOutput"]["additionalContext"] == SAMPLE {
            true => Ok(()),
            false => Err("Grace's hook ran, but didn't answer with the brief.".into()),
        },
    )
}

/// A rule with Block on, ready to check calls.
struct Block {
    rule: Rule,
    check: Check,
    compiled: Compiled,
}

impl Block {
    fn ordered(&self) -> bool {
        matches!(self.check.kind, CheckKind::RequireBefore { .. })
    }

    fn deny(&self, reason: String, matched: String) -> Reply {
        Reply::Deny {
            rule_id: self.rule.id.clone(),
            reason,
            matched,
        }
    }
}

fn blocks(project: &Path) -> Result<Vec<Block>> {
    let keep = Keep::load(project)?
        .ok_or_else(|| anyhow!("{} has no rules file any more", project.display()))?;
    keep.rules()?
        .into_iter()
        .filter_map(|rule| {
            let check = rule.check.clone().filter(|check| check.block)?;
            Some(
                Compiled::new(&check, &rule.applies_to).map(|compiled| Block {
                    rule,
                    check,
                    compiled,
                }),
            )
        })
        .collect()
}

/// The rules with Block on that would refuse `tool` running `tool_input` in
/// `project`, as at the start of a session, with nothing logged and no notes
/// kept, so `grace test` can ask without it counting as a block.
pub fn refusing_rules(project: &Path, tool: &str, tool_input: &Value) -> Result<Vec<String>> {
    let call = Call {
        tool,
        input: tool_input,
    };
    Ok(blocks(project)?
        .into_iter()
        .filter(|block| {
            let mut order = OrderState::default();
            block.compiled.check(&call, project, &mut order).is_some()
        })
        .map(|block| block.rule.id)
        .collect())
}

fn decide(input: &HookInput, tool: &str, project: &Path, grace_home: &Path) -> Result<Reply> {
    let blocks = blocks(project)?;
    let notes = notes_path(grace_home, ToolId::ClaudeCode, &input.session_id);
    let calls = [(tool.to_string(), input.tool_input.clone())];
    Ok(match first_refused(&blocks, &calls, project, &notes)? {
        Some(Refused { block, matched, .. }) => {
            let reason = format!("{}: {}", block.rule.id, block.rule.text);
            block.deny(reason, matched)
        }
        None => Reply::Allow,
    })
}

/// A call that a block refuses.
struct Refused<'b> {
    /// Which of the calls.
    call: usize,
    block: &'b Block,
    matched: String,
}

/// The first of `calls`, each a tool and its input, that a block refuses. They
/// go ahead together or not at all.
fn first_refused<'b>(
    blocks: &'b [Block],
    calls: &[(String, Value)],
    project: &Path,
    notes_path: &Path,
) -> Result<Option<Refused<'b>>> {
    // Only commands count for "run this first": other tools leave the
    // session's notes alone.
    let is_command = |tool: &str| COMMAND_TOOLS.contains(&tool);
    let ordered =
        calls.iter().any(|(tool, _)| is_command(tool)) && blocks.iter().any(Block::ordered);
    let mut notes = if ordered {
        load_notes(notes_path)?
    } else {
        BTreeMap::new()
    };
    let before = notes.clone();
    for (n, (tool, input)) in calls.iter().enumerate() {
        let call = Call { tool, input };
        for block in blocks {
            let tracked = is_command(tool) && block.ordered();
            let mut order = match tracked {
                true => notes.get(&block.rule.id).copied().unwrap_or_default(),
                false => OrderState::default(),
            };
            if let Some(matched) = block.compiled.check(&call, project, &mut order) {
                return Ok(Some(Refused {
                    call: n,
                    block,
                    matched: matched.part,
                }));
            }
            if tracked {
                notes.insert(block.rule.id.clone(), order);
            }
        }
    }
    // The call goes ahead, so what it runs counts for "run this first".
    if notes != before {
        save_notes(notes_path, &notes)?;
    }
    Ok(None)
}

fn pinned_block(project: &Path) -> Result<Reply> {
    let keep = Keep::load(project)?
        .ok_or_else(|| anyhow!("{} has no rules file any more", project.display()))?;
    let pinned: Vec<Rule> = keep
        .rules()?
        .into_iter()
        .filter(|rule| rule.pinned)
        .collect();
    Ok(if pinned.is_empty() {
        Reply::Allow
    } else {
        Reply::Context(keep::render_block(&pinned, &[]))
    })
}

fn log(
    grace_home: &Path,
    ai: ToolId,
    input: &HookInput,
    tool: &str,
    project: Option<&Path>,
    outcome: &Result<Reply>,
    started: Instant,
) {
    let redactor = Redactor::new(true);
    let (decision, rule_id, matched, error) = match outcome {
        Ok(Reply::Deny {
            rule_id, matched, ..
        }) => (
            Decision::Deny,
            Some(rule_id.clone()),
            Some(truncate_chars(&redactor.redact(matched), 200)),
            None,
        ),
        Ok(Reply::Allow) => (Decision::Allow, None, None, None),
        Ok(Reply::Context(_)) => (Decision::Context, None, None, None),
        Err(err) => (
            Decision::Error,
            None,
            None,
            Some(redactor.redact(&format!("{err:#}")).into_owned()),
        ),
    };
    let entry = Entry {
        ts: timefmt::now_rfc3339(),
        ai,
        project: project.map(|path| path.to_string_lossy().into_owned()),
        session_id: input.session_id.clone(),
        tool_use_id: input.tool_use_id.clone(),
        input_hash: hooklog::input_hash(tool, &input.tool_input),
        tool: tool.to_string(),
        decision,
        rule_id,
        matched,
        ms: started.elapsed().as_secs_f64() * 1000.0,
        error,
    };
    // A log that can't be written has nowhere to say so; the call goes ahead.
    let _ = hooklog::append(grace_home, &entry);
}

/// `~/.grace/state/<AI>-<session>.json`, with the session ID cut down to
/// letters, digits and `-`.
fn notes_path(grace_home: &Path, ai: ToolId, session_id: &str) -> PathBuf {
    let safe: String = session_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(100)
        .collect();
    let safe = if safe.is_empty() {
        "unknown".into()
    } else {
        safe
    };
    let ai = ai.to_string().replace('_', "-");
    hooklog::state_dir(grace_home).join(format!("{ai}-{safe}.json"))
}

fn load_notes(path: &Path) -> Result<BTreeMap<String, OrderState>> {
    match fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text)
            .with_context(|| format!("{} isn't readable", path.display())),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(err) => Err(err).with_context(|| format!("couldn't read {}", path.display())),
    }
}

/// Written whole, then renamed into place, so a hook run reading the notes at
/// the same moment never sees half a file.
fn save_notes(path: &Path, notes: &BTreeMap<String, OrderState>) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("couldn't create {}", dir.display()))?;
    }
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&temp, serde_json::to_string(notes)?)
        .and_then(|()| fs::rename(&temp, path))
        .with_context(|| format!("couldn't write {}", path.display()))
}

/// A folder for the hook's log and notes during a self-test, removed after.
struct TempHome(PathBuf);

impl TempHome {
    fn new() -> Result<TempHome> {
        let dir = std::env::temp_dir().join(format!(
            "grace-self-test-{}-{}",
            std::process::id(),
            timefmt::now_ms()
        ));
        fs::create_dir_all(&dir).with_context(|| format!("couldn't create {}", dir.display()))?;
        Ok(TempHome(dir))
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The AIs stop waiting for a hook after its entry's timeout.
const HOOK_TIMEOUT: Duration = Duration::from_secs(5);

/// What a hook command did, as the AI would see it.
struct Answer {
    status: ExitStatus,
    stdout: String,
    stderr: String,
}

/// Runs the hook command once, as `ai` would. The error says why it gave no
/// answer.
fn run_command(
    ai: ToolId,
    command: &[String],
    input: &Value,
    grace_home: &Path,
) -> Result<Answer, String> {
    let Some((program, args)) = command.split_first() else {
        return Err("There's no hook command to run.".into());
    };
    let mut child = process::command(program)
        .args(args)
        .env("GRACE_HOME", grace_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Grace couldn't start the hook: {err}."))?;
    let stdout = child.stdout.take().map(read_all);
    let stderr = child.stderr.take().map(read_all);
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.to_string().as_bytes());
    }
    let deadline = Instant::now() + HOOK_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let joined = |reader: Option<JoinHandle<Vec<u8>>>| {
        let bytes = reader.and_then(|r| r.join().ok()).unwrap_or_default();
        String::from_utf8_lossy(&bytes).trim().to_string()
    };
    let (stdout, stderr) = (joined(stdout), joined(stderr));
    match status {
        Some(status) => Ok(Answer {
            status,
            stdout,
            stderr,
        }),
        None => Err(format!(
            "The hook didn't answer within 5 seconds, so {} would go on without it.",
            ai.display_name()
        )),
    }
}

/// Runs the hook command with one tool call: whether it refused the call, and
/// what it said (or why not).
fn run_hook(ai: ToolId, command: &[String], input: &Value, grace_home: &Path) -> (bool, String) {
    let answer = match run_command(ai, command, input, grace_home) {
        Ok(answer) => answer,
        Err(why) => return (false, why),
    };
    if let Ok(reply) = serde_json::from_str::<Value>(&answer.stdout) {
        if ai == ToolId::Antigravity && reply["decision"] == "deny" {
            return (true, reply["reason"].as_str().unwrap_or_default().into());
        }
        let output = &reply["hookSpecificOutput"];
        if output["permissionDecision"] == "deny" {
            let reason = output["permissionDecisionReason"]
                .as_str()
                .unwrap_or_default();
            return (true, reason.to_string());
        }
    }
    // Exit code 2 is a refusal too, with stderr as the reason.
    if answer.status.code() == Some(2) {
        return (true, answer.stderr);
    }
    let why = if answer.status.success() {
        "It let the call through.".to_string()
    } else {
        format!(
            "The hook failed ({}), so {} would let the call through.",
            answer.status,
            ai.display_name()
        )
    };
    (false, why)
}

fn read_all<R: Read + Send + 'static>(mut reader: R) -> JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = reader.read_to_end(&mut bytes);
        bytes
    })
}
