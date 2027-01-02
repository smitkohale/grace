//! Safe stop in a project (spec §8.8): the switch, what Grace's hooks do for
//! it, what an AI can ask for, and going back. How a checkpoint is made and
//! brought back is in [`checkpoints`].
//!
//! Going back is always the person's: nothing that an AI or a hook calls in
//! here does it.

use crate::adapters::codex::calls;
use crate::changes::Structural;
use crate::checkpoints::{self, Checkpoint, CutOff, Moment, Reason, Restored};
use crate::codex_settings::HookState;
use crate::connect::PlannedChange;
use crate::fingerprint::fnv1a64;
use crate::fixes::{self, AppliedSwitch, SwitchPlan};
use crate::hook::{HookInput, codex};
use crate::hooks::{Hooks, Read, Runs};
use crate::hooks_file::read_text;
use crate::ollama_chats::Notice;
use crate::resume::Card;
use crate::store::{ProjectRow, Store, project_name};
use crate::{
    Redactor, ToolId, claude_settings, files, keep, one_line, pages, paths, sidecar, timefmt,
};
use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub mod settings;

/// How long a risky command waits for its checkpoint, at most.
pub const WAIT: Duration = Duration::from_secs(2);
/// How long what the AI should read after going back waits for it. Later, it
/// isn't news any more.
const TELL_WITHIN: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long a missed checkpoint is shown, and how many.
const SHOW_MISSED_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const SHOW_MISSED: usize = 20;
const MAX_WHY: usize = 300;
/// The projects where it's on: a folder on each line. Codex's hooks run in
/// every project, and this tells them where they have something to do.
const PROJECTS: &str = "safe-stop-projects.txt";

fn dir(grace_home: &Path) -> PathBuf {
    grace_home.join("safe-stop")
}

pub(crate) fn list_path(grace_home: &Path) -> PathBuf {
    grace_home.join(PROJECTS)
}

// ---- The switch ----

/// The folders on the list, from the file as `read` has it.
fn listed(grace_home: &Path, read: Read) -> Vec<String> {
    let text = read(&list_path(grace_home)).ok().flatten();
    let text = text.unwrap_or_default();
    let lines = text.lines().map(str::trim);
    lines
        .filter(|line| !line.is_empty())
        .map(String::from)
        .collect()
}

/// The folders of the projects where it's on.
pub fn projects(grace_home: &Path) -> Vec<String> {
    listed(grace_home, &read_text)
}

pub fn is_on(grace_home: &Path, project: &Path) -> bool {
    let key = paths::folder_key(&project.to_string_lossy());
    let on = listed(grace_home, &read_text);
    on.iter().any(|folder| paths::folder_key(folder) == key)
}

/// Whether any project needs the hooks in Codex.
pub(crate) fn needed_in_codex(grace_home: &Path, read: Read) -> bool {
    !listed(grace_home, read).is_empty()
}

/// Putting the project on the list, or taking it off. Nothing when it's so
/// already.
fn list_change(grace_home: &Path, project: &ProjectRow, on: bool) -> Result<Option<PlannedChange>> {
    let path = list_path(grace_home);
    let before = read_text(&path)?;
    let text = before.clone().unwrap_or_default();
    let key = paths::folder_key(&project.path);
    let is_it = |line: &&str| paths::folder_key(line.trim()) == key;
    let name = &project.name;
    let (after, summary, structural) = match (text.lines().find(is_it), on) {
        (None, true) => (
            keep::append_line(&text, &project.path),
            format!("Remember that Safe stop is on in {name}"),
            Structural::RemoveLine(project.path.clone()),
        ),
        (Some(line), false) => {
            let others = text.lines().filter(|line| !is_it(line));
            (
                others.map(|line| format!("{line}\n")).collect(),
                format!("Forget that Safe stop is on in {name}"),
                Structural::AddLine(line.to_string()),
            )
        }
        _ => return Ok(None),
    };
    Ok(Some(PlannedChange {
        file: PROJECTS.into(),
        path: path.display().to_string(),
        summary,
        before,
        after,
        optional: false,
        structural: Some(structural),
    }))
}

/// What turning Safe stop on or off in a project would change. Turning it on
/// is refused where it couldn't work.
pub fn plan(hooks: &Hooks, project: &ProjectRow, on: bool) -> Result<SwitchPlan> {
    let folder = Path::new(&project.path);
    if on {
        hooks.ready()?;
        checkpoints::list(folder)?;
    }
    let (home, name) = (&hooks.grace_home, &project.name);
    let cli = sidecar::installed_cli(home);
    let listing = list_change(home, project, on)?;
    let others = match &listing {
        Some(change) => change.after.lines().any(|line| !line.trim().is_empty()),
        None => !listed(home, &read_text).is_empty(),
    };
    let mut changes: Vec<PlannedChange> = listing.into_iter().collect();
    for ai in [ToolId::ClaudeCode, ToolId::Codex] {
        // Off is off everywhere, also in an AI that Grace doesn't read now.
        if on && !hooks.ais.contains(&ai) {
            continue;
        }
        let path = settings::path(ai, folder, &hooks.codex_home);
        let stays = on || (ai == ToolId::Codex && others);
        if !on && stays {
            continue;
        }
        let change = settings::planned(ai, &path, &cli, stays);
        // Settings that Grace can't read have nothing of hers that works.
        let change = match change {
            Err(_) if !on => None,
            change => change?,
        };
        let adds = change.is_some() && on && ai == ToolId::ClaudeCode;
        changes.extend(change);
        if adds {
            changes.extend(claude_settings::gitignore_change(folder));
        }
    }
    Ok(SwitchPlan {
        on,
        summary: match on {
            true => format!(
                "Keep {name}'s files as they are when a session starts and before a risky command, so that you can go back. The first time can take a minute in a big project."
            ),
            false => format!(
                "Stop keeping {name}'s files for Safe stop. The checkpoints that are there stay."
            ),
        },
        changes,
    })
}

/// What turning it on or off did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Applied {
    #[serde(flatten)]
    pub switch: AppliedSwitch,
    /// The first checkpoint, made right away.
    pub checkpoint: Option<Checkpoint>,
    /// Why there's none, although it's on now.
    pub problem: Option<String>,
}

/// Turns Safe stop on or off as one group of changes, undone together.
pub fn apply(
    store: &mut Store,
    hooks: &Hooks,
    project: &ProjectRow,
    on: bool,
    files: &[String],
    now_ms: i64,
) -> Result<Applied> {
    let plan = plan(hooks, project, on)?;
    if on && !plan.changes.is_empty() {
        hooks.install_program()?;
    }
    let switch = fixes::apply_switch(store, &hooks.grace_home, &project.path, plan, files)?;
    // The first one takes longest, so better now than before a command.
    let made = on.then(|| checkpoints::make(Path::new(&project.path), Reason::Asked, now_ms));
    let (checkpoint, problem) = match made {
        None => (None, None),
        Some(Ok(made)) => (Some(made), None),
        Some(Err(err)) => (None, Some(format!("{err:#}"))),
    };
    Ok(Applied {
        switch,
        checkpoint,
        problem,
    })
}

// ---- The hooks ----

/// What an AI tells Safe stop's hooks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    SessionStart,
    PreToolUse,
    UserPromptSubmit,
}

impl Event {
    /// As the hook's command names it, and as the AI does.
    pub fn named(argument: &str) -> Option<(Event, &'static str)> {
        Some(match argument {
            "session-start" => (Event::SessionStart, "SessionStart"),
            "pre-tool-use" => (Event::PreToolUse, "PreToolUse"),
            "user-prompt-submit" => (Event::UserPromptSubmit, "UserPromptSubmit"),
            _ => return None,
        })
    }
}

/// Does what's due for one event, and gives what the AI should read, if
/// anything. It never stops a command: when there's no checkpoint after
/// [`WAIT`] from `started`, that's written down and the command goes ahead.
pub fn hook(
    ai: ToolId,
    event: Event,
    input: HookInput,
    grace_home: &Path,
    started: Instant,
) -> Option<String> {
    if ai == ToolId::Codex {
        note_that_it_ran(grace_home, event);
    }
    if event == Event::UserPromptSubmit {
        return take_brief(grace_home, input.cwd.as_deref()?);
    }
    let reason = match event {
        Event::SessionStart => checkpoints::due(&Moment::SessionStart {
            source: input.source.as_deref().unwrap_or_default(),
        }),
        _ => before_command(ai, &input),
    }?;
    let folder = folder_for(ai, &input, grace_home)?;
    let made = match event {
        // Nobody waits for it, and it's the time to clean up too.
        Event::SessionStart => {
            let made = checkpoints::make(&folder, reason, timefmt::now_ms());
            let _ = checkpoints::prune(&folder, timefmt::now_ms());
            made.map(drop).map_err(|err| format!("{err:#}"))
        }
        _ => make_within(&folder, reason, WAIT.saturating_sub(started.elapsed())),
    };
    if let Err(why) = made {
        let note = Note {
            ai: Some(ai),
            session_id: Some(input.session_id),
            tool_use_id: input.tool_use_id,
            text: Some(tidy(&why)),
            ..Note::new(Kind::Missed, &folder, timefmt::now_ms())
        };
        // Without a log there's nowhere to say that there's no log.
        let _ = write_note(grace_home, &note);
    }
    None
}

/// Why the command, or one of them, wants a checkpoint first.
fn before_command(ai: ToolId, input: &HookInput) -> Option<Reason> {
    let tool = input.tool_name.as_deref().unwrap_or_default();
    let due = |tool: &str, input: &Value| checkpoints::due(&Moment::ToolCall { tool, input });
    if ai != ToolId::Codex {
        return due(tool, &input.tool_input);
    }
    let calls = calls::asked(tool, &input.tool_input);
    calls
        .iter()
        .find_map(|call| due(call.tool("Bash"), &call.input("")))
}

/// Makes a checkpoint, and stops waiting for it after `wait`. It may have
/// seen the files after the command began by then, so it isn't finished.
fn make_within(folder: &Path, reason: Reason, wait: Duration) -> Result<(), String> {
    let (done, wait_for) = mpsc::channel();
    let folder = folder.to_path_buf();
    let work = checkpoints::CutShort::default();
    let same = work.clone();
    std::thread::spawn(move || {
        same.applies_here();
        let made = checkpoints::make(&folder, reason, timefmt::now_ms());
        let _ = done.send(made.map(drop).map_err(|err| format!("{err:#}")));
    });
    wait_for.recv_timeout(wait).unwrap_or_else(|_| {
        work.stop();
        // A pack that git is writing gets its end, and is there the next time.
        let _ = wait_for.recv_timeout(Duration::from_millis(250));
        Err(format!(
            "It took longer than {} seconds, so the command went ahead without one.",
            WAIT.as_secs()
        ))
    })
}

/// After a command that didn't wait for its checkpoint: gets to know the files
/// there, so that the next one is made in time. The app does this while it
/// runs. Otherwise, the next session's first checkpoint does.
pub fn catch_up(grace_home: &Path) -> Result<()> {
    let path = dir(grace_home).join("caught-up");
    let done = read_text(&path)?.unwrap_or_default();
    let mut missed = Vec::new();
    for project in projects(grace_home) {
        let notes = notes(grace_home, Path::new(&project))?;
        let new = |note: &Note| note.kind == Kind::Missed && note.at.as_str() > done.trim();
        missed.extend(notes.into_iter().filter(new));
    }
    let Some(newest) = missed.iter().map(|note| &note.at).max() else {
        return Ok(());
    };
    // First, so that a folder where it can't work isn't tried for ever.
    fs::write(&path, newest).with_context(|| format!("couldn't write {}", path.display()))?;
    let folders: BTreeSet<&str> = missed.iter().map(|note| note.folder.as_str()).collect();
    for folder in folders {
        checkpoints::learn(Path::new(folder))?;
    }
    Ok(())
}

/// The folder to make a checkpoint of: the project that it's on for, or the
/// repository inside it that the AI works in, such as a worktree.
fn folder_for(ai: ToolId, input: &HookInput, grace_home: &Path) -> Option<PathBuf> {
    let on = listed(grace_home, &read_text);
    if on.is_empty() {
        return None;
    }
    let on: Vec<String> = on.iter().map(|folder| paths::folder_key(folder)).collect();
    let find = |start: &Path| {
        let mut nearest = None;
        for folder in start.ancestors() {
            if nearest.is_none() && folder.join(".git").exists() {
                nearest = Some(folder.to_path_buf());
            }
            if on.contains(&paths::folder_key(&folder.to_string_lossy())) {
                // A project can be a folder of a bigger repository too.
                return Some(nearest.unwrap_or_else(|| folder.to_path_buf()));
            }
        }
        None
    };
    let found = input.cwd.as_deref().and_then(find);
    if found.is_some() || ai != ToolId::Codex {
        return found;
    }
    // Codex can run a command somewhere else than where the chat is.
    let chat = input
        .transcript_path
        .as_deref()
        .and_then(codex::chat_folder);
    chat.as_deref().and_then(find)
}

/// Codex runs a hook only once the person pressed Trust. That it ran is the
/// best sign that they did.
fn note_that_it_ran(grace_home: &Path, event: Event) {
    let name = match event {
        Event::SessionStart => "codex-session-start",
        Event::PreToolUse => "codex-pre-tool-use",
        Event::UserPromptSubmit => "codex-user-prompt-submit",
    };
    let dir = dir(grace_home);
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(dir.join(name), "");
    }
}

// ---- What the AI reads after going back ----

fn brief_path(grace_home: &Path, folder: &Path) -> PathBuf {
    let key = paths::folder_key(&folder.to_string_lossy());
    dir(grace_home).join(format!("{}.md", fnv1a64(key.as_bytes())))
}

/// What the AI in `cwd` should read, the first time anyone asks. A worktree
/// or another repository inside the project didn't go back with it.
fn take_brief(grace_home: &Path, cwd: &Path) -> Option<String> {
    let folder = cwd
        .ancestors()
        .find(|folder| brief_path(grace_home, folder).exists() || folder.join(".git").exists())?;
    let path = brief_path(grace_home, folder);
    let written = fs::metadata(&path)
        .and_then(|found| found.modified())
        .ok()?;
    // A rename happens once, also when two chats ask together.
    let mine = path.with_extension(format!("{}.sent", std::process::id()));
    fs::rename(&path, &mine).ok()?;
    let text = fs::read_to_string(&mine).ok();
    let _ = fs::remove_file(&mine);
    let old = written.elapsed().is_ok_and(|age| age > TELL_WITHIN);
    text.filter(|_| !old)
}

/// What going back did, and whether the AI will hear of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WentBack {
    #[serde(flatten)]
    pub restored: Restored,
    /// Why the AI won't be told, although the files are back.
    pub problem: Option<String>,
}

/// Goes back to the checkpoint `id`, once the person said `yes` to the
/// preview with this `seen`. The next message to an AI in the project tells it
/// what happened, once, with `card` for where they left off.
pub fn go_back(
    grace_home: &Path,
    folder: &Path,
    id: &str,
    seen: &str,
    yes: bool,
    card: Option<&Card>,
    now_ms: i64,
) -> Result<WentBack> {
    // Whether this brings back what one that was cut off had taken away. After
    // any other, those files are still missing, and Grace goes on saying so.
    let left = checkpoints::cut_off(folder).unwrap_or_default();
    let brings_back = left.iter().any(|one| one.undo.as_deref() == Some(id));
    let restored = checkpoints::restore(folder, id, seen, yes, now_ms)?;
    let settled = match brings_back {
        true => checkpoints::settle(folder).map(drop),
        false => Ok(()),
    };
    let told = tell(grace_home, folder, id, &restored, card, now_ms);
    let problem = settled.and(told).err().map(|err| format!("{err:#}"));
    Ok(WentBack { restored, problem })
}

fn tell(
    grace_home: &Path,
    folder: &Path,
    id: &str,
    restored: &Restored,
    card: Option<&Card>,
    now_ms: i64,
) -> Result<()> {
    let last = notes(grace_home, folder)?;
    let here = |note: &Note| is_same(&note.folder, folder);
    let mut last = last.into_iter();
    let last = last.find(|note| note.kind == Kind::WentBack && here(note));
    write_note(
        grace_home,
        &Note {
            checkpoint: Some(id.to_string()),
            undo: restored.undo.as_ref().map(|undo| undo.id.clone()),
            ..Note::new(Kind::WentBack, folder, now_ms)
        },
    )?;
    if restored.undo.is_none() {
        return Ok(());
    }
    let path = brief_path(grace_home, folder);
    // Undone before any AI heard of it: for them, nothing happened.
    if path.exists() && last.is_some_and(|last| last.undo.as_deref() == Some(id)) {
        return Ok(fs::remove_file(&path)?);
    }
    if !is_on(grace_home, folder) {
        bail!("Safe stop is off in this project, so no hook tells the AI.");
    }
    let text = checkpoints::brief(folder, &restored.did, card, now_ms)?;
    files::save(&path, text.as_bytes())
        .with_context(|| format!("couldn't write {}", path.display()))
}

// ---- What happened ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// A command ran, or a session started, without its checkpoint.
    Missed,
    /// An AI asked the person for Safe stop.
    Asked,
    /// The person looked at that, and didn't need it.
    Dismissed,
    WentBack,
}

/// One thing that happened, as Grace's log has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub at: String,
    pub kind: Kind,
    /// The folder that the checkpoints are of.
    pub folder: String,
    pub ai: Option<ToolId>,
    pub session_id: Option<String>,
    pub tool_use_id: Option<String>,
    pub checkpoint: Option<String>,
    /// The checkpoint that undoes going back.
    pub undo: Option<String>,
    /// Why there's no checkpoint, or what the AI said. Without secrets, and
    /// never the command itself.
    pub text: Option<String>,
}

impl Note {
    fn new(kind: Kind, folder: &Path, now_ms: i64) -> Note {
        Note {
            at: timefmt::format_rfc3339_ms(now_ms),
            kind,
            folder: folder.to_string_lossy().into_owned(),
            ai: None,
            session_id: None,
            tool_use_id: None,
            checkpoint: None,
            undo: None,
            text: None,
        }
    }
}

fn tidy(text: &str) -> String {
    Redactor::default().summary(&one_line(text), MAX_WHY)
}

/// The logs there are, newest first: one for each month.
fn logs(grace_home: &Path) -> Result<Vec<PathBuf>> {
    let found = match fs::read_dir(dir(grace_home)) {
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        found => found?,
    };
    let mut logs: Vec<PathBuf> = found.flatten().map(|entry| entry.path()).collect();
    logs.retain(|path| path.extension().is_some_and(|end| end == "jsonl"));
    logs.sort();
    logs.reverse();
    Ok(logs)
}

/// Adds a line to this month's log, in one write so that two hooks can't mix
/// theirs. A new month's first line takes away all logs but the last one.
fn write_note(grace_home: &Path, note: &Note) -> Result<()> {
    let dir = dir(grace_home);
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!("log-{}.jsonl", &note.at[..7]));
    let is_new = !path.exists();
    let line = serde_json::to_string(note)? + "\n";
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .with_context(|| format!("couldn't write {}", path.display()))?;
    if is_new {
        for old in logs(grace_home)?.iter().skip(2) {
            let _ = fs::remove_file(old);
        }
    }
    Ok(())
}

fn is_same(folder: &str, other: &Path) -> bool {
    paths::folder_key(folder) == paths::folder_key(&other.to_string_lossy())
}

/// What happened in `folder` and the worktrees inside it, newest first. What
/// happened in another project inside it is that one's.
fn notes(grace_home: &Path, folder: &Path) -> Result<Vec<Note>> {
    let key = paths::folder_key(&folder.to_string_lossy());
    let mut notes = Vec::new();
    for path in logs(grace_home)? {
        let text = fs::read(&path).with_context(|| format!("couldn't read {}", path.display()))?;
        let text = String::from_utf8_lossy(&text);
        let lines = text.lines().rev();
        notes.extend(lines.filter_map(|line| serde_json::from_str::<Note>(line).ok()));
    }
    let holds = |outer: &str, inner: &str| {
        let rest = inner.strip_prefix(outer);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let on = projects(grace_home).into_iter();
    let mut inside: Vec<String> = on.map(|folder| paths::folder_key(&folder)).collect();
    inside.retain(|other| *other != key && holds(&key, other));
    notes.retain(|note| {
        let of = paths::folder_key(&note.folder);
        holds(&key, &of) && !inside.iter().any(|other| holds(other, &of))
    });
    Ok(notes)
}

// ---- When an AI asks ----

/// What the AI reads when it asks for Safe stop. Grace keeps the files as they
/// are and lets the person know. Going back isn't the AI's to do.
pub fn ask(
    grace_home: &Path,
    ai: ToolId,
    folder: &Path,
    session_id: Option<String>,
    tool_use_id: Option<String>,
    why: &str,
    now_ms: i64,
) -> String {
    const STOP: &str =
        "Stop now: change nothing else, tell the person what went wrong, and wait for them.";
    let input = HookInput {
        cwd: Some(folder.to_path_buf()),
        ..HookInput::default()
    };
    let Some(folder) = folder_for(ToolId::ClaudeCode, &input, grace_home) else {
        return format!(
            "Safe stop isn't on in this project, so Grace kept nothing. {STOP} They can turn Safe stop on in Grace."
        );
    };
    let made = checkpoints::make(&folder, Reason::Asked, now_ms);
    let note = Note {
        ai: Some(ai),
        session_id,
        tool_use_id,
        checkpoint: made.as_ref().ok().map(|made| made.id.clone()),
        text: Some(tidy(why)).filter(|why| !why.is_empty()),
        ..Note::new(Kind::Asked, &folder, now_ms)
    };
    let kept = match &made {
        Ok(_) => "Grace kept the files as they are now.".to_string(),
        Err(err) => format!("Grace couldn't keep the files as they are now: {err:#}"),
    };
    let asked = match write_note(grace_home, &note) {
        Ok(()) => " The person sees in Grace that you asked.",
        Err(_) => "",
    };
    format!(
        "{kept}{asked} Nothing was taken back: only the person can go back to an earlier checkpoint, in Grace. {STOP}"
    )
}

/// The person looked at what an AI asked for, and doesn't need it.
pub fn dismiss(grace_home: &Path, folder: &Path, now_ms: i64) -> Result<()> {
    write_note(grace_home, &Note::new(Kind::Dismissed, folder, now_ms))
}

/// An AI's request that nobody did anything about yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// The project's folder.
    pub project: String,
    pub asked: Note,
}

/// The requests that wait for the person, in every project where it's on.
pub fn waiting(grace_home: &Path) -> Result<Vec<Waiting>> {
    let mut waiting = Vec::new();
    for project in projects(grace_home) {
        let notes = notes(grace_home, Path::new(&project))?;
        if let Some(asked) = open_request(&notes, Path::new(&project)) {
            let asked = asked.clone();
            waiting.push(Waiting { project, asked });
        }
    }
    Ok(waiting)
}

/// The latest request that the person did nothing about since. Going back
/// counts for the folder it happened in: a worktree is as broken as before when
/// the project's own folder went back.
fn open_request<'a>(notes: &'a [Note], project: &Path) -> Option<&'a Note> {
    let handles = |note: &Note, asked: &Note| match note.kind {
        Kind::Dismissed => {
            is_same(&note.folder, project) || is_same(&note.folder, Path::new(&asked.folder))
        }
        Kind::WentBack => is_same(&note.folder, Path::new(&asked.folder)),
        _ => false,
    };
    let mut asked = notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.kind == Kind::Asked);
    let open = asked.find(|(at, asked)| !notes[..*at].iter().any(|note| handles(note, asked)));
    open.map(|(_, asked)| asked)
}

/// One notification for each project where an AI asked since the last time
/// this was called. It remembers that before anything is shown, so a request
/// never comes up twice. Each leads to its project in `projects`, or to Home.
pub fn untold(grace_home: &Path, projects: &[ProjectRow]) -> Result<Vec<Notice>> {
    let waiting = waiting(grace_home)?;
    let path = dir(grace_home).join("told");
    let told = read_text(&path)?.unwrap_or_default();
    let is_new = |one: &&Waiting| one.asked.at.as_str() > told.trim();
    let new: Vec<&Waiting> = waiting.iter().filter(is_new).collect();
    let Some(latest) = new.iter().map(|one| &one.asked.at).max() else {
        return Ok(Vec::new());
    };
    fs::write(&path, latest).with_context(|| format!("couldn't write {}", path.display()))?;
    Ok(new.into_iter().map(|one| one.notice(projects)).collect())
}

impl Waiting {
    fn notice(&self, projects: &[ProjectRow]) -> Notice {
        let key = paths::folder_key(&self.project);
        let mut projects = projects.iter();
        let project = projects.find(|project| paths::folder_key(&project.path) == key);
        let who = self.asked.ai.map_or("An AI", |ai| ai.display_name());
        // The AI's own words, and nobody else's.
        let says = match &self.asked.text {
            Some(text) => format!(" {who} says “{text}”"),
            None => String::new(),
        };
        Notice {
            title: format!("{who} asks you for Safe stop"),
            body: format!("{}:{says} Open Grace to look.", project_name(&self.project)),
            page: project.map_or(pages::HOME.into(), |project| pages::safe_stop(project.id)),
            cloud_model: None,
        }
    }
}

// ---- When a project opens ----

/// What is left of going back that was cut off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Interrupted {
    /// Where the files are that Grace had moved away.
    pub folders: Vec<PathBuf>,
    /// The checkpoint that has them, if it's still there.
    pub bring_back: Option<String>,
}

/// Everything about Safe stop in one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct State {
    pub on: bool,
    /// Why it can't work in this folder, in plain words.
    pub unavailable: Option<String>,
    /// Whether each AI runs its hooks. Empty when it's off.
    pub runs: Vec<Runs>,
    /// Newest first.
    pub checkpoints: Vec<Checkpoint>,
    pub cut_off: Option<Interrupted>,
    /// What an AI asked the person for, and nobody did anything about yet.
    pub asked: Option<Note>,
    /// The folder it asked from, when that's a worktree: `checkpoints` has none
    /// of its checkpoints, and going back here wouldn't touch it.
    pub asked_in: Option<String>,
    /// What had no checkpoint in the last days, newest first.
    pub missed: Vec<Note>,
}

/// How things are, after old checkpoints were cleaned up.
pub fn state(hooks: &Hooks, project: &Path, now_ms: i64) -> Result<State> {
    let home = &hooks.grace_home;
    let on = is_on(home, project);
    let (mut unavailable, mut checkpoints, mut cut_off) = (None, Vec::new(), None);
    match checkpoints::prune(project, now_ms) {
        Ok(_) => {
            checkpoints = checkpoints::list(project)?;
            cut_off = interrupted(checkpoints::cut_off(project)?, &checkpoints);
        }
        Err(err) => unavailable = Some(format!("{err:#}")),
    }
    let notes = notes(home, project)?;
    let asked = open_request(&notes, project).cloned();
    let elsewhere = |asked: &&Note| !is_same(&asked.folder, project);
    let asked_in = asked.as_ref().filter(elsewhere);
    let asked_in = asked_in.map(|asked| asked.folder.clone());
    let since = timefmt::format_rfc3339_ms(now_ms - SHOW_MISSED_MS);
    let missed = notes
        .into_iter()
        .filter(|note| note.kind == Kind::Missed && note.at >= since);
    let state_in = |tool: ToolId| match tool {
        _ if !on => HookState::Off,
        tool => settings::state(tool, project, &hooks.codex_home, &dir(home)),
    };
    let runs = hooks.ais.iter().filter(|_| on).map(|&tool| Runs {
        tool,
        state: state_in(tool),
    });
    Ok(State {
        on,
        unavailable,
        runs: runs.collect(),
        checkpoints,
        cut_off,
        asked,
        asked_in,
        missed: missed.take(SHOW_MISSED).collect(),
    })
}

fn interrupted(left: Vec<CutOff>, checkpoints: &[Checkpoint]) -> Option<Interrupted> {
    let has = |id: &&String| checkpoints.iter().any(|one| one.id == **id);
    let newest = left.iter().rev().filter_map(|one| one.undo.as_ref());
    let bring_back = newest.clone().find(has).cloned();
    (!left.is_empty()).then(|| Interrupted {
        folders: left.into_iter().map(|one| one.kept).collect(),
        bring_back,
    })
}
