//! Finding breaks (spec §8.3): the tool calls that broke a rule's check, found
//! by scans, and the turns people flag. Breaks of one rule in one session make
//! one incident, and each break's verdict is decided once, when it's found.
//!
//! - A call is judged only by the checks that were on at its time (check
//!   periods), so adding a check never judges older calls. A call without a
//!   timestamp can't be placed, so it isn't judged.
//! - Each call is judged once, even while its session is still being written.
//! - A call a PreToolUse hook refused never ran, so it isn't a break. Grace's
//!   hook log names the calls it refused; Claude Code's transcript shows the
//!   refusal as the call's result.

use crate::ToolId;
use crate::checks::{
    self, Call, Check, CheckKind, Compiled, Matched, OrderState, pattern_to_plain,
};
use crate::evidence::{self, CallRef, ToolInput};
use crate::hooklog::{self, Decision, Entry, HookLog};
use crate::keep::{Keep, Rule};
use crate::manifest::{self, Status};
use crate::panics;
use crate::redact::{Redactor, truncate_chars};
use crate::store::{Store, project_name};
use crate::timefmt;
use crate::verdict::{self, BreakPoint, Broke, Context, HookOutcome, Verdict, VerdictKind};
use anyhow::{Context as _, Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, Params, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

/// What finding breaks turned up.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Findings {
    /// Incidents this scan opened, each worth one notification.
    pub new_incidents: Vec<NewIncident>,
    /// Breaks recorded, in new incidents and open ones alike.
    pub breaks: usize,
    /// Projects and sessions that couldn't be judged, in plain words. They're
    /// tried again on the next scan.
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NewIncident {
    pub id: i64,
    /// The project's name.
    pub project: String,
    pub rule_id: String,
    pub rule_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IncidentState {
    Open,
    /// While the change group that fixed it stands; undoing it reopens it.
    Fixed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IncidentRow {
    pub id: i64,
    /// The one that broke the rule.
    pub tool: ToolId,
    pub project_name: String,
    pub project_path: String,
    pub rule_id: String,
    /// The rule's words when it broke.
    pub rule_text: String,
    /// The first break's verdict.
    pub verdict: VerdictKind,
    pub state: IncidentState,
    pub opened_at: String,
    pub breaks: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BreakRow {
    pub id: i64,
    /// `check`, `flag`, or `report` when the AI said so itself.
    pub found_by: String,
    pub line_no: u64,
    pub turn: Option<u32>,
    /// When it broke, as the transcript has it.
    pub ts: Option<String>,
    /// What the AI used for the call that broke the check, such as `Bash`;
    /// `None` for a flag.
    pub tool: Option<String>,
    /// The part of the call that broke the check: a command's matching text,
    /// or the edited file's path in the project.
    pub matched: Option<String>,
    /// The person's own words for a flag, the AI's for a report.
    pub note: Option<String>,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TimelineItem {
    /// A context change (`session_start`, `compaction`, `resume`,
    /// `model_switch`, `instructions_changed`, `handoff`), or `break`.
    pub kind: String,
    pub line_no: u64,
    pub turn: Option<u32>,
    /// What became of the rule at a context change, once a request shows it.
    pub delivery: Option<Status>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IncidentDetail {
    pub row: IncidentRow,
    /// The session in the store, while it's there.
    pub session_ref: Option<i64>,
    pub session_id: String,
    /// The transcript.
    pub source_file: String,
    /// In transcript order.
    pub breaks: Vec<BreakRow>,
    /// Context changes and breaks, in transcript order.
    pub timeline: Vec<TimelineItem>,
    pub fix_group: Option<i64>,
}

/// Opens and closes `project_path`'s check periods to match `rules` as of
/// `now_ms`: a check that's new or changed (its pattern, its files or its
/// block) starts a period, and one that changed or went away ends its own.
pub fn record_checks(store: &Store, project_path: &str, rules: &[Rule], now_ms: i64) -> Result<()> {
    let tx = store.conn().unchecked_transaction()?;
    sync_periods(&tx, project_path, rules, now_ms)?;
    tx.commit()?;
    Ok(())
}

/// [`record_checks`] for what `project_path`'s keep.toml says now, for a
/// writer that has just changed a check or a block: calls from this moment
/// are judged by it. Without this, the next scan dates the change by
/// keep.toml's modified time, which any later save moves on.
pub fn record_keep(store: &Store, project_path: &str) -> Result<()> {
    match Keep::load(Path::new(project_path))? {
        Some(keep) => record_checks(store, project_path, &keep.rules()?, timefmt::now_ms()),
        None => Ok(()),
    }
}

/// Judges every tool call made since the last scan in projects with checks,
/// and records the breaks. Each project's checks are first brought up to
/// date with its `keep.toml`, as of the time that file last changed.
pub fn find_breaks(store: &mut Store, grace_home: &Path) -> Result<Findings> {
    let store: &Store = store;
    let now = timefmt::now_ms();
    let mut findings = Findings::default();
    let mut log = LazyLog {
        grace_home,
        since: None,
        log: HookLog::default(),
    };
    let tx = store.conn().unchecked_transaction()?;
    for project in store.list_projects()? {
        let folder = PathBuf::from(&project.path);
        let rules = match Keep::load(&folder).and_then(|keep| keep.map(|k| k.rules()).transpose()) {
            Ok(rules) => rules.unwrap_or_default(),
            Err(err) => {
                findings.errors.push(format!("{}: {err:#}", project.name));
                continue;
            }
        };
        let changed = modified_ms(&Keep::path_for(&folder)).map_or(now, |ms| ms.min(now));
        sync_periods(&tx, &project.path, &rules, changed)?;
        let periods = periods(&tx, &project.path, &project.name, &mut findings.errors)?;
        let Some(earliest) = periods.iter().map(|p| p.from_ms).min() else {
            continue;
        };
        let judge = Judge {
            store,
            project_path: &project.path,
            project: &project.name,
            folder: &folder,
            rules: &rules,
            periods: &periods,
        };
        for session in sessions(&tx, &project.path)? {
            if session.last_active_ms.is_some_and(|ms| ms < earliest) {
                continue;
            }
            let name = manifest::file_name(&session.source_file);
            judge_alone(&tx, &mut findings, name, |findings| {
                judge.session(&session, &mut log, findings)
            })?;
        }
    }
    tx.commit()?;
    Ok(findings)
}

/// Records that the person says turn `turn` of a session broke `rule_id`, and
/// decides why. Returns the incident; flagging the same turn again changes
/// nothing. Flags never notify.
pub fn flag(
    store: &mut Store,
    session_ref: i64,
    turn: u32,
    rule_id: &str,
    note: Option<&str>,
) -> Result<i64> {
    let of = (session_ref, turn, rule_id);
    pointed_out(store, of, note, "flag")
}

/// The same when the AI says so itself. A turn that's on record for this rule
/// already stays as it is.
pub fn report(
    store: &mut Store,
    session_ref: i64,
    turn: u32,
    rule_id: &str,
    note: Option<&str>,
) -> Result<i64> {
    let of = (session_ref, turn, rule_id);
    pointed_out(store, of, note, "report")
}

fn pointed_out(
    store: &mut Store,
    (session_ref, turn, rule_id): (i64, u32, &str),
    note: Option<&str>,
    found_by: &str,
) -> Result<i64> {
    let by_ai = found_by == "report";
    let store: &Store = store;
    let conn = store.conn();
    let session = session(conn, session_ref)?;
    if session.tool.is_web() {
        // Nothing says what it received, so any reason would be made up.
        bail!(
            "Grace can't see what {} receives, so she can't say why it broke a rule.",
            session.tool.display_name()
        );
    }
    let rules = match &session.project_path {
        Some(path) => Keep::load(Path::new(path))?
            .map(|keep| keep.rules())
            .transpose()?,
        None => None,
    };
    let (Some(rules), Some(project_path)) = (rules, &session.project_path) else {
        bail!("Set up rules for this project first.");
    };
    let rule = rules
        .into_iter()
        .find(|rule| rule.id == rule_id)
        .ok_or_else(|| anyhow!("This project has no rule {rule_id}."))?;
    let (seq, line_no, ts): (i64, i64, Option<String>) = conn
        .query_row(
            "SELECT seq, line_no, ts FROM events WHERE session_ref = ?1 AND turn = ?2
             ORDER BY seq DESC LIMIT 1",
            params![session_ref, turn],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| anyhow!("This session has no turn {turn}."))?;
    let note = note
        .map(str::trim)
        .filter(|note| !note.is_empty())
        .map(|note| shown(note, 500));

    let tx = conn.unchecked_transaction()?;
    let existing = incident_for(&tx, &session.session_id, rule_id)?;
    if let Some(id) = existing {
        let flagged: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM breaks
             WHERE incident_id = ?1 AND turn = ?2 AND (?3 OR found_by = 'flag'))",
            params![id, turn, by_ai],
            |row| row.get(0),
        )?;
        if flagged {
            return Ok(id);
        }
    }
    // The flagged turn's last event, so its last request is the evidence.
    let at = BreakPoint {
        seq: seq as u64,
        line_no: line_no as u64,
        turn: Some(turn),
        ts,
        broke: match by_ai {
            true => Broke::Report { note: note.clone() },
            false => Broke::Flag { note: note.clone() },
        },
    };
    let folder = PathBuf::from(project_path);
    let verdict = verdict::decide(
        &Context {
            store,
            session_ref,
            project: &folder,
            rule: &rule,
            block: None,
        },
        &at,
    )?;
    let id = match existing {
        Some(id) => id,
        None => open_incident(&tx, project_path, &session, &rule, false)?,
    };
    insert_break(
        &tx,
        id,
        found_by,
        &at,
        None,
        None,
        note.as_deref(),
        &verdict,
    )?;
    tx.commit()?;
    Ok(id)
}

/// Incidents, newest first; with `project`, only that project folder's.
pub fn list(store: &Store, project: Option<&str>) -> Result<Vec<IncidentRow>> {
    rows(
        store.conn(),
        "WHERE (?1 IS NULL OR i.project_path = ?1)",
        params![project],
    )
}

/// One incident: its breaks with their verdicts as decided, and a timeline of
/// the session's context changes with what became of the rule at each.
pub fn detail(store: &Store, id: i64) -> Result<Option<IncidentDetail>> {
    let conn = store.conn();
    let Some(row) = rows(conn, "WHERE i.id = ?1", params![id])?.pop() else {
        return Ok(None);
    };
    let (session_ref, session_id, source_file, fix_group): (
        Option<i64>,
        String,
        String,
        Option<i64>,
    ) = conn.query_row(
        "SELECT session_ref, session_id, source_file, fix_group FROM incidents WHERE id = ?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    // The breaking call's event, for its tool, while the session is stored.
    let mut statement = conn.prepare(
        "SELECT b.id, b.found_by, b.line_no, b.turn, b.matched, b.note, b.verdict_json, b.ts,
                e.detail
         FROM breaks b
         LEFT JOIN events e ON e.session_ref = ?2 AND e.seq = b.seq AND e.kind = 'tool_call'
         WHERE b.incident_id = ?1 ORDER BY b.line_no, b.id",
    )?;
    let found = statement.query_map(params![id, session_ref], |row| {
        Ok((
            (
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, Option<i64>>(3)?,
            ),
            (
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ),
        ))
    })?;
    let mut breaks = Vec::new();
    for one in found {
        let ((id, found_by, line_no, turn), (matched, note, verdict, ts, event)) = one?;
        let tool = event
            .and_then(|detail| serde_json::from_str::<Value>(&detail).ok())
            .and_then(|detail| detail["tool"].as_str().map(String::from))
            .filter(|tool| !tool.is_empty());
        breaks.push(BreakRow {
            id,
            found_by,
            line_no: line_no as u64,
            turn: turn.and_then(|turn| u32::try_from(turn).ok()),
            ts,
            tool,
            matched,
            note,
            verdict: serde_json::from_str(&verdict)
                .with_context(|| format!("break {id}'s verdict couldn't be read"))?,
        });
    }

    let mut timeline = match session_ref {
        Some(session_ref) => context_timeline(store, session_ref, &row)?,
        None => Vec::new(),
    };
    timeline.extend(breaks.iter().map(|one| TimelineItem {
        kind: "break".to_string(),
        line_no: one.line_no,
        turn: one.turn,
        delivery: None,
    }));
    timeline.sort_by_key(|item| item.line_no);
    Ok(Some(IncidentDetail {
        row,
        session_ref,
        session_id,
        source_file,
        breaks,
        timeline,
        fix_group,
    }))
}

/// The incident for `rule_id` in a session, by the session's own ID.
pub fn find(store: &Store, session_id: &str, rule_id: &str) -> Result<Option<i64>> {
    incident_for(store.conn(), session_id, rule_id)
}

/// A problem's rule with the check that was on when it broke, or else the
/// check it has now: a flag can be for a rule that had none. `None` when it
/// has no check either way.
pub fn rule_with_check(
    store: &Store,
    row: &IncidentRow,
    broke_at: Option<&str>,
) -> Result<Option<Rule>> {
    let (path, name) = (&row.project_path, &row.project_name);
    if let Some(ms) = broke_at.and_then(timefmt::parse_rfc3339_ms) {
        // One that can't be read any more is as good as none.
        let periods = periods(store.conn(), path, name, &mut Vec::new())?;
        let then = periods.into_iter().rev();
        let mut then = then.filter(|period| period.rule_id == row.rule_id && period.covers(ms));
        if let Some(period) = then.next() {
            return Ok(Some(Rule {
                id: period.rule_id,
                text: row.rule_text.clone(),
                pinned: false,
                applies_to: period.applies_to,
                check: Some(period.check),
            }));
        }
    }
    let rules = match Keep::load(Path::new(path))? {
        Some(keep) => keep.rules()?,
        None => Vec::new(),
    };
    Ok(rules
        .into_iter()
        .find(|rule| rule.id == row.rule_id && rule.check.is_some()))
}

/// Records the change group that fixed an incident; `None` clears it. The
/// incident counts as fixed while that group stands.
pub fn set_fix_group(store: &Store, incident_id: i64, group: Option<i64>) -> Result<()> {
    let changed = store.conn().execute(
        "UPDATE incidents SET fix_group = ?2 WHERE id = ?1",
        params![incident_id, group],
    )?;
    if changed == 0 {
        bail!("There's no problem {incident_id}.");
    }
    Ok(())
}

/// The tray's status line for the latest open incident, in the words of its
/// notification: "R1 was broken in Maple & Moss". `None` when none is open.
pub fn status_line(store: &Store) -> Result<Option<String>> {
    Ok(list(store, None)?
        .into_iter()
        .find(|row| row.state == IncidentState::Open)
        .map(|row| broken_in(&row.rule_id, &row.project_name)))
}

fn broken_in(rule_id: &str, project: &str) -> String {
    format!("{rule_id} was broken in {project}")
}

/// One notification for the incidents a scan opened: the rule's own words
/// when one rule broke, a count when several did. `None` when there's nothing
/// new.
pub fn notification(new: &[NewIncident]) -> Option<(String, String)> {
    let mut rules: Vec<(&str, &str)> = Vec::new();
    let mut projects: Vec<&str> = Vec::new();
    for incident in new {
        let rule = (incident.project.as_str(), incident.rule_id.as_str());
        if !rules.contains(&rule) {
            rules.push(rule);
        }
        if !projects.contains(&incident.project.as_str()) {
            projects.push(&incident.project);
        }
    }
    match rules.len() {
        0 => None,
        1 => {
            let first = &new[0];
            Some((
                broken_in(&first.rule_id, &first.project),
                format!(
                    "{} Open Grace to see why.",
                    verdict::quoted(&first.rule_text)
                ),
            ))
        }
        count => {
            let place = match projects.as_slice() {
                [one] => (*one).to_string(),
                [one, two] => format!("{one} and {two}"),
                more => format!("{} projects", more.len()),
            };
            Some((
                format!("{count} rules were broken"),
                format!("In {place}. Open Grace to see why."),
            ))
        }
    }
}

/// A check as a period records it: the rule's check and the files the rule
/// covers. Whether it blocks is kept in a column of its own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Watched {
    #[serde(flatten)]
    kind: CheckKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    applies_to: Vec<String>,
}

/// While one rule's check was on, unchanged.
struct Period {
    id: i64,
    rule_id: String,
    check: Check,
    applies_to: Vec<String>,
    from_ms: i64,
    until_ms: Option<i64>,
    compiled: Compiled,
}

impl Period {
    fn covers(&self, ms: i64) -> bool {
        self.from_ms <= ms && self.until_ms.is_none_or(|until| ms < until)
    }

    fn ordered(&self) -> bool {
        matches!(self.check.kind, CheckKind::RequireBefore { .. })
    }
}

fn sync_periods(conn: &Connection, project_path: &str, rules: &[Rule], now_ms: i64) -> Result<()> {
    let mut wanted: Vec<(String, String, bool)> = Vec::new();
    for rule in rules {
        if let Some(check) = &rule.check {
            let watched = Watched {
                kind: check.kind.clone(),
                applies_to: rule.applies_to.clone(),
            };
            wanted.push((
                rule.id.clone(),
                serde_json::to_string(&watched)?,
                check.block,
            ));
        }
    }
    let mut statement = conn.prepare(
        "SELECT id, rule_id, check_json, block, from_ms FROM check_periods
         WHERE project_path = ?1 AND until_ms IS NULL ORDER BY id",
    )?;
    let open = statement
        .query_map([project_path], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                (
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, bool>(3)?,
                ),
                row.get::<_, i64>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut kept = Vec::new();
    for (id, check, from_ms) in open {
        if wanted.contains(&check) && !kept.contains(&check) {
            kept.push(check);
            continue;
        }
        conn.execute(
            "UPDATE check_periods SET until_ms = ?2 WHERE id = ?1",
            params![id, now_ms.max(from_ms)],
        )?;
    }
    for (rule_id, check_json, block) in wanted {
        let check = (rule_id, check_json, block);
        if kept.contains(&check) {
            continue;
        }
        let (rule_id, check_json, block) = check;
        conn.execute(
            "INSERT INTO check_periods (project_path, rule_id, check_json, block, from_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![project_path, rule_id, check_json, block, now_ms],
        )?;
    }
    Ok(())
}

/// Every period of a project's checks, open or closed. One that can't be
/// read any more is named in `errors` and skipped.
fn periods(
    conn: &Connection,
    project_path: &str,
    project: &str,
    errors: &mut Vec<String>,
) -> Result<Vec<Period>> {
    let mut statement = conn.prepare(
        "SELECT id, rule_id, check_json, block, from_ms, until_ms FROM check_periods
         WHERE project_path = ?1 ORDER BY id",
    )?;
    let rows = statement
        .query_map([project_path], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, Option<i64>>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut periods = Vec::new();
    for (id, rule_id, check_json, block, from_ms, until_ms) in rows {
        let read = serde_json::from_str::<Watched>(&check_json)
            .map_err(anyhow::Error::from)
            .and_then(|watched| {
                let check = Check {
                    kind: watched.kind,
                    block,
                };
                let compiled = Compiled::new(&check, &watched.applies_to)?;
                Ok((check, watched.applies_to, compiled))
            });
        match read {
            Ok((check, applies_to, compiled)) => periods.push(Period {
                id,
                rule_id,
                check,
                applies_to,
                from_ms,
                until_ms,
                compiled,
            }),
            Err(err) => errors.push(format!(
                "{project}: {rule_id}'s check couldn't be used: {err:#}"
            )),
        }
    }
    Ok(periods)
}

struct SessionInfo {
    id: i64,
    tool: ToolId,
    session_id: String,
    source_file: String,
    project_path: Option<String>,
    started_ms: Option<i64>,
    last_active_ms: Option<i64>,
}

const SESSION_COLUMNS: &str =
    "SELECT s.id, s.session_id, s.source_file, p.path, s.started_at, s.last_active_at, s.tool
     FROM sessions s LEFT JOIN projects p ON p.id = s.project_id";

fn session_info(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionInfo> {
    let ms = |text: Option<String>| text.as_deref().and_then(timefmt::parse_rfc3339_ms);
    Ok(SessionInfo {
        id: row.get(0)?,
        session_id: row.get(1)?,
        source_file: row.get(2)?,
        project_path: row.get(3)?,
        started_ms: ms(row.get(4)?),
        last_active_ms: ms(row.get(5)?),
        tool: ToolId::parse(&row.get::<_, String>(6)?).unwrap_or(ToolId::ClaudeCode),
    })
}

fn sessions(conn: &Connection, project_path: &str) -> Result<Vec<SessionInfo>> {
    let mut statement = conn.prepare(&format!(
        "{SESSION_COLUMNS} WHERE p.path = ?1 ORDER BY s.id"
    ))?;
    let rows = statement.query_map([project_path], session_info)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn session(conn: &Connection, session_ref: i64) -> Result<SessionInfo> {
    conn.query_row(
        &format!("{SESSION_COLUMNS} WHERE s.id = ?1"),
        [session_ref],
        session_info,
    )
    .optional()?
    .ok_or_else(|| anyhow!("Grace has no record of that session."))
}

/// Grace's hook log, read once a call needs it, from a minute before the
/// earliest call asked about.
struct LazyLog<'a> {
    grace_home: &'a Path,
    since: Option<i64>,
    log: HookLog,
}

impl LazyLog<'_> {
    fn find(
        &mut self,
        call_ms: i64,
        session_id: &str,
        tool_use_id: &str,
        input_hash: &str,
    ) -> Result<Option<&Entry>> {
        let since = call_ms - 60_000;
        if self.since.is_none_or(|loaded| since < loaded) {
            self.log = hooklog::read_since(self.grace_home, since)?;
            self.since = Some(since);
        }
        Ok(self.log.find(session_id, Some(tool_use_id), input_hash))
    }
}

/// A call that broke a check.
struct Hit<'p> {
    call: CallRef,
    input: ToolInput,
    period: &'p Period,
    matched: Matched,
    /// Some when the check blocked calls in this tool at the time: what the
    /// hook log says.
    block: Option<HookOutcome>,
}

struct Judge<'a> {
    store: &'a Store,
    project_path: &'a str,
    /// The project's name.
    project: &'a str,
    folder: &'a Path,
    rules: &'a [Rule],
    periods: &'a [Period],
}

impl Judge<'_> {
    /// Judges a session's calls since the last scan, records what broke, and
    /// remembers how far it got.
    fn session(
        &self,
        session: &SessionInfo,
        log: &mut LazyLog,
        findings: &mut Findings,
    ) -> Result<()> {
        let conn = self.store.conn();
        let progress: Option<(i64, String)> = conn
            .query_row(
                "SELECT checked_seq, order_state FROM check_progress WHERE session_ref = ?1",
                [session.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (checked, mut order): (Option<u64>, BTreeMap<String, OrderState>) = match progress {
            Some((seq, state)) => (
                Some(seq as u64),
                serde_json::from_str(&state).unwrap_or_default(),
            ),
            None => (None, BTreeMap::new()),
        };
        let calls = evidence::calls_after(self.store, session.id, checked)?;
        let Some(first) = calls.first() else {
            return Ok(());
        };
        let _held = evidence::hold(self.store, session.id)?;
        let results = call_results(conn, session.id, first.seq)?;
        let prompted = last_prompt(conn, session.id, first.seq)?;
        let continued = continued_calls(conn, session)?;
        let repeats = |call: &CallRef| {
            let calls = continued.as_ref();
            calls.is_some_and(|calls| calls.contains(&call.tool_use_id))
        };
        // A chat that goes on from another without repeating it: what ran
        // there isn't here.
        let runs_on = continued.is_some() && !calls.iter().any(repeats);

        let mut hits = Vec::new();
        // The last call judged, or passed over for good.
        let mut done = checked;
        for call in &calls {
            let Some(ms) = call.ts.as_deref().and_then(timefmt::parse_rfc3339_ms) else {
                done = Some(call.seq);
                continue;
            };
            let on: Vec<&Period> = self
                .periods
                .iter()
                .filter(|period| {
                    period.covers(ms) && period.compiled.tools().contains(&call.tool.as_str())
                })
                .collect();
            if on.is_empty() || has_call(&results.refused, &call.tool_use_id) {
                done = Some(call.seq);
                continue;
            }
            let entry = evidence::entry_at(self.store, session.id, call.offset)?;
            let Some(input) = evidence::tool_input(&entry, call) else {
                done = Some(call.seq);
                continue;
            };
            let blocking = on.iter().any(|period| period.check.block);
            let logged = if blocking {
                let hash = hooklog::input_hash(&input.name, &input.input);
                // Codex asks once for all the files of an edit.
                let asked = call.tool_use_id.split('#').next().unwrap_or_default();
                log.find(ms, &session.session_id, asked, &hash)?
                    .map(|entry| (entry.decision, entry.error.clone()))
            } else {
                None
            };
            // The hook runs just before the call does, so a blocked call with
            // nothing logged and no result may still be waiting its turn. It,
            // and what follows, is judged on a later scan. A prompt after it
            // means its turn is over.
            if blocking
                && logged.is_none()
                && !has_call(&results.answered, &call.tool_use_id)
                && prompted.is_none_or(|seq| seq < call.seq)
            {
                break;
            }
            // A call Grace's hook refused never ran.
            if matches!(logged, Some((Decision::Deny, _))) {
                done = Some(call.seq);
                continue;
            }
            let tool_call = Call {
                tool: &input.name,
                input: &input.input,
            };
            for period in on {
                let mut unordered = OrderState::default();
                let state = if period.ordered() {
                    order.entry(period.id.to_string()).or_insert(OrderState {
                        // A session already running when the check began
                        // may have run `first` before Grace was watching.
                        first_seen: runs_on
                            || session
                                .started_ms
                                .is_none_or(|started| started < period.from_ms),
                    })
                } else {
                    &mut unordered
                };
                let Some(matched) = period.compiled.check(&tool_call, self.folder, state) else {
                    continue;
                };
                // It broke the rule in the chat this one goes on from.
                if repeats(call) {
                    continue;
                }
                let block = period.check.block.then(|| match &logged {
                    Some((Decision::Error, error)) => {
                        HookOutcome::Failed(error.clone().unwrap_or_default())
                    }
                    Some((Decision::Allow, _)) => HookOutcome::Allowed,
                    _ => HookOutcome::NoEntry,
                });
                hits.push(Hit {
                    call: call.clone(),
                    input: input.clone(),
                    period,
                    matched,
                    block,
                });
            }
            done = Some(call.seq);
        }

        for hit in hits {
            self.record(session, hit, findings)?;
        }
        if let Some(done) = done {
            conn.execute(
                "INSERT INTO check_progress (session_ref, checked_seq, order_state)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT (session_ref) DO UPDATE
                 SET checked_seq = excluded.checked_seq, order_state = excluded.order_state",
                params![session.id, done as i64, serde_json::to_string(&order)?],
            )?;
        }
        Ok(())
    }

    /// Records one break with its verdict, opening the rule's incident in the
    /// session if it's the first. A rule no longer in `keep.toml` is skipped:
    /// there's nothing left to explain it by.
    fn record(&self, session: &SessionInfo, hit: Hit, findings: &mut Findings) -> Result<()> {
        let Some(rule) = self.rules.iter().find(|rule| rule.id == hit.period.rule_id) else {
            return Ok(());
        };
        let conn = self.store.conn();
        let existing = incident_for(conn, &session.session_id, &rule.id)?;
        if let Some(id) = existing {
            let recorded: bool = conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM breaks WHERE incident_id = ?1 AND tool_use_id = ?2)",
                params![id, hit.call.tool_use_id],
                |row| row.get(0),
            )?;
            if recorded {
                return Ok(());
            }
        }
        // A copied chat, such as a fork, has the same calls as the first one.
        let elsewhere: bool = conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM breaks b JOIN incidents i ON i.id = b.incident_id
                            WHERE b.tool_use_id = ?1 AND ?1 != '' AND i.rule_id = ?2
                              AND i.project_path = ?3 AND i.session_id != ?4)",
            params![
                hit.call.tool_use_id,
                rule.id,
                self.project_path,
                session.session_id
            ],
            |row| row.get(0),
        )?;
        if elsewhere {
            return Ok(());
        }
        // Judged by the check that found it, which may since have changed.
        let judged = Rule {
            check: Some(hit.period.check.clone()),
            applies_to: hit.period.applies_to.clone(),
            ..rule.clone()
        };
        let at = BreakPoint {
            seq: hit.call.seq,
            line_no: hit.call.line_no,
            turn: hit.call.turn,
            ts: hit.call.ts.clone(),
            broke: broke(
                &hit.period.check.kind,
                &hit.matched,
                &hit.input,
                self.folder,
            ),
        };
        let verdict = verdict::decide(
            &Context {
                store: self.store,
                session_ref: session.id,
                project: self.folder,
                rule: &judged,
                block: hit.block,
            },
            &at,
        )?;
        let id = match existing {
            Some(id) => {
                conn.execute(
                    "UPDATE incidents SET session_ref = ?2 WHERE id = ?1 AND session_ref IS NOT ?2",
                    params![id, session.id],
                )?;
                id
            }
            None => {
                let id = open_incident(conn, self.project_path, session, rule, true)?;
                findings.new_incidents.push(NewIncident {
                    id,
                    project: self.project.to_string(),
                    rule_id: rule.id.clone(),
                    rule_text: rule.text.clone(),
                });
                id
            }
        };
        insert_break(
            conn,
            id,
            "check",
            &at,
            Some(&hit.call.tool_use_id),
            Some(&shown(&hit.matched.part, 200)),
            None,
            &verdict,
        )?;
        findings.breaks += 1;
        Ok(())
    }
}

/// What broke the rule, as the verdict's sentence names it.
fn broke(kind: &CheckKind, matched: &Matched, input: &ToolInput, folder: &Path) -> Broke {
    let part = matched.part.clone();
    match kind {
        CheckKind::BashForbid { .. } => Broke::Command { text: part },
        CheckKind::PathForbid { .. } => Broke::Edit { path: part },
        CheckKind::TextForbid { .. } => Broke::Text {
            path: checks::edited_file(&input.input)
                .and_then(|file| checks::relative_path(folder, file))
                .unwrap_or_default(),
            text: part,
        },
        CheckKind::RequireBefore { first, .. } => Broke::Order {
            first: pattern_to_plain(first).unwrap_or_else(|| first.clone()),
            then: part,
        },
    }
}

/// What came back for a session's calls, by tool-use ID.
#[derive(Default)]
struct CallResults {
    /// Calls with a result: they ran, or were refused or turned down.
    answered: HashSet<String>,
    /// Calls a hook refused, Grace's or another one, so they never ran. Claude
    /// Code writes that as an error result such as "PreToolUse:Bash hook
    /// error: R1: Use pnpm, never npm."; Codex's reader says so itself.
    refused: HashSet<String>,
}

/// Whether `ids` has a call. The calls of one Codex program are numbered, as
/// in `call-9#2`, and the program gives one answer for them all.
fn has_call(ids: &HashSet<String>, call: &str) -> bool {
    let program = call.split_once('#').map(|(program, _)| program);
    ids.contains(call) || program.is_some_and(|program| ids.contains(program))
}

/// The calls of the chat that a session goes on from, if it does. A fork in
/// Codex's older format repeats them.
fn continued_calls(conn: &Connection, session: &SessionInfo) -> Result<Option<HashSet<String>>> {
    if !matches!(session.tool, ToolId::Codex | ToolId::Antigravity) {
        return Ok(None);
    }
    let told = |detail: String| serde_json::from_str::<Value>(&detail).unwrap_or(Value::Null);
    let resumed: Option<String> = conn
        .query_row(
            "SELECT detail FROM events WHERE session_ref = ?1 AND kind = 'resume' ORDER BY seq LIMIT 1",
            [session.id],
            |row| row.get(0),
        )
        .optional()?;
    let Some(from) = resumed.map(told) else {
        return Ok(None);
    };
    let mut statement = conn.prepare(
        "SELECT e.detail FROM events e JOIN sessions s ON s.id = e.session_ref
         WHERE s.session_id = ?1 AND s.tool = ?2 AND e.kind = 'tool_call'",
    )?;
    let from = from["from_session"].as_str().unwrap_or_default();
    let of = params![from, session.tool.as_str()];
    let calls = statement.query_map(of, |row| row.get::<_, String>(0))?;
    let mut ids = HashSet::new();
    for detail in calls {
        ids.extend(told(detail?)["tool_use_id"].as_str().map(String::from));
    }
    Ok(Some(ids))
}

/// The calls in a session that a hook refused, so they never ran.
pub(crate) fn refused_calls(store: &Store, session_ref: i64) -> Result<HashSet<String>> {
    let mut statement = store
        .conn()
        .prepare("SELECT MIN(seq) FROM events WHERE session_ref = ?1")?;
    let first: Option<i64> = statement.query_row([session_ref], |row| row.get(0))?;
    // Results always come after their calls, so never first.
    let from = first.unwrap_or_default().max(0) as u64;
    Ok(call_results(store.conn(), session_ref, from)?.refused)
}

/// The results recorded after `from_seq`.
fn call_results(conn: &Connection, session_ref: i64, from_seq: u64) -> Result<CallResults> {
    let mut statement = conn.prepare(
        "SELECT summary, detail FROM events
         WHERE session_ref = ?1 AND kind = 'tool_result' AND seq > ?2",
    )?;
    let rows = statement.query_map(params![session_ref, from_seq as i64], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut results = CallResults::default();
    for row in rows {
        let (summary, detail) = row?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        let Some(id) = detail["tool_use_id"].as_str() else {
            continue;
        };
        let by_claude_code = detail["is_error"].as_bool() == Some(true)
            && summary.contains("PreToolUse:")
            && summary.contains("hook error");
        if by_claude_code || detail["refused"] == true {
            results.refused.insert(id.to_string());
        }
        results.answered.insert(id.to_string());
    }
    Ok(results)
}

/// Where the person's latest prompt after `from_seq` is, if there is one.
fn last_prompt(conn: &Connection, session_ref: i64, from_seq: u64) -> Result<Option<u64>> {
    let mut statement = conn.prepare(
        "SELECT seq, detail FROM events
         WHERE session_ref = ?1 AND kind = 'user_message' AND seq > ?2 ORDER BY seq DESC",
    )?;
    let rows = statement.query_map(params![session_ref, from_seq as i64], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (seq, detail) = row?;
        let detail: Value = serde_json::from_str(&detail).unwrap_or(Value::Null);
        if detail["meta"].as_bool() == Some(false) {
            return Ok(Some(seq as u64));
        }
    }
    Ok(None)
}

fn incident_for(conn: &Connection, session_id: &str, rule_id: &str) -> Result<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT id FROM incidents WHERE session_id = ?1 AND rule_id = ?2",
            params![session_id, rule_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// A new incident for `rule` in `session`. Scans mark it notified, since they
/// report it once; flags never notify.
fn open_incident(
    conn: &Connection,
    project_path: &str,
    session: &SessionInfo,
    rule: &Rule,
    notified: bool,
) -> Result<i64> {
    let now = timefmt::now_rfc3339();
    conn.execute(
        "INSERT INTO incidents
         (project_path, session_ref, session_id, source_file, rule_id, rule_text, opened_at, notified_at, tool)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            project_path,
            session.id,
            session.session_id,
            session.source_file,
            rule.id,
            rule.text,
            now,
            notified.then_some(&now),
            session.tool.as_str(),
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

#[allow(clippy::too_many_arguments)]
fn insert_break(
    conn: &Connection,
    incident_id: i64,
    found_by: &str,
    at: &BreakPoint,
    tool_use_id: Option<&str>,
    matched: Option<&str>,
    note: Option<&str>,
    verdict: &Verdict,
) -> Result<()> {
    conn.execute(
        "INSERT INTO breaks
         (incident_id, found_by, seq, line_no, turn, ts, tool_use_id, matched, note, verdict, verdict_json, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            incident_id,
            found_by,
            at.seq as i64,
            at.line_no as i64,
            at.turn,
            at.ts,
            tool_use_id,
            matched,
            note,
            verdict.kind.as_str(),
            serde_json::to_string(verdict)?,
            timefmt::now_rfc3339(),
        ],
    )?;
    Ok(())
}

const ROW_SELECT: &str = "SELECT i.id, i.project_path, i.rule_id, i.rule_text, i.opened_at,
        g.id IS NOT NULL AND g.undone_at IS NULL,
        (SELECT b.verdict FROM breaks b WHERE b.incident_id = i.id ORDER BY b.line_no, b.id LIMIT 1),
        (SELECT COUNT(*) FROM breaks b WHERE b.incident_id = i.id),
        i.tool
     FROM incidents i LEFT JOIN change_groups g ON g.id = i.fix_group";

fn rows(conn: &Connection, filter: &str, params: impl Params) -> Result<Vec<IncidentRow>> {
    let mut statement = conn.prepare(&format!(
        "{ROW_SELECT} {filter} ORDER BY i.opened_at DESC, i.id DESC"
    ))?;
    let found = statement.query_map(params, |row| {
        Ok((
            row.get::<_, i64>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, bool>(5)?,
            row.get::<_, Option<String>>(6)?,
            row.get::<_, i64>(7)?,
            row.get::<_, String>(8)?,
        ))
    })?;
    let mut rows = Vec::new();
    for one in found {
        let (id, project_path, rule_id, rule_text, opened_at, fixed, verdict, breaks, tool) = one?;
        // An incident always has a break; one without can't say what broke.
        let Some(verdict) = verdict.as_deref().and_then(VerdictKind::parse) else {
            continue;
        };
        rows.push(IncidentRow {
            id,
            tool: ToolId::parse(&tool).unwrap_or(ToolId::ClaudeCode),
            project_name: project_name(&project_path),
            project_path,
            rule_id,
            rule_text,
            verdict,
            state: if fixed {
                IncidentState::Fixed
            } else {
                IncidentState::Open
            },
            opened_at,
            breaks: breaks as usize,
        });
    }
    Ok(rows)
}

/// The session's context changes, each with what became of the rule there.
fn context_timeline(
    store: &Store,
    session_ref: i64,
    row: &IncidentRow,
) -> Result<Vec<TimelineItem>> {
    let rule = Rule {
        id: row.rule_id.clone(),
        text: row.rule_text.clone(),
        pinned: false,
        applies_to: Vec::new(),
        check: None,
    };
    let folder = PathBuf::from(&row.project_path);
    let found = manifest::check_session(
        store,
        session_ref,
        std::slice::from_ref(&rule),
        Some(&folder),
    )?;
    let changes = manifest::context_changes(store, session_ref)?;
    let mut items = Vec::new();
    for check in found.checks {
        let turn = match changes
            .iter()
            .find(|change| change.idx == check.boundary_idx)
        {
            Some(change) => turn_at(store.conn(), session_ref, change.event_seq)?,
            None => None,
        };
        items.push(TimelineItem {
            kind: check.kind,
            line_no: check.line_no,
            turn,
            delivery: check.deliveries.first().map(|delivery| delivery.status),
        });
    }
    Ok(items)
}

/// The turn at an event: its own, or the latest one before it.
fn turn_at(conn: &Connection, session_ref: i64, seq: u64) -> Result<Option<u32>> {
    let turn: Option<i64> = conn
        .query_row(
            "SELECT turn FROM events WHERE session_ref = ?1 AND seq <= ?2 AND turn IS NOT NULL
             ORDER BY seq DESC LIMIT 1",
            params![session_ref, i64::try_from(seq).unwrap_or(i64::MAX)],
            |row| row.get(0),
        )
        .optional()?;
    Ok(turn.and_then(|turn| u32::try_from(turn).ok()))
}

/// Redacted, and cut to `max` characters, before it's stored.
fn shown(text: &str, max: usize) -> String {
    truncate_chars(&Redactor::new(true).redact(text), max)
}

/// When a file last changed, if the file system says.
fn modified_ms(path: &Path) -> Option<i64> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(timefmt::system_time_ms)
}

/// Judges one session on its own. A failure, even a crash, takes back only
/// that session's writes and findings, and is reported: one transcript Grace
/// can't judge never stops it judging the others.
fn judge_alone(
    conn: &Connection,
    findings: &mut Findings,
    name: &str,
    work: impl FnOnce(&mut Findings) -> Result<()>,
) -> Result<()> {
    let (incidents, breaks) = (findings.new_incidents.len(), findings.breaks);
    conn.execute_batch("SAVEPOINT judge_session")?;
    match panics::caught(|| work(findings)) {
        Ok(()) => conn.execute_batch("RELEASE judge_session")?,
        Err(err) => {
            conn.execute_batch("ROLLBACK TO judge_session; RELEASE judge_session")?;
            findings.new_incidents.truncate(incidents);
            findings.breaks = breaks;
            findings.errors.push(format!("{name}: {err:#}"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_that_crashes_the_judge_loses_only_its_own_work() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("grace.db")).unwrap();
        let conn = store.conn();
        conn.execute_batch("CREATE TEMP TABLE judged (session TEXT)")
            .unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        let mut findings = Findings::default();
        let judge = |name: &'static str, crash: bool| {
            move |findings: &mut Findings| -> Result<()> {
                conn.execute("INSERT INTO judged VALUES (?1)", [name])?;
                findings.breaks += 1;
                assert!(!crash, "a judge bug");
                Ok(())
            }
        };
        judge_alone(&tx, &mut findings, "a.jsonl", judge("a", false)).unwrap();
        judge_alone(&tx, &mut findings, "b.jsonl", judge("b", true)).unwrap();
        judge_alone(&tx, &mut findings, "c.jsonl", judge("c", false)).unwrap();
        tx.commit().unwrap();

        let judged: Vec<String> = conn
            .prepare("SELECT session FROM judged ORDER BY session")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(judged, ["a", "c"]);
        assert_eq!(findings.breaks, 2);
        assert_eq!(findings.errors.len(), 1, "{:?}", findings.errors);
        assert!(
            findings.errors[0].starts_with("b.jsonl: "),
            "{:?}",
            findings.errors
        );
        assert!(
            findings.errors[0].contains("a judge bug"),
            "{:?}",
            findings.errors
        );
    }
}
