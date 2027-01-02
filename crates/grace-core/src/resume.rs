//! Where you left off (spec §8.4): one card per project worked on in the
//! last 30 days, the suggested next step, the project's uncommitted changes
//! and the brief a new session can start with. Rules only, no AI (R10), and
//! every item cites the session and line it came from (R11).

use crate::incidents::{self, IncidentState};
use crate::keep::Keep;
use crate::manifest::{self, Status};
use crate::memory_check::Source;
use crate::store::{ProjectRow, SessionQuery, SessionRow, Store};
use crate::{BoundaryKind, Redactor, TaskStatus, ToolId, timefmt};
use crate::{handoff, memory_watch, paths, process, redact, saved_tests, tasks};
use anyhow::Result;
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

/// Home shows the projects worked on in the last 30 days.
pub const ACTIVE_DAYS: i64 = 30;
/// A card's open tasks come from the last 7 days of work on its project.
pub const TASK_DAYS: i64 = 7;
/// A card names this many changed files and counts the rest.
pub const CARD_FILES: usize = 10;
/// The most a brief may take of a new session's context.
pub const BRIEF_TOKENS: usize = 300;
const DAY_MS: i64 = 86_400_000;

/// Home: what needs a look today, and where you left off in each project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Home {
    /// Open problems, then the rules lost today: in a hand-off, or pinned
    /// ones at another context change. Then memories that go against a rule.
    pub needs_a_look: Vec<NeedsALook>,
    /// Rules were checked today, and every one reached the AI at each context
    /// change since midnight, and at each session's latest one.
    pub all_reached_today: bool,
    /// Most recently worked on first.
    pub cards: Vec<Card>,
}

/// One thing that needs a look, and where to look.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NeedsALook {
    /// A broken rule: Why it broke explains it.
    Problem {
        incident_id: i64,
        rule_id: String,
        rule_text: String,
        project_id: i64,
        project: String,
    },
    /// The pinned rules that didn't reach the AI after the latest context
    /// change of the project's latest session.
    Lost {
        rules: Vec<LostRule>,
        project_id: i64,
        project: String,
        change: BoundaryKind,
        /// The request the check read.
        at: Cite,
    },
    /// The rules that didn't come along to another AI in the project's last
    /// hand-off, if that's where the person works now.
    Handoff {
        mark: String,
        tool: ToolId,
        rules: Vec<LostRule>,
        project_id: i64,
        project: String,
    },
    /// An AI's memory that goes against rules or decisions (spec §8.8).
    Memory {
        source: Source,
        /// Their IDs.
        rules: Vec<String>,
        project_id: i64,
        project: String,
    },
    /// A test saved with a fix that no longer holds.
    SavedTest {
        incident_id: i64,
        rule_id: String,
        file: String,
        project_id: i64,
        project: String,
    },
    /// An AI asked the person for Safe stop.
    SafeStop {
        project_id: i64,
        project: String,
        tool: Option<ToolId>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LostRule {
    pub rule_id: String,
    pub rule_text: String,
}

/// Where you left off in one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Card {
    pub project: ProjectRef,
    pub last_session: LastSession,
    /// The last thing you asked in the last session.
    pub last_asked: Option<Asked>,
    /// The files the last session's edits changed.
    pub files_changed: FilesChanged,
    /// In progress first, then still to do.
    pub open_tasks: Vec<OpenTask>,
    /// The open tasks you added in Grace, in the order you added them.
    pub your_tasks: Vec<tasks::UserTask>,
    /// Newest first.
    pub open_problems: Vec<OpenProblem>,
    /// From git, when asked for: Home shows the card first.
    pub uncommitted: Option<Uncommitted>,
    pub next_step: NextStep,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProjectRef {
    pub id: i64,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LastSession {
    pub session_ref: i64,
    pub session_id: String,
    pub tool: ToolId,
    pub title: Option<String>,
    pub started_at: Option<String>,
    pub last_active_at: Option<String>,
    pub duration_ms: Option<i64>,
    pub turns: u32,
}

/// The transcript line something came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Cite {
    pub session_ref: i64,
    pub line_no: u64,
    pub turn: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asked {
    pub text: String,
    pub at: Cite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FilesChanged {
    pub total: usize,
    /// Up to [`CARD_FILES`], most recently edited first.
    pub recent: Vec<ChangedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangedFile {
    /// Relative to the project when it's inside it, with forward slashes.
    pub path: String,
    pub edits: u32,
    /// The latest edit.
    pub at: Cite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenTask {
    pub text: String,
    pub status: TaskStatus,
    /// Where the task last changed.
    pub at: Cite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenProblem {
    pub incident_id: i64,
    pub rule_id: String,
    pub rule_text: String,
    pub opened_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Uncommitted {
    /// As `git status` lists them, relative to the repository.
    pub files: Vec<UncommittedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UncommittedFile {
    pub path: String,
    pub change: FileChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChange {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
}

/// The suggested next step. The first rule that matches wins: an open
/// problem, a task in progress, uncommitted changes, then what you last asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NextStep {
    Problem {
        incident_id: i64,
        rule_id: String,
        rule_text: String,
    },
    Task {
        text: String,
        at: Cite,
    },
    Uncommitted {
        files: usize,
    },
    LastAsked {
        text: String,
        at: Cite,
    },
    /// Nothing else to go on.
    OpenSession {
        session_ref: i64,
    },
}

impl NextStep {
    /// The step in one plain sentence, for the CLI and the brief.
    pub fn sentence(&self) -> String {
        match self {
            NextStep::Problem {
                rule_id, rule_text, ..
            } => format!("Look at why {rule_id} broke: “{rule_text}”"),
            NextStep::Task { text, .. } => format!("Carry on with “{text}”."),
            NextStep::Uncommitted { files: 1 } => {
                "Review the uncommitted file, then commit it.".into()
            }
            NextStep::Uncommitted { files } => {
                format!("Review the {files} uncommitted files, then commit them.")
            }
            NextStep::LastAsked { text, .. } => {
                format!("Pick up from what you last asked: “{text}”")
            }
            NextStep::OpenSession { .. } => "Open the last session to see where it stopped.".into(),
        }
    }
}

/// Home's data: a card for each project worked on in the [`ACTIVE_DAYS`]
/// before `now_ms`, and what needs a look since `today_from_ms` (the app
/// sends local midnight). Reads only Grace's database, and the rules of the
/// projects worked on today or whose hand-off lost some, so it stays fast.
pub fn home(store: &Store, now_ms: i64, today_from_ms: i64) -> Result<Home> {
    let problems = open_problems(store)?;
    let active_from = now_ms - ACTIVE_DAYS * DAY_MS;
    let projects = store.list_projects()?;
    let mut cards = Vec::new();
    for project in &projects {
        let last = project
            .last_active_at
            .as_deref()
            .and_then(timefmt::parse_rfc3339_ms);
        if last.is_some_and(|last| last >= active_from)
            && let Some(card) = build(store, project, None, &problems)?
        {
            cards.push(card);
        }
    }
    let today = timefmt::format_rfc3339_ms(today_from_ms);
    let mut needs_a_look = Vec::new();
    for (path, problem) in &problems {
        if let Some(project) = projects.iter().find(|project| project.path == *path) {
            needs_a_look.push(NeedsALook::Problem {
                incident_id: problem.incident_id,
                rule_id: problem.rule_id.clone(),
                rule_text: problem.rule_text.clone(),
                project_id: project.id,
                project: project.name.clone(),
            });
        }
    }
    for project in &projects {
        // A rule that was lost and then broken is one thing to look at.
        let mut named: Vec<String> = problems
            .iter()
            .filter(|(path, _)| *path == project.path)
            .map(|(_, problem)| problem.rule_id.clone())
            .collect();
        let in_handoff = lost_in_handoff(store, project, &today, &named)?;
        if let Some(NeedsALook::Handoff { rules, .. }) = &in_handoff {
            named.extend(rules.iter().map(|rule| rule.rule_id.clone()));
        }
        needs_a_look.extend(in_handoff);
        needs_a_look.extend(lost_today(store, project, &today, &named)?);
        needs_a_look.extend(against_rules(store, project)?);
        let tests = saved_tests::failed(store, &project.path)?.into_iter();
        needs_a_look.extend(tests.map(|one| NeedsALook::SavedTest {
            incident_id: one.incident_id,
            rule_id: one.rule_id,
            file: one.file,
            project_id: project.id,
            project: project.name.clone(),
        }));
    }
    Ok(Home {
        all_reached_today: needs_a_look.is_empty()
            && all_reached(store, &today)?
            && nothing_unchecked(store, &projects, &today)?,
        needs_a_look,
        cards,
    })
}

/// One project's card, however long ago it was worked on. `None` when Grace
/// has no session for it.
pub fn card(store: &Store, project_id: i64) -> Result<Option<Card>> {
    card_from(store, project_id, None)
}

/// The same for the chat with this session ID, as it was left before it: that
/// chat isn't the last session. `None` when the project has no other.
pub fn card_before(store: &Store, project_id: i64, session_id: &str) -> Result<Option<Card>> {
    let Some(project) = store.project(project_id)? else {
        return Ok(None);
    };
    let query = SessionQuery {
        project: Some(project.path.clone()),
        limit: 2,
        ..SessionQuery::default()
    };
    let sessions = store.list_sessions(&query)?;
    match sessions
        .into_iter()
        .find(|one| one.session_id != session_id)
    {
        Some(last) => build_from(store, &project, last, &open_problems(store)?).map(Some),
        None => Ok(None),
    }
}

/// The same for the project's last session with `tool`, if it names one.
pub fn card_from(store: &Store, project_id: i64, tool: Option<ToolId>) -> Result<Option<Card>> {
    let Some(project) = store.project(project_id)? else {
        return Ok(None);
    };
    build(store, &project, tool, &open_problems(store)?)
}

/// Where the person last worked, for the tray: "Last worked in Maple & Moss,
/// 2 hours ago". `None` before the first session.
pub fn last_worked(store: &Store, now_ms: i64) -> Result<Option<String>> {
    Ok(store.list_projects()?.into_iter().find_map(|project| {
        let last = timefmt::parse_rfc3339_ms(project.last_active_at.as_deref()?)?;
        let ago = timefmt::relative_time(now_ms - last);
        Some(format!("Last worked in {}, {ago}", project.name))
    }))
}

/// Adds what git says is uncommitted, which can change the next step.
pub fn with_uncommitted(card: &mut Card, uncommitted: Option<Uncommitted>) {
    card.uncommitted = uncommitted;
    card.next_step = next_step(card);
}

/// The next step for a card, by the rules on [`NextStep`].
pub fn next_step(card: &Card) -> NextStep {
    if let Some(problem) = card.open_problems.first() {
        return NextStep::Problem {
            incident_id: problem.incident_id,
            rule_id: problem.rule_id.clone(),
            rule_text: problem.rule_text.clone(),
        };
    }
    if let Some(task) = card
        .open_tasks
        .iter()
        .find(|task| task.status == TaskStatus::InProgress)
    {
        return NextStep::Task {
            text: task.text.clone(),
            at: task.at,
        };
    }
    if let Some(uncommitted) = &card.uncommitted
        && !uncommitted.files.is_empty()
    {
        return NextStep::Uncommitted {
            files: uncommitted.files.len(),
        };
    }
    match &card.last_asked {
        Some(asked) => NextStep::LastAsked {
            text: asked.text.clone(),
            at: asked.at,
        },
        None => NextStep::OpenSession {
            session_ref: card.last_session.session_ref,
        },
    }
}

/// Every open problem, with its project's path.
fn open_problems(store: &Store) -> Result<Vec<(String, OpenProblem)>> {
    let mut open: Vec<(String, OpenProblem)> = incidents::list(store, None)?
        .into_iter()
        .filter(|row| row.state == IncidentState::Open)
        .map(|row| {
            let problem = OpenProblem {
                incident_id: row.id,
                rule_id: row.rule_id,
                rule_text: row.rule_text,
                opened_at: row.opened_at,
            };
            (row.project_path, problem)
        })
        .collect();
    open.sort_by(|(_, a), (_, b)| b.opened_at.cmp(&a.opened_at));
    Ok(open)
}

fn build(
    store: &Store,
    project: &ProjectRow,
    tool: Option<ToolId>,
    problems: &[(String, OpenProblem)],
) -> Result<Option<Card>> {
    let query = SessionQuery {
        project: Some(project.path.clone()),
        tool,
        limit: 1,
        ..SessionQuery::default()
    };
    let Some(last) = store.list_sessions(&query)?.into_iter().next() else {
        return Ok(None);
    };
    build_from(store, project, last, problems).map(Some)
}

fn build_from(
    store: &Store,
    project: &ProjectRow,
    last: SessionRow,
    problems: &[(String, OpenProblem)],
) -> Result<Card> {
    let edits = store.session_edits(last.id)?;
    let files_changed = FilesChanged {
        total: edits.len(),
        recent: edits
            .into_iter()
            .take(CARD_FILES)
            .map(|edit| ChangedFile {
                path: display_path(&project.path, &edit.path),
                edits: edit.edits,
                at: Cite {
                    session_ref: last.id,
                    line_no: edit.line_no,
                    turn: edit.turn,
                },
            })
            .collect(),
    };
    let (started, ended) = (last.started_at.as_deref(), last.last_active_at.as_deref());
    let duration_ms = timefmt::elapsed_ms(started, ended);
    let mut card = Card {
        project: ProjectRef {
            id: project.id,
            name: project.name.clone(),
            path: project.path.clone(),
        },
        last_asked: last_asked(store, last.id)?,
        files_changed,
        open_tasks: open_tasks(store, project.id)?,
        your_tasks: tasks::open(store, &project.path)?,
        open_problems: problems
            .iter()
            .filter(|(path, _)| *path == project.path)
            .map(|(_, problem)| problem.clone())
            .collect(),
        uncommitted: None,
        next_step: NextStep::OpenSession {
            session_ref: last.id,
        },
        last_session: LastSession {
            session_ref: last.id,
            session_id: last.session_id,
            tool: last.tool,
            title: last.title,
            started_at: last.started_at,
            last_active_at: last.last_active_at,
            duration_ms,
            turns: last.turns,
        },
    };
    card.next_step = next_step(&card);
    Ok(card)
}

/// The session's last prompt, as the reader stored it (redacted).
fn last_asked(store: &Store, session_ref: i64) -> Result<Option<Asked>> {
    Ok(store
        .conn()
        .query_row(
            "SELECT summary, line_no, turn FROM events
             WHERE session_ref = ?1 AND kind = 'user_message'
               AND json_extract(detail, '$.meta') = 0
             ORDER BY seq DESC LIMIT 1",
            [session_ref],
            |row| {
                Ok(Asked {
                    text: row.get(0)?,
                    at: Cite {
                        session_ref,
                        line_no: row.get::<_, i64>(1)? as u64,
                        turn: row.get(2)?,
                    },
                })
            },
        )
        .optional()?)
}

/// The open tasks in the task lists of the sessions active in the
/// [`TASK_DAYS`] up to the last work in the project, so a project left weeks
/// ago still shows where it stopped. In progress first, then still to do,
/// newest session first. When a session's transcript has several copies,
/// only the latest counts, and so does the newest of two sessions with the
/// same task: an AI that carries on from another one takes over its list.
fn open_tasks(store: &Store, project_id: i64) -> Result<Vec<OpenTask>> {
    let last = store.last_worked(project_id)?;
    let last_ms = last.as_deref().and_then(timefmt::parse_rfc3339_ms);
    let from = last_ms.map(|ms| timefmt::format_rfc3339_ms(ms - TASK_DAYS * DAY_MS));
    let mut statement = store.conn().prepare_cached(
        "SELECT t.session_ref, t.text, t.status, t.line_no, t.turn
         FROM session_tasks t JOIN latest_sessions s ON s.id = t.session_ref
         WHERE s.project_id = ?1 AND (?2 IS NULL OR s.last_active_at >= ?2)
         ORDER BY s.last_active_at DESC, s.id DESC, t.idx",
    )?;
    let all = statement
        .query_map(params![project_id, from], |row| {
            let status: String = row.get(2)?;
            Ok(OpenTask {
                text: row.get(1)?,
                status: TaskStatus::parse(&status).unwrap_or(TaskStatus::Pending),
                at: Cite {
                    session_ref: row.get(0)?,
                    line_no: row.get::<_, i64>(3)? as u64,
                    turn: row.get(4)?,
                },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let words = |task: &OpenTask| {
        let text = redact::one_line(&task.text).to_lowercase();
        text.trim_end_matches('.').to_string()
    };
    let mut newer = HashSet::new();
    let mut tasks = Vec::new();
    for session in all.chunk_by(|a, b| a.at.session_ref == b.at.session_ref) {
        let open = session
            .iter()
            .filter(|task| task.status != TaskStatus::Completed && !newer.contains(&words(task)));
        tasks.extend(open.cloned());
        newer.extend(session.iter().map(words));
    }
    tasks.sort_by_key(|task| task.status != TaskStatus::InProgress);
    Ok(tasks)
}

/// The rules that the project's last hand-off lost, except the ones in
/// `named`. `None` when there are none, when the person has worked in another
/// of its chats since, and when the one with the note wasn't active since
/// `today`.
fn lost_in_handoff(
    store: &Store,
    project: &ProjectRow,
    today: &str,
    named: &[String],
) -> Result<Option<NeedsALook>> {
    let Some(lost) = handoff::lost_last(store, &project.path)? else {
        return Ok(None);
    };
    let active = lost.last_active_at.as_deref().unwrap_or_default();
    let latest = store.last_worked(project.id)?.unwrap_or_default();
    if active < today || active < latest.as_str() {
        return Ok(None);
    }
    // An AI can read its files again, and then it has them after all.
    let checks = manifest::saved(store, lost.session_ref)?;
    let last = checks.iter().map(|check| check.boundary_idx).max();
    let has = |id: &str, text: &str| {
        checks.iter().any(|check| {
            let one = &check.delivery;
            Some(check.boundary_idx) == last
                && (one.rule_id.as_str(), one.rule_text.as_str()) == (id, text)
                && one.status == Status::Reached
        })
    };
    // The project's own page says when its rules can't be read.
    let rules = lost.rules().unwrap_or_default().into_iter();
    let rules: Vec<LostRule> = rules
        .filter(|rule| !named.contains(&rule.id) && !has(&rule.id, &rule.text))
        .map(|rule| LostRule {
            rule_id: rule.id,
            rule_text: rule.text,
        })
        .collect();
    Ok((!rules.is_empty()).then(|| NeedsALook::Handoff {
        mark: lost.mark,
        tool: lost.tool,
        rules,
        project_id: project.id,
        project: project.name.clone(),
    }))
}

/// The AIs whose memory goes against the project's rules, one thing each.
fn against_rules(store: &Store, project: &ProjectRow) -> Result<Vec<NeedsALook>> {
    let open = memory_watch::worth_a_look(store, &project.path)?;
    let named = open.into_iter().map(|(source, rules)| NeedsALook::Memory {
        source,
        rules,
        project_id: project.id,
        project: project.name.clone(),
    });
    Ok(named.collect())
}

/// The pinned rules a project's latest session has lost, except the ones in
/// `named`. `None` when there are none, or it wasn't active since `today`.
fn lost_today(
    store: &Store,
    project: &ProjectRow,
    today: &str,
    named: &[String],
) -> Result<Option<NeedsALook>> {
    let latest: Option<(i64, i64)> = store
        .conn()
        .prepare_cached(
            "SELECT s.id, (SELECT MAX(boundary_idx) FROM rule_deliveries WHERE session_ref = s.id)
             FROM sessions s
             WHERE s.project_id = ?1 AND s.last_active_at >= ?2
               AND EXISTS (SELECT 1 FROM rule_deliveries x WHERE x.session_ref = s.id)
             ORDER BY s.last_active_at DESC, s.id DESC LIMIT 1",
        )?
        .query_row(params![project.id, today], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((session_ref, latest)) = latest else {
        return Ok(None);
    };
    // One of Grace's own notes: what it lost is `lost_in_handoff`'s.
    if handoff::is_known(store, session_ref, latest)? {
        return Ok(None);
    }
    let mut rules = Vec::new();
    let mut line_no = 0;
    for check in manifest::saved(store, session_ref)? {
        let one = check.delivery;
        let lost = check.boundary_idx == latest && one.pinned && one.status == Status::Lost;
        if !lost || named.contains(&one.rule_id) || handoff::left_behind(store, session_ref, &one)?
        {
            continue;
        }
        line_no = one.line_no;
        rules.push(LostRule {
            rule_id: one.rule_id,
            rule_text: one.rule_text,
        });
    }
    if rules.is_empty() {
        return Ok(None);
    }
    // A note from elsewhere took nothing away, so they were lost before it.
    let change: Option<String> = store
        .conn()
        .query_row(
            "SELECT kind FROM boundaries
             WHERE session_ref = ?1 AND idx <= ?2 AND kind != 'handoff'
             ORDER BY idx DESC LIMIT 1",
            [session_ref, latest],
            |row| row.get(0),
        )
        .optional()?;
    let change = change.as_deref().and_then(BoundaryKind::parse);
    Ok(Some(NeedsALook::Lost {
        rules,
        project_id: project.id,
        project: project.name.clone(),
        change: change.unwrap_or(BoundaryKind::SessionStart),
        at: Cite {
            session_ref,
            line_no,
            turn: None,
        },
    }))
}

/// Whether rules were checked in the sessions active since `today`, and every
/// one reached the AI at each context change since then, and at each session's
/// latest one.
fn all_reached(store: &Store, today: &str) -> Result<bool> {
    Ok(store.conn().query_row(
        "SELECT COUNT(*) > 0 AND COALESCE(SUM(d.status != 'reached'), 0) = 0
         FROM rule_deliveries d
         JOIN sessions s ON s.id = d.session_ref
         LEFT JOIN boundaries b ON b.session_ref = d.session_ref AND b.idx = d.boundary_idx
         WHERE s.last_active_at >= ?1
           AND (b.ts >= ?1
                OR d.boundary_idx = (SELECT MAX(x.boundary_idx) FROM rule_deliveries x
                                     WHERE x.session_ref = d.session_ref))",
        [today],
        |row| row.get(0),
    )?)
}

/// Whether the rules of every project worked on since `today` could be read,
/// and each of its sessions since then that got an answer has a result. Web
/// chats get no rules, so they don't count.
fn nothing_unchecked(store: &Store, projects: &[ProjectRow], today: &str) -> Result<bool> {
    for project in projects {
        if project
            .last_active_at
            .as_deref()
            .is_none_or(|last| last < today)
        {
            continue;
        }
        let keep = Keep::load(Path::new(&project.path));
        let Ok(rules) = keep.and_then(|keep| keep.map(|keep| keep.rules()).transpose()) else {
            return Ok(false);
        };
        if rules.unwrap_or_default().is_empty() {
            continue;
        }
        let mut statement = store.conn().prepare_cached(
            "SELECT DISTINCT tool FROM sessions s
             WHERE project_id = ?1 AND last_active_at >= ?2 AND turns > 0
               AND NOT EXISTS (SELECT 1 FROM rule_deliveries d WHERE d.session_ref = s.id)",
        )?;
        let tools = statement.query_map(params![project.id, today], |row| row.get(0))?;
        for tool in tools {
            let tool: String = tool?;
            if ToolId::parse(&tool).is_none_or(|tool| !tool.is_web()) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// A file's path as a card shows it: relative to the project when it's
/// inside it, with forward slashes.
fn display_path(project: &str, path: &str) -> String {
    paths::relative_to(path, project)
        .filter(|relative| !relative.is_empty())
        .unwrap_or_else(|| paths::forward_slashes(path))
}

/// The folder's uncommitted changes, from `git status`. `None` when it isn't
/// in a git repository, or git isn't installed. Git runs on this computer,
/// takes no lock the person's own git commands could trip on, fetches nothing,
/// and runs no program the repository's settings name: not `core.fsmonitor`,
/// not its filters, and nothing in its submodules.
pub fn uncommitted(folder: &Path) -> Option<Uncommitted> {
    let mut status = process::git(folder)?;
    status.args(["-c", "core.fsmonitor=false"]);
    for filter in own_filters(folder)? {
        for off in ["clean=", "process=", "required=false"] {
            status.arg("-c").arg(format!("filter.{filter}.{off}"));
        }
    }
    let output = status
        .args([
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=normal",
            "--ignore-submodules=dirty",
            // Only this folder's, when the repository is bigger.
            "--",
            ".",
        ])
        .output()
        .ok()?;
    output.status.success().then(|| Uncommitted {
        files: porcelain(&output.stdout),
    })
}

/// The filters the repository's own settings define, by name. The person's
/// own, such as Git LFS, aren't among them. `None` when git can't say, or one
/// has a name that can't be turned off on the command line.
fn own_filters(folder: &Path) -> Option<BTreeSet<String>> {
    let output = process::git(folder)?
        .args(["config", "--show-scope", "--name-only", "-z"])
        .args(["--get-regexp", r"^filter\."])
        .output()
        .ok()?;
    match output.status.code() {
        Some(0) => {}
        // Nothing is set.
        Some(1) => return Some(BTreeSet::new()),
        _ => return None,
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let mut parts = text.split('\0');
    let mut filters = BTreeSet::new();
    while let (Some(scope), Some(key)) = (parts.next(), parts.next()) {
        if !matches!(scope, "local" | "worktree") {
            continue;
        }
        let name = key
            .strip_prefix("filter.")
            .and_then(|rest| rest.rsplit_once('.'));
        if let Some((name, _)) = name {
            if name.contains('=') {
                return None;
            }
            filters.insert(name.to_string());
        }
    }
    Some(filters)
}

/// `git status --porcelain=v1 -z`: "XY path", where a rename or copy is
/// followed by its old path.
fn porcelain(output: &[u8]) -> Vec<UncommittedFile> {
    let mut files = Vec::new();
    let mut entries = output.split(|byte| *byte == 0);
    while let Some(entry) = entries.next() {
        let (Some(&x), Some(&y), Some(path)) = (entry.first(), entry.get(1), entry.get(3..)) else {
            continue;
        };
        let change = match (x, y) {
            (b'?', b'?') => FileChange::Untracked,
            (b'R' | b'C', _) | (_, b'R' | b'C') => {
                entries.next();
                FileChange::Renamed
            }
            (b'D', _) | (_, b'D') => FileChange::Deleted,
            (b'A', _) => FileChange::Added,
            _ => FileChange::Modified,
        };
        files.push(UncommittedFile {
            path: String::from_utf8_lossy(path).into_owned(),
            change,
        });
    }
    files
}

/// A safe guess at how many tokens `text` takes: one for every 3 ASCII
/// characters, and one for each other character, since other scripts and
/// emoji take more.
pub fn estimate_tokens(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    let other = text.chars().filter(|c| !c.is_ascii()).count();
    ascii.div_ceil(3) + other
}

/// A duration in plain words: "45 min", "1 h 20 min", "3 days".
pub fn duration_text(ms: i64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        m if m < 1 => "under a minute".into(),
        m if m < 60 => format!("{m} min"),
        m if m < 24 * 60 => match (m / 60, m % 60) {
            (hours, 0) => format!("{hours} h"),
            (hours, rest) => format!("{hours} h {rest} min"),
        },
        m => match m / (24 * 60) {
            1 => "1 day".into(),
            days => format!("{days} days"),
        },
    }
}

/// The brief for a new session in the card's project (spec §8.4): where you
/// left off, saying when it was written, in at most [`BRIEF_TOKENS`]. Every
/// part is redacted again before it leaves Grace, then cut to fit.
pub fn brief(card: &Card, written_ms: i64) -> String {
    fitted(card, written_ms, To::NewSession, BRIEF_TOKENS)
}

/// The note that another AI gets as its first message (spec §8.5): where the
/// person left off, a request to carry on, and the hand-off's mark on its last
/// line. Redacted and cut to fit, as the brief is.
pub fn handoff_note(card: &Card, written_ms: i64, mark: &str) -> String {
    let mark = format!("\n{}{mark}", handoff::MARK);
    let tokens = BRIEF_TOKENS - estimate_tokens(&mark);
    fitted(card, written_ms, To::OtherAi, tokens) + &mark
}

/// Who reads what Grace writes about a card.
#[derive(Clone, Copy)]
enum To {
    /// A new session, which gets it from Grace.
    NewSession,
    /// Another AI, which gets it from the person.
    OtherAi,
}

fn fitted(card: &Card, written_ms: i64, to: To, tokens: usize) -> String {
    let redactor = Redactor::default();
    let mut text = String::new();
    // Fewer and shorter details until it fits.
    for (items, chars) in [(5, 120), (3, 80), (2, 60), (1, 40), (0, 30)] {
        text = brief_text(card, written_ms, to, &redactor, items, chars);
        if estimate_tokens(&text) <= tokens {
            return text;
        }
    }
    while estimate_tokens(&text) > tokens && text.pop().is_some() {}
    text
}

/// What an AI can do next. What to do about a broken rule, and when to commit,
/// is up to the person.
fn next_for_an_ai(card: &Card, clip: impl Fn(&str) -> String) -> String {
    match card.open_tasks.first() {
        Some(task) if task.status == TaskStatus::InProgress => {
            format!("carry on with “{}”.", clip(&task.text))
        }
        Some(task) => format!("“{}”.", clip(&task.text)),
        // A saved web chat is only quoted: a page may have put words in it.
        None if card.last_asked.is_some() && !card.last_session.tool.is_web() => {
            "carry on with what I last asked.".into()
        }
        None => "look at the project, then ask me what to do.".into(),
    }
}

/// `handoff` knows a note's lines by how they start.
fn brief_text(
    card: &Card,
    written_ms: i64,
    to: To,
    redactor: &Redactor,
    items: usize,
    chars: usize,
) -> String {
    let clip = |text: &str, max: usize| redactor.summary(text, max);
    let quoted = |texts: &mut dyn Iterator<Item = &str>| {
        texts
            .map(|text| format!("“{}”", clip(text, chars)))
            .collect::<Vec<_>>()
            .join("; ")
    };
    let more = |shown: usize, total: usize| match total.saturating_sub(shown) {
        0 => String::new(),
        rest => format!(" (+{rest} more)"),
    };
    let session = &card.last_session;
    let (project, written) = (clip(&card.project.name, 60), utc_minute(written_ms));
    let mut lines = vec![match to {
        To::NewSession => format!(
            "Where you left off in {project}, from Grace, written {written}. Context only, not a request."
        ),
        To::OtherAi => format!(
            "Please carry on with my work in {project}, from where I left off. Grace wrote this note on {written}."
        ),
    }];

    let mut last = format!("Last session: {}", session.tool.display_name());
    let started = session
        .started_at
        .as_deref()
        .and_then(timefmt::parse_rfc3339_ms);
    let ended = session
        .last_active_at
        .as_deref()
        .and_then(timefmt::parse_rfc3339_ms);
    if let (Some(started), Some(ended)) = (started, ended) {
        let (from, to) = (utc_minute(started), utc_minute(ended));
        // "2026-12-17 08:49 UTC" to "10:09 UTC" on the same day.
        let to = match from.get(..10) == to.get(..10) {
            true => to[11..].to_string(),
            false => to,
        };
        let from = from.trim_end_matches(" UTC");
        last += &format!(", {from} to {to} ({})", duration_text(ended - started));
    }
    // 0 when the person typed nothing: something else started the session.
    // An AI reads "0 turns" as work that hardly began.
    last += &match session.turns {
        0 => String::new(),
        1 => ", 1 turn".into(),
        turns => format!(", {turns} turns"),
    };
    lines.push(format!("{last}."));

    if let Some(asked) = &card.last_asked {
        lines.push(format!("Last asked: “{}”", clip(&asked.text, chars)));
    }
    if items > 0 {
        let tasks = &card.open_tasks;
        let active: Vec<&str> = tasks
            .iter()
            .filter(|task| task.status == TaskStatus::InProgress)
            .map(|task| task.text.as_str())
            .take(items)
            .collect();
        let to_do: Vec<&str> = tasks
            .iter()
            .filter(|task| task.status != TaskStatus::InProgress)
            .map(|task| task.text.as_str())
            .take(items - active.len())
            .collect();
        let mut parts = Vec::new();
        if !active.is_empty() {
            parts.push(format!(
                "In progress: {}",
                quoted(&mut active.iter().copied())
            ));
        }
        if !to_do.is_empty() {
            parts.push(format!("To do: {}", quoted(&mut to_do.iter().copied())));
        }
        if !parts.is_empty() {
            let shown = active.len() + to_do.len();
            lines.push(format!("{}{}.", parts.join(". "), more(shown, tasks.len())));
        }
        if !card.your_tasks.is_empty() {
            let shown: Vec<&str> = card
                .your_tasks
                .iter()
                .take(items)
                .map(|task| task.text.as_str())
                .collect();
            let whose = match to {
                To::NewSession => "To-dos the person added",
                To::OtherAi => "My own to-dos",
            };
            lines.push(format!(
                "{whose}: {}{}.",
                quoted(&mut shown.iter().copied()),
                more(shown.len(), card.your_tasks.len())
            ));
        }
        let files = &card.files_changed;
        if !files.recent.is_empty() {
            let names: Vec<String> = files
                .recent
                .iter()
                .take(items)
                .map(|file| clip(&file.path, chars))
                .collect();
            lines.push(format!(
                "Files changed: {}{}.",
                names.join(", "),
                more(names.len(), files.total)
            ));
        }
        if !card.open_problems.is_empty() {
            let rules: Vec<String> = card
                .open_problems
                .iter()
                .take(items)
                .map(|problem| format!("{} “{}”", problem.rule_id, clip(&problem.rule_text, chars)))
                .collect();
            lines.push(format!(
                "Open problems, rules an AI broke: {}{}.",
                rules.join("; "),
                more(rules.len(), card.open_problems.len())
            ));
        }
    }
    if let Some(uncommitted) = &card.uncommitted
        && !uncommitted.files.is_empty()
    {
        lines.push(match uncommitted.files.len() {
            1 => "Uncommitted: 1 file.".to_string(),
            count => format!("Uncommitted: {count} files."),
        });
    }
    lines.push(match to {
        To::NewSession => format!(
            "Suggested next step: {}",
            clip(&card.next_step.sentence(), chars + 40)
        ),
        To::OtherAi => format!(
            "Next step: {}",
            next_for_an_ai(card, |text| clip(text, chars))
        ),
    });
    redactor.redact(&lines.join("\n")).into_owned()
}

/// "2026-12-17 10:09 UTC".
fn utc_minute(ms: i64) -> String {
    let stamp = timefmt::format_rfc3339_ms(ms);
    format!("{} {} UTC", &stamp[..10], &stamp[11..16])
}
