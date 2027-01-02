//! Every file Grace writes outside `~/.grace` is recorded here with a backup,
//! so it can be undone from the same place (spec §4 principle 1, §9; R12).
//!
//! Undo restores the exact bytes when the file is as Grace left it. When it
//! changed since, undo takes out just Grace's part if the change says how
//! ([`Structural`]), keeping a copy of the file first. Otherwise it refuses,
//! so it never overwrites someone's later edits. Changes made together, such
//! as one Fix it, form a group that is undone as a whole or not at all.
//!
//! Several blocks can share one of Grace's hooks, and in Codex even several
//! projects. Whichever is undone first, the hook stays while something else
//! needs it, and goes with the last one.

use crate::ask::{self, Entry};
use crate::checks::Check;
use crate::claude_settings::{self, HookPlan};
use crate::codex_settings::{self, CodexHooks};
use crate::files;
use crate::fingerprint::fnv1a64;
use crate::hooks_file::read_text;
use crate::keep::{self, Keep};
use crate::store::Store;
use crate::{ToolId, antigravity_settings, briefs, hooks, safe_stop, sidecar, timefmt};
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub id: i64,
    pub made_at: String,
    pub path: String,
    /// What Grace did, in plain words ("Added a rules block to AGENTS.md").
    pub summary: String,
    /// True when Grace created the file, so undo deletes it.
    pub created_file: bool,
    pub undone_at: Option<String>,
    /// The group it was made in, such as one Fix it.
    pub group_id: Option<i64>,
}

/// Changes made together, undone together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Group {
    pub id: i64,
    pub made_at: String,
    pub summary: String,
    pub undone_at: Option<String>,
    /// Newest first.
    pub changes: Vec<Change>,
}

/// How undo takes out just Grace's part of a file that changed after Grace
/// wrote it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Structural {
    /// Grace's hook entries in `.claude/settings.local.json`, as the change
    /// found and left them. Undo takes out what the change did there and
    /// keeps what other changes did.
    RemoveClaudeHooks { before: HookPlan, after: HookPlan },
    /// Grace's hook entries in Codex's `hooks.json`, as the change found and
    /// left them. Undo keeps those that a project still needs.
    RemoveCodexHooks {
        before: CodexHooks,
        after: CodexHooks,
    },
    /// A file Grace created. Undo deletes it while it's as Grace left it,
    /// and leaves it once someone has changed or deleted it: it's theirs.
    RemoveNewFile,
    /// Grace's block in AGENTS.md, which the change added. Undo takes the
    /// block out and keeps the rest of the file.
    RemoveBlock,
    /// Grace's block in AGENTS.md, which the change rewrote. Undo writes it
    /// again from keep.toml as the undo leaves it, and keeps the rest.
    RenderBlock,
    /// A line Grace added, such as `@AGENTS.md` in CLAUDE.md.
    RemoveLine(String),
    /// A line Grace took out of a list of hers.
    AddLine(String),
    /// A rule's pin and check as they were before Grace changed them.
    RestoreRule {
        id: String,
        pinned: bool,
        check: Option<Check>,
    },
    /// A decision Grace recorded, by its ID.
    RemoveDecision(String),
    /// Grace's entry among the servers an AI starts, as the change found it.
    /// Undo puts that back.
    AskEntry { ai: ToolId, before: Option<Entry> },
    /// Safe stop's hook entries in an AI's settings, and whether any were
    /// there before. Undo keeps Codex's while a project still needs them.
    SafeStopHooks { ai: ToolId, before: bool },
    /// The same in Antigravity's `mcp_config.json`, and whether that listed
    /// servers before. It can hold keys, so Grace keeps no copy of it: this is
    /// all there is to undo by.
    AntigravityServer { before: Option<Entry>, listed: bool },
    /// Grace's group in Antigravity's `hooks.json`, and whether it was there
    /// before.
    AntigravityHooks { before: bool },
}

/// One file for Grace to write.
pub struct Write<'a> {
    pub path: &'a Path,
    pub contents: &'a str,
    pub summary: &'a str,
    /// From [`begin_group`], so it's undone with the rest of the group.
    pub group: Option<i64>,
    /// How to undo just Grace's part if the file changes later.
    pub structural: Option<Structural>,
}

/// Starts a group of changes that are undone together.
pub fn begin_group(store: &Store, summary: &str) -> Result<i64> {
    store.conn().execute(
        "INSERT INTO change_groups (made_at, summary) VALUES (?1, ?2)",
        params![timefmt::now_rfc3339(), summary],
    )?;
    Ok(store.conn().last_insert_rowid())
}

/// Writes `contents` to `path`, keeping a backup of what was there. Returns
/// `None`, and writes nothing, when the file already holds exactly this.
pub fn write_file(
    store: &mut Store,
    grace_home: &Path,
    path: &Path,
    contents: &str,
    summary: &str,
) -> Result<Option<Change>> {
    write(
        store,
        grace_home,
        &Write {
            path,
            contents,
            summary,
            group: None,
            structural: None,
        },
    )
}

/// Like [`write_file`], with a group and a way to undo just Grace's part.
pub fn write(store: &mut Store, grace_home: &Path, w: &Write) -> Result<Option<Change>> {
    // A link in a project can lead anywhere.
    files::check_place(w.path)?;
    let before = read_if_present(w.path)?;
    if before.as_deref() == Some(w.contents.as_bytes()) {
        return Ok(None);
    }
    let made_at = timefmt::now_rfc3339();
    let backup = match &before {
        // No path: there was a file, and Grace keeps no copy of it.
        Some(bytes) if ask::holds_others_keys(w.path) && !bytes.trim_ascii().is_empty() => {
            Some(PathBuf::new())
        }
        Some(bytes) => Some(back_up(grace_home, w.path, bytes)?),
        None => None,
    };
    let path_text = w.path.display().to_string();
    let backup_text = backup.as_ref().map(|b| b.display().to_string());
    let structural = w
        .structural
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    // The row first, and it stays only if the file changes: a busy database
    // then stops this before the file is different with no way to undo it.
    let tx = store.conn().unchecked_transaction()?;
    tx.execute(
        "INSERT INTO changes (made_at, path, summary, backup, after_hash, group_id, structural)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            made_at,
            path_text,
            w.summary,
            backup_text,
            fnv1a64(w.contents.as_bytes()),
            w.group,
            structural
        ],
    )?;
    let id = tx.last_insert_rowid();
    replace(w.path, w.contents.as_bytes())?;
    tx.commit()?;
    Ok(Some(Change {
        id,
        made_at,
        path: path_text,
        summary: w.summary.to_string(),
        created_file: before.is_none(),
        undone_at: None,
        group_id: w.group,
    }))
}

/// A change as stored, with what undo needs.
struct Stored {
    change: Change,
    backup: Option<String>,
    after_hash: String,
    structural: Option<String>,
}

const COLUMNS: &str =
    "id, made_at, path, summary, backup, undone_at, group_id, after_hash, structural";

fn stored(r: &Row) -> rusqlite::Result<Stored> {
    let backup: Option<String> = r.get(4)?;
    Ok(Stored {
        change: Change {
            id: r.get(0)?,
            made_at: r.get(1)?,
            path: r.get(2)?,
            summary: r.get(3)?,
            created_file: backup.is_none(),
            undone_at: r.get(5)?,
            group_id: r.get(6)?,
        },
        backup,
        after_hash: r.get(7)?,
        structural: r.get(8)?,
    })
}

/// Puts the file back the way it was before change `id`, or, when it was
/// edited since, takes out just Grace's part if the change says how.
pub fn undo(store: &mut Store, grace_home: &Path, id: i64) -> Result<Change> {
    let found = store
        .conn()
        .query_row(
            &format!("SELECT {COLUMNS} FROM changes WHERE id = ?1"),
            [id],
            stored,
        )
        .optional()?;
    let Some(found) = found else {
        bail!("There's no change {id}. Run `grace changes` to see what Grace changed.");
    };
    if found.change.undone_at.is_some() {
        bail!("Change {id} was already undone.");
    }
    let path = PathBuf::from(&found.change.path);
    let undoing = Undoing {
        store,
        grace_home,
        after: &HashMap::new(),
    };
    let _lock = ask::Lock::on(&path)?;
    let step = plan_undo(&found, read_if_present(&path)?, &undoing)?;
    apply(grace_home, &path, &step)?;
    let now = timefmt::now_rfc3339();
    mark_undone(store, &found.change, &now)?;
    Ok(Change {
        undone_at: Some(now),
        ..found.change
    })
}

/// Undoes a group's changes, newest first. Every change is checked before any
/// file is touched: if one can't be undone, nothing is, and the message names
/// that file.
pub fn undo_group(store: &mut Store, grace_home: &Path, group: i64) -> Result<Vec<Change>> {
    let undone_at: Option<Option<String>> = store
        .conn()
        .query_row(
            "SELECT undone_at FROM change_groups WHERE id = ?1",
            [group],
            |r| r.get(0),
        )
        .optional()?;
    match undone_at {
        None => bail!("There's no group of changes {group}."),
        Some(Some(_)) => bail!("These changes were already undone."),
        Some(None) => {}
    }
    let mut found: Vec<Stored> = {
        let mut statement = store.conn().prepare(&format!(
            "SELECT {COLUMNS} FROM changes WHERE group_id = ?1 AND undone_at IS NULL ORDER BY id DESC"
        ))?;
        statement
            .query_map([group], stored)?
            .collect::<std::result::Result<_, _>>()?
    };
    // Each file's changes stay newest first.
    found.sort_by_key(turn);
    let mut paths: Vec<&str> = found.iter().map(|one| one.change.path.as_str()).collect();
    paths.sort_unstable();
    paths.dedup();
    let locks = paths.iter().map(|path| ask::Lock::on(Path::new(path)));
    let _locks: Vec<ask::Lock> = locks.collect::<Result<_>>()?;
    // Plan every step first, each on the file as the newer steps leave it.
    let mut files: HashMap<PathBuf, Option<Vec<u8>>> = HashMap::new();
    let mut steps = Vec::new();
    for change in &found {
        let path = PathBuf::from(&change.change.path);
        let current = match files.get(&path) {
            Some(bytes) => bytes.clone(),
            None => read_if_present(&path)?,
        };
        let undoing = Undoing {
            store,
            grace_home,
            after: &files,
        };
        let step = plan_undo(change, current.clone(), &undoing)
            .map_err(|err| anyhow!("{err:#} Nothing was undone."))?;
        files.insert(path.clone(), step.result.clone().unwrap_or(current));
        steps.push((path, step));
    }
    let mut idle = idle_hooks(store, grace_home, &files)?;
    idle.extend(idle_safe_stop(store, grace_home, &files)?);
    let now = timefmt::now_rfc3339();
    let mut undone = Vec::new();
    for (change, (path, step)) in found.into_iter().zip(steps) {
        apply(grace_home, &path, &step)?;
        mark_undone(store, &change.change, &now)?;
        undone.push(Change {
            undone_at: Some(now.clone()),
            ..change.change
        });
    }
    for (path, step) in idle {
        apply(grace_home, &path, &step)?;
    }
    store.conn().execute(
        "UPDATE change_groups SET undone_at = ?1 WHERE id = ?2 AND undone_at IS NULL",
        params![now, group],
    )?;
    Ok(undone)
}

/// What an undo takes out besides its own changes: a hook that was there
/// already when the block or the note was turned on, and that nothing needs
/// any more. A settings file that Grace can't read stays as it is.
fn idle_hooks(
    store: &Store,
    grace_home: &Path,
    after: &HashMap<PathBuf, Option<Vec<u8>>>,
) -> Result<Vec<(PathBuf, Step)>> {
    let undoing = Undoing {
        store,
        grace_home,
        after,
    };
    let projects = after.keys().filter_map(|path| {
        let project = path.parent()?.parent()?;
        (*path == Keep::path_for(project)).then(|| claude_settings::settings_path(project))
    });
    let mut files: Vec<PathBuf> = projects.collect();
    let codex = match undoing.switches() {
        true => codex_hooks_file(store)?,
        false => None,
    };
    files.extend(codex.clone());
    let mut steps = Vec::new();
    for path in files {
        let current = read_if_present(&path).ok().flatten();
        let Some(current) = current.filter(|_| !after.contains_key(&path)) else {
            continue;
        };
        let text = String::from_utf8_lossy(&current);
        let structural = if codex.as_ref() == Some(&path) {
            let now = codex_settings::installed(&text);
            Structural::RemoveCodexHooks {
                before: now,
                after: now,
            }
        } else {
            let now = claude_settings::installed(&text);
            Structural::RemoveClaudeHooks {
                before: now.clone(),
                after: now,
            }
        };
        let created = store.conn().query_row(
            "SELECT backup IS NULL FROM changes WHERE path = ?1 ORDER BY id LIMIT 1",
            [path.display().to_string()],
            |row| row.get(0),
        );
        let created = created.optional()?.unwrap_or(false);
        if let Ok(Some(step)) = without_part(&structural, &path, current, created, &undoing) {
            steps.push((path, step));
        }
    }
    Ok(steps)
}

/// The same for Safe stop's hooks in Codex, when this undo turned it off in
/// the last project.
fn idle_safe_stop(
    store: &Store,
    grace_home: &Path,
    after: &HashMap<PathBuf, Option<Vec<u8>>>,
) -> Result<Option<(PathBuf, Step)>> {
    let undoing = Undoing {
        store,
        grace_home,
        after,
    };
    let (ai, before) = (ToolId::Codex, false);
    if !after.contains_key(&safe_stop::list_path(grace_home)) || undoing.safe_stop(ai, before) {
        return Ok(None);
    }
    let first = store.conn().query_row(
        "SELECT path, backup IS NULL FROM changes
         WHERE structural LIKE '{\"safe_stop_hooks\":{\"ai\":\"codex\"%' ORDER BY id LIMIT 1",
        [],
        |row| Ok((row.get::<_, String>(0)?, row.get(1)?)),
    );
    let Some((path, created)) = first.optional()? else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    let current = read_if_present(&path).ok().flatten();
    let Some(current) = current.filter(|_| !after.contains_key(&path)) else {
        return Ok(None);
    };
    let hooks = Structural::SafeStopHooks { ai, before };
    let step = without_part(&hooks, &path, current, created, &undoing);
    Ok(step.ok().flatten().map(|step| (path, step)))
}

/// Codex's list of hooks, if Grace ever changed it.
fn codex_hooks_file(store: &Store) -> Result<Option<PathBuf>> {
    let path = store.conn().query_row(
        "SELECT path FROM changes WHERE structural LIKE '{\"remove_codex_hooks\"%'
         ORDER BY id DESC LIMIT 1",
        [],
        |row| row.get::<_, String>(0),
    );
    Ok(path.optional()?.map(PathBuf::from))
}

/// What undoing one change does to its file.
struct Step {
    /// `Some(Some(bytes))` writes them, `Some(None)` removes the file, and
    /// `None` leaves it as it is.
    result: Option<Option<Vec<u8>>>,
    /// The file as it is now, backed up first when undo keeps later edits.
    keep_copy: Option<Vec<u8>>,
}

/// What undoing a change needs besides its own file.
struct Undoing<'a> {
    store: &'a Store,
    /// Grace's folder, with the copy of the CLI that Grace's hooks run.
    grace_home: &'a Path,
    /// Files as the changes undone along with this one leave them.
    after: &'a HashMap<PathBuf, Option<Vec<u8>>>,
}

impl Undoing<'_> {
    /// Whether a file can go back to exactly what it was. Not when this undo
    /// turns something off whose hook something else has come to need.
    fn can_go_back(&self, structural: &Structural, path: &Path) -> Result<bool> {
        Ok(match structural {
            Structural::RemoveClaudeHooks { before, after } => {
                let project = path.parent().and_then(Path::parent);
                let rules = project.map(Keep::path_for);
                !rules.is_some_and(|rules| self.after.contains_key(&rules))
                    || before.pre_tool_use.is_none() && after.pre_tool_use.is_none()
                    || before.pre_tool_use == self.hook_needed(path)?
            }
            Structural::AntigravityHooks { .. } => !self.keeps_antigravitys()?,
            Structural::RemoveCodexHooks { before, after } => {
                !self.switches()
                    || *before == codex_settings::undone(*after, *before, *after, self.in_codex()?)
            }
            Structural::SafeStopHooks { ai, before } => *before == self.safe_stop(*ai, *before),
            _ => true,
        })
    }

    /// Whether Safe stop's hooks are in the AI's settings after the undo.
    fn safe_stop(&self, ai: ToolId, before: bool) -> bool {
        let read = |path: &Path| match self.after.get(path) {
            Some(bytes) => Ok(bytes
                .as_deref()
                .map(|bytes| String::from_utf8_lossy(bytes).into_owned())),
            None => read_text(path),
        };
        before || (ai == ToolId::Codex && safe_stop::needed_in_codex(self.grace_home, &read))
    }

    /// Whether the undo turns a block or a project's note on or off.
    fn switches(&self) -> bool {
        let list = briefs::list_path(self.grace_home);
        self.after.keys().any(|path| {
            *path == list
                || path.ends_with(".grace/keep.toml")
                || path.ends_with(".claude/settings.local.json")
        })
    }

    /// Whether Grace's hooks stay in Antigravity's settings: undoing a fix
    /// leaves them while another block or note needs them. Undoing their own
    /// switch takes them out.
    fn keeps_antigravitys(&self) -> Result<bool> {
        Ok(self.switches() && self.in_codex()? != CodexHooks::default())
    }

    /// The hooks that the projects need in Codex once the undo is done.
    fn in_codex(&self) -> Result<CodexHooks> {
        let read = |path: &Path| match self.after.get(path) {
            Some(Some(bytes)) => Ok(Some(String::from_utf8_lossy(bytes).into_owned())),
            Some(None) => Ok(None),
            None => read_text(path),
        };
        hooks::needed_in_codex(self.store, self.grace_home, &read)
    }

    /// The PreToolUse matcher that the blocks in the project of `settings`
    /// need once the undo is done. A keep.toml Grace can't read needs none:
    /// Grace's hook lets every call through while it can't read the rules.
    fn hook_needed(&self, settings: &Path) -> Result<Option<String>> {
        let Some(project) = settings.parent().and_then(Path::parent) else {
            return Ok(None);
        };
        let rules = self
            .keep_after(project)?
            .and_then(|keep| keep.rules().ok())
            .unwrap_or_default();
        Ok(claude_settings::plan_for(&rules, &HookPlan::default()).pre_tool_use)
    }

    /// keep.toml in `project` as the undo leaves it; `None` when there's none
    /// or Grace can't read it.
    fn keep_after(&self, project: &Path) -> Result<Option<Keep>> {
        let path = Keep::path_for(project);
        let bytes = match self.after.get(&path) {
            Some(bytes) => bytes.clone(),
            None => read_if_present(&path)?,
        };
        Ok(bytes
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| Keep::parse(&path, &text).ok()))
    }
}

/// When undoing `change` gets planned. Grace's hooks and its block in
/// AGENTS.md follow the rules as the undo leaves them, so they come after
/// keep.toml. Codex's one list of hooks follows every project, so it's last.
fn turn(change: &Stored) -> u8 {
    let structural = change
        .structural
        .as_deref()
        .and_then(|json| serde_json::from_str(json).ok());
    match structural {
        Some(
            Structural::RemoveCodexHooks { .. }
            | Structural::SafeStopHooks { .. }
            | Structural::AntigravityHooks { .. },
        ) => 2,
        Some(Structural::RemoveClaudeHooks { .. } | Structural::RenderBlock) => 1,
        _ => 0,
    }
}

fn plan_undo(found: &Stored, current: Option<Vec<u8>>, undoing: &Undoing) -> Result<Step> {
    let path = Path::new(&found.change.path);
    let structural = found.structural.as_deref();
    let structural = structural.map(serde_json::from_str::<Structural>);
    let as_left = current.as_deref().map(fnv1a64).as_deref() == Some(found.after_hash.as_str());
    let no_copy = found.backup.as_deref() == Some("");
    let exactly = match &structural {
        _ if no_copy => false,
        Some(Ok(structural)) => as_left && undoing.can_go_back(structural, path)?,
        _ => as_left,
    };
    if exactly {
        let before = match &found.backup {
            Some(file) => Some(
                std::fs::read(file)
                    .with_context(|| format!("couldn't read the backup at {file}"))?,
            ),
            None => None,
        };
        return Ok(Step {
            result: Some(before),
            keep_copy: None,
        });
    }
    let structural = match structural {
        Some(structural) => structural
            .with_context(|| format!("Grace can't read how to undo change {}.", found.change.id))?,
        None => bail!(refusal(found)),
    };
    let leave = Step {
        result: None,
        keep_copy: None,
    };
    // The file is gone, and Grace's part with it.
    let Some(current) = current else {
        return Ok(leave);
    };
    if std::str::from_utf8(&current).is_err() {
        bail!(refusal(found));
    }
    let created = found.backup.is_none();
    Ok(without_part(&structural, path, current, created, undoing)?.unwrap_or(leave))
}

/// The step that takes just Grace's part out of a file, or `None` when that
/// changes nothing. A file that Grace `created` goes once it's empty.
fn without_part(
    structural: &Structural,
    path: &Path,
    current: Vec<u8>,
    created: bool,
    undoing: &Undoing,
) -> Result<Option<Step>> {
    let text = std::str::from_utf8(&current)?;
    let after = without_graces_part(structural, path, text, undoing)?;
    let Some(after) = after.filter(|after| after != text) else {
        return Ok(None);
    };
    let empty = matches!(after.trim(), "" | "{}");
    Ok(Some(Step {
        result: Some((!(created && empty)).then(|| after.into_bytes())),
        keep_copy: Some(current),
    }))
}

fn refusal(found: &Stored) -> String {
    let file = Path::new(&found.change.path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| found.change.path.clone());
    let saved = found
        .backup
        .as_deref()
        .filter(|backup| !backup.is_empty())
        .map(|b| format!(" The copy from before is at {b}."))
        .unwrap_or_default();
    format!(
        "{file} changed after Grace edited it, so Grace won't overwrite it. Your edits are safe.{saved}"
    )
}

/// The file's text without Grace's part, or `None` when that part is gone.
fn without_graces_part(
    structural: &Structural,
    path: &Path,
    text: &str,
    undoing: &Undoing,
) -> Result<Option<String>> {
    match structural {
        Structural::RemoveLine(line) => Ok(remove_line(text, line)),
        Structural::AddLine(line) => {
            let there = text.lines().any(|one| one.trim() == line.trim());
            Ok((!there).then(|| keep::append_line(text, line)))
        }
        Structural::RestoreRule { id, pinned, check } => {
            let mut keep = Keep::parse(path, text)?;
            if !keep.rules()?.iter().any(|rule| &rule.id == id) {
                return Ok(None);
            }
            keep.update_rule(id, None, Some(*pinned))?;
            keep.set_check(id, check.as_ref())?;
            Ok(Some(keep.to_text()))
        }
        Structural::RemoveDecision(id) => {
            let mut keep = Keep::parse(path, text)?;
            Ok(keep.remove_decision(id)?.then(|| keep.to_text()))
        }
        Structural::RemoveClaudeHooks { before, after } => claude_settings::with_change_undone(
            text,
            &sidecar::installed_cli(undoing.grace_home),
            before,
            after,
            undoing.hook_needed(path)?,
        ),
        Structural::RemoveCodexHooks { before, after } => codex_settings::with_change_undone(
            text,
            &sidecar::installed_cli(undoing.grace_home),
            *before,
            *after,
            undoing.in_codex()?,
        ),
        Structural::SafeStopHooks { ai, before } => safe_stop::settings::with(
            *ai,
            Some(text),
            &sidecar::installed_cli(undoing.grace_home),
            undoing.safe_stop(*ai, *before),
        ),
        Structural::RemoveNewFile => Ok(None),
        Structural::AntigravityServer { before, listed } => {
            ask::in_antigravity(Some(text), before.as_ref(), *listed)
        }
        Structural::AntigravityHooks { before: true } => Ok(None),
        Structural::AntigravityHooks { .. } if undoing.keeps_antigravitys()? => Ok(None),
        Structural::AntigravityHooks { before: false } => {
            let cli = sidecar::installed_cli(undoing.grace_home);
            antigravity_settings::with_hooks(Some(text), &cli, false)
        }
        Structural::AskEntry { ai, before } => ask::with_entry(*ai, Some(text), before.as_ref()),
        Structural::RemoveBlock => Ok(keep::without_block(text)),
        Structural::RenderBlock => {
            // A block someone took out stays out, and a keep.toml Grace can't
            // read leaves the block as it is.
            if !text.contains(keep::BEGIN_PREFIX) {
                return Ok(None);
            }
            let Some(keep) = path
                .parent()
                .map(|project| undoing.keep_after(project))
                .transpose()?
                .flatten()
            else {
                return Ok(None);
            };
            let (Ok(rules), Ok(decisions)) = (keep.rules(), keep.decisions()) else {
                return Ok(None);
            };
            keep::apply_block(Some(text), &rules, &decisions).map(Some)
        }
    }
}

/// `text` without the first line that reads `line`, or `None` when there's
/// no such line. When that line ended the file, a blank line left at the end
/// goes too: Grace adds one before a line it appends.
fn remove_line(text: &str, line: &str) -> Option<String> {
    let mut start = 0;
    for piece in text.split_inclusive('\n') {
        if piece.trim() == line.trim() {
            let end = start + piece.len();
            let mut out = format!("{}{}", &text[..start], &text[end..]);
            if end == text.len() {
                for ending in ["\r\n\r\n", "\n\n"] {
                    if out.ends_with(ending) {
                        out.truncate(out.len() - ending.len() / 2);
                        break;
                    }
                }
            }
            return Some(out);
        }
        start += piece.len();
    }
    None
}

fn apply(grace_home: &Path, path: &Path, step: &Step) -> Result<()> {
    if let Some(current) = &step.keep_copy
        && !ask::holds_others_keys(path)
    {
        back_up(grace_home, path, current)?;
    }
    match &step.result {
        None => Ok(()),
        Some(Some(bytes)) => replace(path, bytes),
        Some(None) => std::fs::remove_file(path)
            .with_context(|| format!("couldn't remove {}", path.display())),
    }
}

/// Records an undo, and closes the change's group once nothing in it is left.
fn mark_undone(store: &Store, change: &Change, now: &str) -> Result<()> {
    store.conn().execute(
        "UPDATE changes SET undone_at = ?1 WHERE id = ?2",
        params![now, change.id],
    )?;
    if let Some(group) = change.group_id {
        store.conn().execute(
            "UPDATE change_groups SET undone_at = ?1 WHERE id = ?2 AND undone_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM changes WHERE group_id = ?2 AND undone_at IS NULL)",
            params![now, group],
        )?;
    }
    Ok(())
}

/// Every change, newest first.
pub fn list(store: &Store) -> Result<Vec<Change>> {
    let mut statement = store
        .conn()
        .prepare(&format!("SELECT {COLUMNS} FROM changes ORDER BY id DESC"))?;
    let rows = statement.query_map([], stored)?;
    Ok(rows
        .map(|row| row.map(|found| found.change))
        .collect::<std::result::Result<_, _>>()?)
}

/// Every group of changes, newest first.
pub fn groups(store: &Store) -> Result<Vec<Group>> {
    let mut statement = store
        .conn()
        .prepare("SELECT id, made_at, summary, undone_at FROM change_groups ORDER BY id DESC")?;
    let mut groups: Vec<Group> = statement
        .query_map([], |r| {
            Ok(Group {
                id: r.get(0)?,
                made_at: r.get(1)?,
                summary: r.get(2)?,
                undone_at: r.get(3)?,
                changes: Vec::new(),
            })
        })?
        .collect::<std::result::Result<_, _>>()?;
    for change in list(store)? {
        if let Some(group) = groups
            .iter_mut()
            .find(|group| Some(group.id) == change.group_id)
        {
            group.changes.push(change);
        }
    }
    Ok(groups)
}

fn read_if_present(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("couldn't read {}", path.display())),
    }
}

/// Copies a file's bytes into `~/.grace/backups`, or to where
/// [`ask::backup_folder`] says, under a name no other backup has.
fn back_up(grace_home: &Path, path: &Path, bytes: &[u8]) -> Result<PathBuf> {
    let dir = ask::backup_folder(path).unwrap_or_else(|| grace_home.join("backups"));
    std::fs::create_dir_all(&dir).with_context(|| format!("couldn't create {}", dir.display()))?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".into());
    let stamp = timefmt::now_ms();
    let mut n = 1;
    loop {
        let file = match n {
            1 => dir.join(format!("{stamp}-{name}")),
            n => dir.join(format!("{stamp}-{n}-{name}")),
        };
        let failed = || format!("couldn't back up {} to {}", path.display(), file.display());
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&file)
        {
            Ok(mut out) => {
                as_private(path, &file).with_context(failed)?;
                out.write_all(bytes).with_context(failed)?;
                return Ok(file);
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => n += 1,
            Err(err) => return Err(err).with_context(failed),
        }
    }
}

/// Lets nobody read a copy of `path` who can't read `path` itself.
fn as_private(path: &Path, copy: &Path) -> std::io::Result<()> {
    match std::fs::metadata(path) {
        Ok(meta) if cfg!(unix) => std::fs::set_permissions(copy, meta.permissions()),
        _ => Ok(()),
    }
}

/// Writes through a temporary file in the same folder, so a crash never
/// leaves a half-written file behind. A link stays one: what it leads to
/// changes.
fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let target = std::fs::read_link(path).and_then(|_| std::fs::canonicalize(path));
    let path = target.as_deref().unwrap_or(path);
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("couldn't create {}", dir.display()))?;
    }
    files::save(path, bytes).with_context(|| format!("couldn't save {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::{Check, CheckKind};
    use crate::keep::Keep;
    use std::time::Duration;

    struct Setup {
        _dir: tempfile::TempDir,
        store: Store,
        grace_home: PathBuf,
        project: PathBuf,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let grace_home = dir.path().join("grace home");
        let project = dir.path().join("Maple & Moss");
        std::fs::create_dir_all(&project).unwrap();
        Setup {
            store: Store::open_in_memory().unwrap(),
            grace_home,
            project,
            _dir: dir,
        }
    }

    /// A change without its row couldn't be undone, and a row without its
    /// change would say what isn't so.
    #[test]
    fn a_file_and_its_row_change_together_or_not_at_all() {
        let mut s = setup();
        let db = s.project.join("grace.db");
        s.store = Store::open(&db).unwrap();
        let path = s.project.join("AGENTS.md");
        std::fs::write(&path, "before").unwrap();

        let busy = rusqlite::Connection::open(&db).unwrap();
        busy.execute_batch("BEGIN IMMEDIATE").unwrap();
        s.store.conn().busy_timeout(Duration::ZERO).unwrap();
        assert!(write_file(&mut s.store, &s.grace_home, &path, "after", "Change").is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "before");
        busy.execute_batch("ROLLBACK").unwrap();

        // A folder that can't be made: its name is a link to nowhere.
        #[cfg(unix)]
        {
            let folder = s.project.join("docs");
            std::os::unix::fs::symlink("nowhere/at/all", &folder).unwrap();
            let new = folder.join("new.md");
            let made = write_file(&mut s.store, &s.grace_home, &new, "after", "Change");
            let err = format!("{:#}", made.unwrap_err());
            assert!(err.contains("couldn't create"), "{err}");
        }
        assert_eq!(list(&s.store).unwrap(), []);
        let made = write_file(&mut s.store, &s.grace_home, &path, "after", "Change");
        assert_eq!(list(&s.store).unwrap(), [made.unwrap().unwrap()]);
    }

    #[test]
    fn undo_restores_the_exact_bytes() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        let original = b"# Agents\r\n\r\nBe kind.  \r\n".to_vec();
        std::fs::write(&path, &original).unwrap();

        let change = write_file(
            &mut s.store,
            &s.grace_home,
            &path,
            "# Agents\r\nNew\r\n",
            "Added a rules block to AGENTS.md",
        )
        .unwrap()
        .expect("the file changed");
        assert!(!change.created_file);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# Agents\r\nNew\r\n"
        );

        let undone = undo(&mut s.store, &s.grace_home, change.id).unwrap();
        assert!(undone.undone_at.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    #[test]
    fn undoing_a_created_file_removes_it() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        let change = write_file(
            &mut s.store,
            &s.grace_home,
            &path,
            "rules\n",
            "Created AGENTS.md",
        )
        .unwrap()
        .unwrap();
        assert!(change.created_file);
        undo(&mut s.store, &s.grace_home, change.id).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn undo_refuses_when_the_file_changed_since() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        std::fs::write(&path, "old\n").unwrap();
        let change = write_file(&mut s.store, &s.grace_home, &path, "grace\n", "Edited")
            .unwrap()
            .unwrap();
        std::fs::write(&path, "grace\nand my own edit\n").unwrap();

        let err = undo(&mut s.store, &s.grace_home, change.id).unwrap_err();
        assert!(err.to_string().contains("changed after Grace"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "grace\nand my own edit\n"
        );
    }

    #[test]
    fn undo_happens_once() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        let change = write_file(&mut s.store, &s.grace_home, &path, "x\n", "Created")
            .unwrap()
            .unwrap();
        undo(&mut s.store, &s.grace_home, change.id).unwrap();
        let err = undo(&mut s.store, &s.grace_home, change.id).unwrap_err();
        assert!(err.to_string().contains("already undone"), "{err}");
        assert!(undo(&mut s.store, &s.grace_home, 999).is_err());
    }

    #[test]
    fn writing_the_same_text_records_nothing() {
        let mut s = setup();
        let path = s.project.join("AGENTS.md");
        std::fs::write(&path, "same\n").unwrap();
        assert!(
            write_file(&mut s.store, &s.grace_home, &path, "same\n", "Edited")
                .unwrap()
                .is_none()
        );
        assert!(list(&s.store).unwrap().is_empty());
    }

    #[test]
    fn lists_changes_newest_first() {
        let mut s = setup();
        let first = s.project.join("AGENTS.md");
        let second = s.project.join("CLAUDE.md");
        write_file(&mut s.store, &s.grace_home, &first, "a\n", "First").unwrap();
        write_file(&mut s.store, &s.grace_home, &second, "b\n", "Second").unwrap();
        let summaries: Vec<String> = list(&s.store)
            .unwrap()
            .into_iter()
            .map(|c| c.summary)
            .collect();
        assert_eq!(summaries, ["Second", "First"]);
    }

    fn write_in(
        s: &mut Setup,
        group: Option<i64>,
        name: &str,
        contents: &str,
        structural: Option<Structural>,
    ) -> Change {
        let path = s.project.join(name);
        write(
            &mut s.store,
            &s.grace_home,
            &Write {
                path: &path,
                contents,
                summary: &format!("Edited {name}"),
                group,
                structural,
            },
        )
        .unwrap()
        .expect("the file changed")
    }

    #[test]
    fn a_group_undoes_together() {
        let mut s = setup();
        let agents = b"# Agents\r\n\r\nBe kind.\r\n".to_vec();
        let claude = b"Notes\n".to_vec();
        std::fs::write(s.project.join("AGENTS.md"), &agents).unwrap();
        std::fs::write(s.project.join("CLAUDE.md"), &claude).unwrap();
        let group = begin_group(&s.store, "Fixed R1 in Maple & Moss").unwrap();
        write_in(
            &mut s,
            Some(group),
            "AGENTS.md",
            "# Agents\r\nblock\r\n",
            None,
        );
        write_in(
            &mut s,
            Some(group),
            "CLAUDE.md",
            "Notes\n\n@AGENTS.md\n",
            Some(Structural::RemoveLine("@AGENTS.md".into())),
        );
        write_in(&mut s, Some(group), "report.md", "# Report\n", None);

        let undone = undo_group(&mut s.store, &s.grace_home, group).unwrap();
        assert_eq!(undone.len(), 3);
        assert_eq!(std::fs::read(s.project.join("AGENTS.md")).unwrap(), agents);
        assert_eq!(std::fs::read(s.project.join("CLAUDE.md")).unwrap(), claude);
        assert!(!s.project.join("report.md").exists());

        let listed = groups(&s.store).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].summary, "Fixed R1 in Maple & Moss");
        assert!(listed[0].undone_at.is_some());
        assert_eq!(listed[0].changes.len(), 3);
        assert!(
            listed[0]
                .changes
                .iter()
                .all(|c| c.undone_at.is_some() && c.group_id == Some(group))
        );
        let err = undo_group(&mut s.store, &s.grace_home, group).unwrap_err();
        assert!(err.to_string().contains("already undone"), "{err}");
    }

    #[test]
    fn a_group_refuses_as_a_whole() {
        let mut s = setup();
        std::fs::write(s.project.join("AGENTS.md"), "old\n").unwrap();
        let group = begin_group(&s.store, "Fixed R1").unwrap();
        write_in(&mut s, Some(group), "AGENTS.md", "grace\n", None);
        write_in(&mut s, Some(group), "report.md", "# Report\n", None);
        std::fs::write(s.project.join("AGENTS.md"), "grace\nmy own edit\n").unwrap();

        let err = undo_group(&mut s.store, &s.grace_home, group)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("AGENTS.md") && err.contains("changed after Grace"),
            "{err}"
        );
        assert_eq!(
            std::fs::read_to_string(s.project.join("AGENTS.md")).unwrap(),
            "grace\nmy own edit\n"
        );
        assert!(s.project.join("report.md").exists(), "nothing was undone");
        assert!(groups(&s.store).unwrap()[0].undone_at.is_none());
    }

    #[test]
    fn undoing_a_groups_last_change_marks_the_group_undone() {
        let mut s = setup();
        let group = begin_group(&s.store, "Fixed R1").unwrap();
        let first = write_in(&mut s, Some(group), "a.md", "a\n", None);
        let second = write_in(&mut s, Some(group), "b.md", "b\n", None);
        undo(&mut s.store, &s.grace_home, second.id).unwrap();
        assert!(groups(&s.store).unwrap()[0].undone_at.is_none());
        undo(&mut s.store, &s.grace_home, first.id).unwrap();
        assert!(groups(&s.store).unwrap()[0].undone_at.is_some());
    }

    #[test]
    fn structural_undo_keeps_later_edits() {
        let mut s = setup();
        let path = s.project.join(".gitignore");
        std::fs::write(&path, "target/\r\n").unwrap();
        let change = write_in(
            &mut s,
            None,
            ".gitignore",
            "target/\r\n.claude/settings.local.json\r\n",
            Some(Structural::RemoveLine(".claude/settings.local.json".into())),
        );
        let edited = "target/\r\n.claude/settings.local.json\r\nnode_modules/\r\n";
        std::fs::write(&path, edited).unwrap();

        undo(&mut s.store, &s.grace_home, change.id).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "target/\r\nnode_modules/\r\n"
        );
        let backups: Vec<String> = std::fs::read_dir(s.grace_home.join("backups"))
            .unwrap()
            .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
            .collect();
        assert!(
            backups.contains(&edited.to_string()),
            "the edited file is backed up before undo: {backups:?}"
        );
    }

    #[test]
    fn structural_undo_of_a_created_file_removes_it_when_nothing_else_is_left() {
        let mut s = setup();
        let path = s.project.join(".gitignore");
        let line = ".claude/settings.local.json";
        let change = write_in(
            &mut s,
            None,
            ".gitignore",
            &format!("{line}\n"),
            Some(Structural::RemoveLine(line.into())),
        );
        std::fs::write(&path, format!("{line}\n\n")).unwrap();
        undo(&mut s.store, &s.grace_home, change.id).unwrap();
        assert!(!path.exists());
    }

    fn maple_keep(s: &Setup) -> Keep {
        let mut keep = Keep::create(&s.project, "Maple & Moss");
        keep.add_rule("Use pnpm, never npm.", false).unwrap();
        keep.save().unwrap();
        Keep::load(&s.project).unwrap().unwrap()
    }

    #[test]
    fn structural_undo_restores_a_rule_and_keeps_new_ones() {
        let mut s = setup();
        let mut keep = maple_keep(&s);
        keep.update_rule("R1", None, Some(true)).unwrap();
        let block = Check {
            kind: CheckKind::BashForbid {
                pattern: r"\bnpm\b".into(),
            },
            block: true,
        };
        keep.set_check("R1", Some(&block)).unwrap();
        let path = Keep::path_for(&s.project);
        let change = write(
            &mut s.store,
            &s.grace_home,
            &Write {
                path: &path,
                contents: &keep.to_text(),
                summary: "Blocked R1",
                group: None,
                structural: Some(Structural::RestoreRule {
                    id: "R1".into(),
                    pinned: false,
                    check: None,
                }),
            },
        )
        .unwrap()
        .unwrap();
        let mut keep = Keep::load(&s.project).unwrap().unwrap();
        keep.add_rule("Write tests first.", false).unwrap();
        keep.save().unwrap();

        undo(&mut s.store, &s.grace_home, change.id).unwrap();
        let rules = Keep::load(&s.project).unwrap().unwrap().rules().unwrap();
        assert_eq!(rules.len(), 2);
        assert!(!rules[0].pinned);
        assert_eq!(rules[0].check, None);
        assert_eq!(rules[1].text, "Write tests first.");
    }

    #[test]
    fn structural_undo_removes_only_graces_decision() {
        let mut s = setup();
        let mut keep = maple_keep(&s);
        let id = keep
            .add_decision("R1 wins: Use pnpm, never npm.", "2026-12-03")
            .unwrap();
        let path = Keep::path_for(&s.project);
        let change = write(
            &mut s.store,
            &s.grace_home,
            &Write {
                path: &path,
                contents: &keep.to_text(),
                summary: "Recorded D1",
                group: None,
                structural: Some(Structural::RemoveDecision(id)),
            },
        )
        .unwrap()
        .unwrap();
        let mut keep = Keep::load(&s.project).unwrap().unwrap();
        keep.add_decision("Use PostgreSQL.", "2026-12-04").unwrap();
        keep.save().unwrap();

        undo(&mut s.store, &s.grace_home, change.id).unwrap();
        let decisions = Keep::load(&s.project)
            .unwrap()
            .unwrap()
            .decisions()
            .unwrap();
        assert_eq!(decisions.len(), 1);
        assert_eq!(decisions[0].text, "Use PostgreSQL.");
    }
}
