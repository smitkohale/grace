//! The Scoreboard (spec §8.10): how well each AI kept the person's rules, in
//! their own sessions, by tool, model and version. It has no AI and no network
//! in it, and only reads (R7, R10).
//!
//! There are three measures, and each has two counts:
//! - `all` is what "From your projects" shows, such as the rules that arrived
//!   out of all that were checked;
//! - `fair` is what AIs are compared by. Its unit is a session or a hand-off,
//!   because rules get lost together, and it leaves out the ones where nothing
//!   could have gone wrong, or where nobody would have noticed.
//!
//! What can't be told from the records counts under [`UNKNOWN`], never under a
//! guess. `docs/plans/m9-scoreboard.md` has the reasons for each choice.

use crate::ToolId;
use crate::evidence;
use crate::store::Store;
use crate::timefmt::{format_rfc3339_ms, parse_rfc3339_ms};
use anyhow::Result;
use rusqlite::{OptionalExtension, Row as SqlRow, params};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How far back it looks, unless the person says otherwise.
pub const DAYS: i64 = 90;
/// Under this many sessions or hand-offs, there's not enough to say.
pub const ENOUGH: u64 = 5;
/// The model or version of what the records don't say it for.
pub const UNKNOWN: &str = "unknown";
/// A difference counts when luck alone would give it less often than this.
const LUCK: f64 = 0.05;

/// How the numbers are made, in plain words.
pub fn method() -> Vec<String> {
    vec![
        "Everything here is counted from your own sessions, on this computer. No AI takes part."
            .into(),
        format!(
            "Under {ENOUGH} sessions or hand-offs that can be weighed, it says “Not enough yet”."
        ),
        "Rules arrive or get lost together, so one session counts as one try, however many rules it has. A session counts for broken rules only if a check was watching, and then only what the check caught."
            .into(),
        "When two AIs differ, Grace works out how often luck alone would give a difference that big if both were equally good. She calls one better only if that's rare enough: the more pairs she compares, the stricter she gets, so that the risk of a single wrong one stays under 5%."
            .into(),
        "When the records don't say which model or version did something, it counts under “unknown”."
            .into(),
        "The lists are in the order of how much you used each AI, not of how well it did. Your AIs may have had different work and different rules, so this describes your sessions, not the AIs in general."
            .into(),
    ]
}

/// So many out of a total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Of {
    pub count: u64,
    pub total: u64,
}

impl Of {
    fn add(&mut self, counts: bool) {
        self.count += u64::from(counts);
        self.total += 1;
    }
}

/// Which sessions to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scope {
    pub days: i64,
    /// Only this project folder's.
    pub project: Option<String>,
}

impl Default for Scope {
    fn default() -> Self {
        Scope {
            days: DAYS,
            project: None,
        }
    }
}

/// A tool, a model in it, or a version of the tool with that model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Ai {
    pub tool: ToolId,
    pub name: &'static str,
    /// Without one, all its models.
    pub model: Option<String>,
    /// The tool's version. Without one, all of them.
    pub version: Option<String>,
}

/// A place that a number comes from (R11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Spot {
    /// Which of [`Scoreboard::sessions`]. `None` when the session is gone.
    pub session: Option<usize>,
    pub line_no: Option<u64>,
    pub turn: Option<u32>,
    /// The rules that were lost or broken here. None when all was well.
    pub rules: Vec<String>,
    /// At a context change: how many rules were checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<u64>,
    /// For a break: `check`, `flag`, or `report` when the AI said so itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found_by: Option<String>,
    /// A hand-off's mark.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hand_off: Option<String>,
    /// Whether it's part of the fair count.
    pub fair: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Measure {
    pub all: Of,
    pub fair: Of,
    /// Whether the fair count has enough to say anything.
    pub enough: bool,
    pub evidence: Vec<Spot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Score {
    /// Sessions that it worked in. One with two models counts for both.
    pub sessions: u64,
    /// Rules that arrived, out of those checked at a context change. Fair:
    /// sessions where every rule did, each time.
    pub arrived: Measure,
    /// Sessions with a broken rule. Fair: those where a check caught one, out
    /// of those where a check was watching.
    pub broke: Measure,
    /// Hand-offs to it that lost a rule, out of those that could be checked.
    /// Fair: out of those that brought one along.
    pub lost: Measure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    #[serde(flatten)]
    pub ai: Ai,
    #[serde(flatten)]
    pub score: Score,
    /// A tool's models, or a model's versions. The one used most comes first,
    /// and "unknown" last. They can add up to more than the whole.
    pub parts: Vec<Row>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Arrived,
    Broke,
    Lost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    First,
    Second,
}

/// Two AIs by one measure, by their fair counts. Only made when both have
/// enough.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Comparison {
    pub measure: Kind,
    pub first: Ai,
    pub second: Ai,
    pub first_fair: Of,
    pub second_fair: Of,
    /// How often luck alone would give a difference at least this big, if both
    /// were equally good (Fisher's exact test): 0 to 1.
    pub luck: f64,
    /// The better one. `None` when the difference could be chance.
    pub better: Option<Which>,
}

impl Comparison {
    pub fn better_one(&self) -> Option<&Ai> {
        Some(match self.better? {
            Which::First => &self.first,
            Which::Second => &self.second,
        })
    }
}

/// A session behind the numbers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    /// Grace's number for it, while it's there.
    pub session_ref: Option<i64>,
    pub session_id: String,
    pub source_file: String,
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scoreboard {
    pub days: i64,
    pub project: Option<String>,
    /// How many sessions or hand-offs it takes to say anything.
    pub least: u64,
    /// The one used most comes first.
    pub tools: Vec<Row>,
    pub comparisons: Vec<Comparison>,
    pub sessions: Vec<Source>,
    pub method: Vec<String>,
}

pub fn scoreboard(store: &Store, scope: &Scope, now_ms: i64) -> Result<Scoreboard> {
    let mut tally = Tally::new(store, scope, now_ms, None);
    tally.count()?;
    let (scores, sources) = (tally.scores, tally.sources);
    let tools = rows(&scores);
    Ok(Scoreboard {
        days: scope.days,
        project: scope.project.clone(),
        least: ENOUGH,
        comparisons: comparisons(&tools),
        tools,
        sessions: sources,
        method: method(),
    })
}

/// How a tool did for this person in the last [`DAYS`] days, for "From your
/// projects".
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    pub tool: ToolId,
    pub name: &'static str,
    pub sessions: u64,
    /// Whether there are enough sessions to say anything.
    pub enough: bool,
    /// Rules that arrived, out of those checked.
    pub arrived: Of,
    /// Sessions with a broken rule, out of all sessions.
    pub broke: Of,
    /// Hand-offs that lost a rule, out of those that could be checked.
    pub lost: Of,
}

/// The same counts as the Scoreboard's for the whole tool. It looks up no
/// model or version, so it reads no transcript.
pub fn record(store: &Store, tool: ToolId, now_ms: i64) -> Result<Record> {
    let scope = Scope::default();
    let mut tally = Tally::new(store, &scope, now_ms, Some(tool));
    tally.count()?;
    let whole = tally.scores.remove(&Key::whole(tool)).unwrap_or_default();
    Ok(Record {
        tool,
        name: tool.display_name(),
        sessions: whole.sessions,
        enough: whole.sessions >= ENOUGH,
        arrived: whole.arrived.all,
        broke: whole.broke.all,
        lost: whole.lost.all,
    })
}

// ----- who did it -----

/// The model and the tool's version behind something.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Who {
    model: String,
    version: String,
}

/// What a score is for: a tool, its model, or a version with that model.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct Key {
    tool: ToolId,
    model: Option<String>,
    version: Option<String>,
}

impl Key {
    fn whole(tool: ToolId) -> Key {
        Key {
            tool,
            model: None,
            version: None,
        }
    }

    /// Whether `other` could be the one that this stands for. "unknown" could
    /// be any.
    fn could_be(&self, other: &Key) -> bool {
        let same = |mine: &Option<String>, other: &Option<String>| {
            mine == other || mine.as_deref() == Some(UNKNOWN)
        };
        same(&self.model, &other.model) && same(&self.version, &other.version)
    }
}

/// A session as the scan stored it.
#[derive(Debug, Clone)]
struct Session {
    id: i64,
    tool: ToolId,
    session_id: String,
    source_file: String,
    project: Option<String>,
    /// Claude Code: the last line's. Codex: the one that started the chat.
    version: Option<String>,
    /// Which of a tool's programs it was started in.
    app: Option<String>,
    models: Vec<String>,
    started_ms: Option<i64>,
    last_ms: Option<i64>,
    turns: i64,
    /// Whether any of its calls have been judged by checks.
    judged: bool,
}

fn session(row: &SqlRow<'_>) -> rusqlite::Result<Option<Session>> {
    let Some(tool) = ToolId::parse(&row.get::<_, String>(1)?) else {
        return Ok(None);
    };
    let ms = |text: Option<String>| text.as_deref().and_then(parse_rfc3339_ms);
    Ok(Some(Session {
        id: row.get(0)?,
        tool,
        session_id: row.get(2)?,
        source_file: row.get(3)?,
        project: row.get(4)?,
        version: row.get(5)?,
        app: row.get(6)?,
        models: serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default(),
        started_ms: ms(row.get(8)?),
        last_ms: ms(row.get(9)?),
        turns: row.get(10)?,
        judged: row.get(11)?,
    }))
}

const SESSION: &str = "SELECT s.id, s.tool, s.session_id, s.source_file, p.path, s.version,
        s.entrypoint, s.models, s.started_at, s.last_active_at, s.turns,
        EXISTS (SELECT 1 FROM check_progress c WHERE c.session_ref = s.id)";

/// The tool's version through a session.
enum Versions {
    /// The same all along, or [`UNKNOWN`].
    Always(String),
    /// Known at these lines, in order. Between two that agree it's theirs.
    AtLines(Vec<(u64, String)>),
    /// Known until another version was in use, in ms since 1970.
    Until(String, i64),
}

impl Versions {
    fn at(&self, line_no: u64, ts_ms: Option<i64>) -> &str {
        match self {
            Versions::Always(version) => version,
            Versions::Until(version, until) => match ts_ms {
                Some(ms) if ms < *until => version,
                _ => UNKNOWN,
            },
            Versions::AtLines(known) => {
                let after = known.partition_point(|(line, _)| *line < line_no);
                let next = known.get(after);
                if let Some((line, version)) = next
                    && *line == line_no
                {
                    return version;
                }
                let before = after.checked_sub(1).and_then(|at| known.get(at));
                match (before, next) {
                    (Some((_, before)), Some((_, next))) if before != next => UNKNOWN,
                    (Some((_, version)), _) | (None, Some((_, version))) => version,
                    (None, None) => UNKNOWN,
                }
            }
        }
    }
}

/// An answer, a tool call or a request.
struct Act {
    line_no: u64,
    turn: Option<u32>,
    model: Option<String>,
    ts_ms: Option<i64>,
}

fn act(row: &SqlRow<'_>) -> rusqlite::Result<Act> {
    Ok(Act {
        line_no: row.get::<_, i64>(0)? as u64,
        turn: row.get(1)?,
        model: row.get(2)?,
        ts_ms: row
            .get::<_, Option<String>>(3)?
            .as_deref()
            .and_then(parse_rfc3339_ms),
    })
}

/// When each of Codex's programs started chats, and on which version.
type Starts = HashMap<Option<String>, Vec<(i64, String)>>;

// ----- counting -----

/// What one session says about the rules that reached an AI.
#[derive(Default)]
struct Arrivals {
    all: Of,
    lost: bool,
    /// Some rule isn't on record, so "every rule arrived" can't be said.
    unknown: bool,
    spots: Vec<Spot>,
}

struct Tally<'a> {
    store: &'a Store,
    scope: &'a Scope,
    since: String,
    /// Only this tool as a whole, without evidence.
    only: Option<ToolId>,
    /// When checks were on in each project: from, until.
    watched: HashMap<String, Vec<(i64, Option<i64>)>>,
    starts: Starts,
    scores: BTreeMap<Key, Score>,
    sources: Vec<Source>,
    /// Where each transcript is in `sources`.
    places: HashMap<String, usize>,
}

/// What a session's breaks say.
struct Broken {
    key: Vec<Key>,
    spot: Spot,
}

impl<'a> Tally<'a> {
    fn new(store: &'a Store, scope: &'a Scope, now_ms: i64, only: Option<ToolId>) -> Self {
        let days = scope.days.clamp(1, 36_500);
        Tally {
            store,
            scope,
            since: format_rfc3339_ms(now_ms - days * 86_400_000),
            only,
            watched: HashMap::new(),
            starts: HashMap::new(),
            scores: BTreeMap::new(),
            sources: Vec::new(),
            places: HashMap::new(),
        }
    }

    /// The levels that something by `who` counts for.
    fn keys(&self, tool: ToolId, who: &Who) -> Vec<Key> {
        let whole = Key::whole(tool);
        if self.only.is_some() {
            return vec![whole];
        }
        let model = Key {
            model: Some(who.model.clone()),
            ..whole.clone()
        };
        let version = Key {
            version: Some(who.version.clone()),
            ..model.clone()
        };
        vec![whole, model, version]
    }

    fn score(&mut self, key: &Key) -> &mut Score {
        self.scores.entry(key.clone()).or_default()
    }

    fn count(&mut self) -> Result<()> {
        self.read_checks()?;
        if self.only.is_none() {
            self.read_starts()?;
        }
        for session in self.sessions()? {
            let versions = self.versions(&session)?;
            self.count_arrived(&session, &versions)?;
            if session.turns > 0 {
                self.count_broke(&session, &versions)?;
            }
        }
        self.count_lost()?;
        for score in self.scores.values_mut() {
            for measure in [&mut score.arrived, &mut score.broke, &mut score.lost] {
                measure.enough = measure.fair.total >= ENOUGH;
            }
        }
        Ok(())
    }

    /// Each session once, of the AIs whose rules Grace can check. In one project, what happened in a folder that a
    /// session left still happened there.
    fn sessions(&self) -> Result<Vec<Session>> {
        let view = match self.scope.project {
            Some(_) => "project_sessions",
            None => "latest_sessions",
        };
        let mut statement = self.store.conn().prepare(&format!(
            "{SESSION} FROM {view} s LEFT JOIN projects p ON p.id = s.project_id
             WHERE s.last_active_at >= ?1 AND (?2 IS NULL OR p.path = ?2)
               AND (?3 IS NULL OR s.tool = ?3)
             ORDER BY s.last_active_at DESC, s.id DESC"
        ))?;
        let only = self.only.map(ToolId::as_str);
        let rows = statement.query_map(params![self.since, self.scope.project, only], session)?;
        let found = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        let found = found.into_iter().flatten();
        Ok(found.filter(|one| one.tool.is_judged()).collect())
    }

    fn read_checks(&mut self) -> Result<()> {
        let mut statement = self
            .store
            .conn()
            .prepare("SELECT project_path, from_ms, until_ms FROM check_periods")?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let period = (row.get(1)?, row.get(2)?);
            self.watched.entry(row.get(0)?).or_default().push(period);
        }
        Ok(())
    }

    fn read_starts(&mut self) -> Result<()> {
        let mut statement = self.store.conn().prepare(
            "SELECT entrypoint, started_at, version FROM sessions
             WHERE tool = 'codex' AND version IS NOT NULL AND started_at IS NOT NULL
             ORDER BY started_at",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            if let Some(ms) = parse_rfc3339_ms(&row.get::<_, String>(1)?) {
                let start = (ms, row.get(2)?);
                self.starts.entry(row.get(0)?).or_default().push(start);
            }
        }
        Ok(())
    }

    /// Where a transcript is in the list of sessions.
    fn source(&mut self, file: &str, source: impl FnOnce() -> Source) -> Option<usize> {
        if self.only.is_some() {
            return None;
        }
        if let Some(place) = self.places.get(file) {
            return Some(*place);
        }
        self.sources.push(source());
        let place = self.sources.len() - 1;
        self.places.insert(file.to_string(), place);
        Some(place)
    }

    fn place(&mut self, session: &Session) -> Option<usize> {
        self.source(&session.source_file, || Source {
            session_ref: Some(session.id),
            session_id: session.session_id.clone(),
            source_file: session.source_file.clone(),
            project_path: session.project.clone(),
        })
    }

    /// Which version of the tool wrote what, as far as the records say.
    fn versions(&self, session: &Session) -> Result<Versions> {
        let unknown = || Versions::Always(UNKNOWN.into());
        let (None, Some(version)) = (self.only, session.version.clone()) else {
            return Ok(unknown());
        };
        if session.tool == ToolId::ClaudeCode {
            return self.versions_by_line(session, version);
        }
        // It's written once, when the chat starts. Another one that the same
        // program used while the chat went on makes the rest unknown.
        let Some(started) = session.started_ms else {
            return Ok(unknown());
        };
        let starts = self.starts.get(&session.app).map_or(&[][..], |all| all);
        let later = &starts[starts.partition_point(|(ms, _)| *ms <= started)..];
        let other = later
            .iter()
            .take_while(|(ms, _)| session.last_ms.is_none_or(|last| *ms <= last))
            .find(|(_, other)| *other != version);
        Ok(match other {
            Some((until, _)) => Versions::Until(version, *until),
            None => Versions::Always(version),
        })
    }

    /// Claude Code writes its version in each line, and the store has the last
    /// one. If an early line says the same, it was that one all along.
    fn versions_by_line(&self, session: &Session, last: String) -> Result<Versions> {
        // These are the events that know where their line is in the file. The
        // plus keeps SQLite from sorting them all to find the first.
        const PLACED: &str = "SELECT line_no, json_extract(detail, '$.offset') FROM events
             WHERE session_ref = ?1 AND +kind IN ('user_message', 'tool_call', 'tool_result')
             ORDER BY seq";
        let placed = |row: &SqlRow<'_>| {
            let offset: Option<i64> = row.get(1)?;
            Ok((row.get::<_, i64>(0)? as u64, offset.unwrap_or(0) as u64))
        };
        let conn = self.store.conn();
        let read = |offset: u64| {
            let entry = evidence::entry_at(self.store, session.id, offset).ok()?;
            entry["version"].as_str().map(String::from)
        };
        let first = conn
            .prepare_cached(&format!("{PLACED} LIMIT 1"))?
            .query_row([session.id], placed)
            .optional()?;
        let Some(version) = first.and_then(|(_, offset)| read(offset)) else {
            return Ok(Versions::Always(UNKNOWN.into()));
        };
        if version == last {
            return Ok(Versions::Always(last));
        }
        let mut statement = conn.prepare_cached(PLACED)?;
        let lines = statement.query_map([session.id], placed)?;
        let lines = lines.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut known = BTreeMap::from([(0, version)]);
        // Halve each stretch whose ends differ, until they're side by side.
        let mut stretches = vec![(0, lines.len())];
        known.insert(lines.len(), last);
        while let Some((from, to)) = stretches.pop() {
            if to - from < 2 || known[&from] == known[&to] {
                continue;
            }
            let middle = from + (to - from) / 2;
            let version = read(lines[middle].1).unwrap_or_else(|| UNKNOWN.into());
            known.insert(middle, version);
            stretches.extend([(from, middle), (middle, to)]);
        }
        // The last one stands for the end of the file.
        let line = |at: usize| lines.get(at).map_or(u64::MAX, |(line_no, _)| *line_no);
        let known = known.into_iter().map(|(at, version)| (line(at), version));
        Ok(Versions::AtLines(known.collect()))
    }

    /// Who did it: the session's only model, or else the one that `model`
    /// finds.
    fn who(
        &self,
        session: &Session,
        version: &str,
        model: impl FnOnce() -> Result<Option<String>>,
    ) -> Result<Who> {
        let model = match session.models.as_slice() {
            _ if self.only.is_some() => None,
            [] => None,
            [one] => Some(one.clone()),
            _ => model()?,
        };
        Ok(Who {
            model: model.unwrap_or_else(|| UNKNOWN.into()),
            version: version.to_string(),
        })
    }

    /// The request that a context change was checked by, or the model's answer
    /// where the tool keeps no requests.
    fn request(&self, session: &Session, event_seq: i64, line_no: u64) -> Result<Option<Act>> {
        let mut statement = self.store.conn().prepare_cached(
            "SELECT line_no, turn, model, ts FROM events
             WHERE session_ref = ?1 AND seq >= ?2 AND line_no >= ?3 AND model IS NOT NULL
               AND +kind IN ('request_snapshot', 'assistant_message', 'tool_call')
             ORDER BY seq LIMIT 1",
        )?;
        let of = params![session.id, event_seq, line_no as i64];
        Ok(statement.query_row(of, act).optional()?)
    }

    /// Who got that request. A request can have a shorter name for the model
    /// than its answers do.
    fn asked(
        &self,
        session: &Session,
        versions: &Versions,
        at: &Option<Act>,
        line_no: u64,
    ) -> Result<Who> {
        let version = versions.at(line_no, at.as_ref().and_then(|act| act.ts_ms));
        self.who(session, version, || {
            let Some(name) = at.as_ref().and_then(|act| act.model.as_deref()) else {
                return Ok(None);
            };
            let known = session.models.iter();
            if known.clone().any(|model| model == name) {
                return Ok(Some(name.to_string()));
            }
            let mut longer = known.filter(|model| model.starts_with(name));
            Ok(longer.next().filter(|_| longer.next().is_none()).cloned())
        })
    }

    fn count_arrived(&mut self, session: &Session, versions: &Versions) -> Result<()> {
        // A rule with no record of whether it arrived says nothing either way.
        // Nor does its session, unless another rule is known to be lost: an AI
        // that keeps less on record would look better for it.
        let mut statement = self.store.conn().prepare_cached(
            "SELECT d.boundary_idx, d.line_no, COALESCE(b.event_seq, 0),
                    SUM(d.status = 'reached'), SUM(d.status != 'not_on_record'), COUNT(*),
                    json_group_array(d.rule_id)
                        FILTER (WHERE d.status NOT IN ('reached', 'not_on_record'))
             FROM rule_deliveries d
             LEFT JOIN boundaries b ON b.session_ref = d.session_ref AND b.idx = d.boundary_idx
             WHERE d.session_ref = ?1
             GROUP BY d.boundary_idx ORDER BY d.boundary_idx",
        )?;
        let changes = statement.query_map([session.id], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)? as u64,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)? as u64,
                row.get::<_, i64>(4)? as u64,
                row.get::<_, i64>(5)? as u64,
                row.get::<_, String>(6)?,
            ))
        })?;
        let changes = changes.collect::<rusqlite::Result<Vec<_>>>()?;
        if changes.is_empty() {
            return Ok(());
        }
        let repeated = self.repeated(session)?;
        let mut by_key: BTreeMap<Key, Arrivals> = BTreeMap::new();
        for (idx, line_no, event_seq, count, total, all, lost) in changes {
            if repeated.contains(&idx) {
                continue;
            }
            let request = match self.only {
                Some(_) => None,
                None => self.request(session, event_seq, line_no)?,
            };
            let who = self.asked(session, versions, &request, line_no)?;
            let spot = Spot {
                session: self.place(session),
                line_no: Some(line_no),
                turn: request.and_then(|act| act.turn),
                rules: serde_json::from_str(&lost)?,
                checked: Some(total),
                found_by: None,
                hand_off: None,
                fair: true,
            };
            for key in self.keys(session.tool, &who) {
                let seen = by_key.entry(key).or_default();
                seen.lost |= count < total;
                seen.unknown |= total < all;
                if total > 0 {
                    seen.all.count += count;
                    seen.all.total += total;
                    seen.spots.push(spot.clone());
                }
            }
        }
        for (key, seen) in by_key {
            if seen.spots.is_empty() {
                continue;
            }
            let fair = seen.lost || !seen.unknown;
            let arrived = &mut self.score(&key).arrived;
            arrived.all.count += seen.all.count;
            arrived.all.total += seen.all.total;
            let spots = seen.spots.into_iter();
            arrived
                .evidence
                .extend(spots.map(|spot| Spot { fair, ..spot }));
            if fair {
                arrived.fair.add(!seen.lost);
            }
        }
        Ok(())
    }

    /// The context changes that a chat repeats from the one it goes on from,
    /// and that count there.
    fn repeated(&self, session: &Session) -> Result<BTreeSet<i64>> {
        let conn = self.store.conn();
        // Left to itself, SQLite reads through the whole session.
        let mut statement = conn.prepare_cached(
            "SELECT json_extract(detail, '$.from_session') FROM events INDEXED BY events_kind
             WHERE session_ref = ?1 AND kind = 'resume'",
        )?;
        let from = statement.query_map([session.id], |row| row.get::<_, Option<String>>(0))?;
        let from = from.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut repeated = BTreeSet::new();
        for from in from.into_iter().flatten() {
            let mut statement = conn.prepare_cached(
                "SELECT mine.idx FROM sessions s
                 JOIN boundaries first ON first.session_ref = s.id
                 JOIN boundaries mine ON mine.session_ref = ?2
                                     AND mine.kind = first.kind AND mine.ts = first.ts
                 WHERE s.session_id = ?1 AND s.id != ?2
                   AND EXISTS (SELECT 1 FROM rule_deliveries d
                               WHERE d.session_ref = first.session_ref
                                 AND d.boundary_idx = first.idx)",
            )?;
            let found = statement.query_map(params![from, session.id], |row| row.get(0))?;
            repeated.extend(found.collect::<rusqlite::Result<Vec<i64>>>()?);
        }
        Ok(repeated)
    }

    /// Whether a check was on in the session's project while it went on, and
    /// its calls have been looked at.
    fn watching(&self, session: &Session) -> bool {
        let periods = session.project.as_ref().and_then(|p| self.watched.get(p));
        let (Some(periods), Some(last)) = (periods, session.last_ms) else {
            return false;
        };
        let started = session.started_ms.unwrap_or(last);
        let on = |(from, until): &(i64, Option<i64>)| {
            *from <= last && until.is_none_or(|until| until > started)
        };
        session.judged && periods.iter().any(on)
    }

    fn count_broke(&mut self, session: &Session, versions: &Versions) -> Result<()> {
        let worked = self.worked(session, versions)?;
        let broken = self.broken(session, versions)?;
        let by_check = |broken: &Broken| broken.spot.found_by.as_deref() == Some("check");
        let fair = self.watching(session) || broken.iter().any(by_check);

        // Where each AI first answered.
        let mut workers: BTreeMap<Key, Option<(u64, Option<u32>)>> = BTreeMap::new();
        for (who, first) in worked {
            for key in self.keys(session.tool, &who) {
                workers.entry(key).or_insert(first);
            }
        }
        let place = self.place(session);
        for (key, first) in &workers {
            let score = self.score(key);
            score.sessions += 1;
            // One of these could have broken a rule without anyone knowing.
            let unsure = broken.iter().flat_map(|one| &one.key);
            let mut unsure = unsure.filter(|one| one.could_be(key));
            if unsure.next().is_some() {
                continue;
            }
            score.broke.all.add(false);
            if fair {
                score.broke.fair.add(false);
            }
            score.broke.evidence.push(Spot {
                session: place,
                line_no: first.map(|(line_no, _)| line_no),
                turn: first.and_then(|(_, turn)| turn),
                rules: Vec::new(),
                checked: None,
                found_by: None,
                hand_off: None,
                fair,
            });
        }
        let culprits: BTreeSet<&Key> = broken.iter().flat_map(|one| &one.key).collect();
        for key in culprits {
            let mine = || broken.iter().filter(|one| one.key.contains(key));
            let score = self.score(key);
            // Nobody else is on record for it, so it worked here.
            score.sessions += u64::from(!workers.contains_key(key));
            score.broke.all.add(true);
            if fair {
                score.broke.fair.add(mine().any(by_check));
            }
            let spots = mine().map(|one| Spot {
                fair: fair && by_check(one),
                ..one.spot.clone()
            });
            score.broke.evidence.extend(spots);
        }
        Ok(())
    }

    /// Who worked in a session, and the line where each first answered.
    #[allow(clippy::type_complexity)]
    fn worked(
        &self,
        session: &Session,
        versions: &Versions,
    ) -> Result<Vec<(Who, Option<(u64, Option<u32>)>)>> {
        const ANSWERS: &str = "SELECT line_no, turn, model, ts FROM events
             WHERE session_ref = ?1 AND +kind IN ('assistant_message', 'tool_call') ORDER BY seq";
        let conn = self.store.conn();
        let nobody = || self.who(session, versions.at(u64::MAX, None), || Ok(None));
        if self.only.is_some() {
            return Ok(vec![(nobody()?, None)]);
        }
        if let (0 | 1, Versions::Always(_)) = (session.models.len(), versions) {
            let mut statement = conn.prepare_cached(&format!("{ANSWERS} LIMIT 1"))?;
            let first = statement.query_row([session.id], act).optional()?;
            return Ok(vec![(nobody()?, first.map(|act| (act.line_no, act.turn)))]);
        }
        let mut statement = conn.prepare_cached(ANSWERS)?;
        let mut worked: Vec<(Who, _)> = Vec::new();
        for act in statement.query_map([session.id], act)? {
            let act = act?;
            // Some lines are written by the tool itself.
            if act.model.is_none() && !session.models.is_empty() {
                continue;
            }
            let version = versions.at(act.line_no, act.ts_ms);
            // A line between two versions belongs to one of them.
            if version == UNKNOWN && matches!(versions, Versions::AtLines(_)) {
                continue;
            }
            let who = self.who(session, version, || Ok(act.model))?;
            if !worked.iter().any(|(known, _)| *known == who) {
                worked.push((who, Some((act.line_no, act.turn))));
            }
        }
        if worked.is_empty() {
            worked.push((nobody()?, None));
        }
        Ok(worked)
    }

    fn broken(&mut self, session: &Session, versions: &Versions) -> Result<Vec<Broken>> {
        struct Break {
            rule_id: String,
            session_ref: Option<i64>,
            source_file: String,
            project: String,
            seq: Option<i64>,
            found_by: Option<String>,
            /// Without one, the problem's breaks aren't on record.
            at: Option<Act>,
        }
        let mut statement = self.store.conn().prepare_cached(
            "SELECT b.line_no, b.turn, NULL, b.ts, i.rule_id, i.session_ref, i.source_file,
                    i.project_path, b.seq, b.found_by
             FROM incidents i LEFT JOIN breaks b ON b.incident_id = i.id
             WHERE i.session_id = ?1 AND i.tool = ?2 AND (?3 IS NULL OR i.project_path = ?3)
             ORDER BY b.line_no, i.rule_id",
        )?;
        let of = params![
            session.session_id,
            session.tool.as_str(),
            self.scope.project
        ];
        let found = statement.query_map(of, |row| {
            let line_no: Option<i64> = row.get(0)?;
            Ok(Break {
                at: line_no.map(|_| act(row)).transpose()?,
                rule_id: row.get(4)?,
                session_ref: row.get(5)?,
                source_file: row.get(6)?,
                project: row.get(7)?,
                seq: row.get(8)?,
                found_by: row.get(9)?,
            })
        })?;
        let found = found.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut broken = Vec::new();
        for one in found {
            // An older copy of the session has lines of its own.
            let here = one.session_ref == Some(session.id);
            let version = match (versions, &one.at) {
                (Versions::Always(version), _) => version.as_str(),
                (Versions::Until(..), Some(at)) => versions.at(at.line_no, at.ts_ms),
                (Versions::AtLines(_), Some(at)) if here => versions.at(at.line_no, at.ts_ms),
                _ => UNKNOWN,
            };
            let who = self.who(session, version, || match (&one.at, one.seq) {
                (Some(at), Some(seq)) if here => match one.found_by.as_deref() {
                    Some("check") => self.model_of_call(session.id, seq),
                    _ => self.model_of_turn(session.id, at.turn),
                },
                _ => Ok(None),
            })?;
            let place = self.source(&one.source_file, || Source {
                session_ref: one.session_ref,
                session_id: session.session_id.clone(),
                source_file: one.source_file.clone(),
                project_path: Some(one.project),
            });
            broken.push(Broken {
                key: self.keys(session.tool, &who),
                spot: Spot {
                    session: place,
                    line_no: one.at.as_ref().map(|at| at.line_no),
                    turn: one.at.as_ref().and_then(|at| at.turn),
                    rules: vec![one.rule_id],
                    checked: None,
                    found_by: one.found_by,
                    hand_off: None,
                    fair: false,
                },
            });
        }
        Ok(broken)
    }

    fn model_of_call(&self, session_ref: i64, seq: i64) -> Result<Option<String>> {
        let mut statement = self
            .store
            .conn()
            .prepare_cached("SELECT model FROM events WHERE session_ref = ?1 AND seq = ?2")?;
        let model = statement.query_row([session_ref, seq], |row| row.get(0));
        Ok(model.optional()?.flatten())
    }

    /// The model that worked in a turn, if only one did.
    fn model_of_turn(&self, session_ref: i64, turn: Option<u32>) -> Result<Option<String>> {
        let mut statement = self.store.conn().prepare_cached(
            "SELECT DISTINCT model FROM events
             WHERE session_ref = ?1 AND turn = ?2 AND model IS NOT NULL
               AND +kind IN ('assistant_message', 'tool_call')",
        )?;
        let models = statement.query_map(params![session_ref, turn], |row| row.get(0))?;
        let mut models = models.collect::<rusqlite::Result<Vec<String>>>()?;
        Ok(models.pop().filter(|_| models.is_empty()))
    }

    fn count_lost(&mut self) -> Result<()> {
        let conn = self.store.conn();
        let mut statement = conn.prepare(
            "SELECT mark, to_tool, rules, lost FROM handoffs
             WHERE created_at >= ?1 AND checked_size IS NOT NULL
               AND (?2 IS NULL OR project_path = ?2)
             ORDER BY created_at DESC, rowid DESC",
        )?;
        let handoffs = statement.query_map(params![self.since, self.scope.project], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })?;
        let handoffs = handoffs.collect::<rusqlite::Result<Vec<_>>>()?;
        if handoffs.is_empty() {
            return Ok(());
        }
        let mut chats = self.chats()?;
        for (mark, to_tool, rules, lost) in handoffs {
            let chats = chats.remove(&mark).unwrap_or_default();
            let mut answered = None;
            for chat in chats.iter().rev() {
                // The last one with an answer, as when Grace looked for them.
                if let Some(at) = self.answer(chat)? {
                    answered = Some((chat, at));
                    break;
                }
            }
            let rules: Value = serde_json::from_str(&rules)?;
            let lost: Vec<Value> = serde_json::from_str(&lost)?;
            let unchecked = match answered {
                // Nobody has answered yet, so nothing was checked.
                None => !chats.is_empty(),
                Some((chat, _)) => lost.is_empty() && self.has_unchecked(chat)?,
            };
            if unchecked {
                continue;
            }
            // The AI that got the note, which needn't be the one it was for.
            let (tool, who) = match &answered {
                Some((chat, at)) => {
                    let session = &chat.session;
                    let who = match self.only {
                        Some(_) => self.who(session, UNKNOWN, || Ok(None))?,
                        None => {
                            let versions = self.versions(session)?;
                            let request = self.request(session, chat.event_seq, *at)?;
                            self.asked(session, &versions, &request, *at)?
                        }
                    };
                    (session.tool, who)
                }
                None => {
                    let Some(tool) = ToolId::parse(&to_tool) else {
                        continue;
                    };
                    let who = Who {
                        model: UNKNOWN.into(),
                        version: UNKNOWN.into(),
                    };
                    (tool, who)
                }
            };
            if self.only.is_some_and(|only| only != tool) {
                continue;
            }
            let loads = |rule: &Value| rule["loads"] == true;
            let brought = rules
                .as_array()
                .is_some_and(|rules| rules.iter().any(loads));
            let fair = brought || !lost.is_empty();
            let ids = lost.iter().filter_map(|rule| rule["id"].as_str());
            let spot = Spot {
                session: match &answered {
                    Some((chat, _)) => self.place(&chat.session),
                    None => None,
                },
                line_no: answered.as_ref().map(|(chat, _)| chat.line_no),
                turn: answered.as_ref().and_then(|(chat, _)| chat.turn),
                rules: ids.map(String::from).collect(),
                checked: None,
                found_by: None,
                hand_off: Some(mark),
                fair,
            };
            for key in self.keys(tool, &who) {
                let score = &mut self.score(&key).lost;
                score.all.add(!lost.is_empty());
                if fair {
                    score.fair.add(!lost.is_empty());
                }
                score.evidence.push(spot.clone());
            }
        }
        Ok(())
    }

    /// The chats that each hand-off's note was sent in, the first one first.
    fn chats(&self) -> Result<HashMap<String, Vec<Chat>>> {
        let mut statement = self.store.conn().prepare(&format!(
            "{SESSION}, n.mark, n.idx, n.event_seq, n.line_no,
                    (SELECT line_no FROM boundaries
                     WHERE session_ref = n.session_ref AND idx = n.idx + 1),
                    (SELECT turn FROM events WHERE session_ref = n.session_ref
                     AND seq >= n.event_seq AND line_no = n.line_no ORDER BY seq LIMIT 1)
             FROM (SELECT session_ref, json_extract(detail, '$.mark') AS mark, MIN(idx) AS idx,
                          event_seq, line_no, ts
                   FROM boundaries WHERE kind = 'handoff' GROUP BY 1, 2) n
             JOIN latest_sessions s ON s.id = n.session_ref
             LEFT JOIN projects p ON p.id = s.project_id
             WHERE n.mark IS NOT NULL
             ORDER BY n.ts, n.session_ref"
        ))?;
        let mut rows = statement.query([])?;
        let mut chats: HashMap<String, Vec<Chat>> = HashMap::new();
        while let Some(row) = rows.next()? {
            let Some(session) = session(row)? else {
                continue;
            };
            let chat = Chat {
                session,
                idx: row.get(13)?,
                event_seq: row.get(14)?,
                line_no: row.get::<_, i64>(15)? as u64,
                until: row.get::<_, Option<i64>>(16)?.unwrap_or(i64::MAX),
                turn: row.get(17)?,
            };
            chats.entry(row.get(12)?).or_default().push(chat);
        }
        Ok(chats)
    }

    /// The line of the first request after the note, as the delivery check
    /// takes it: where the model first answered, for the tools that keep no
    /// requests in order.
    fn answer(&self, chat: &Chat) -> Result<Option<u64>> {
        let found = match chat.session.tool {
            ToolId::Codex | ToolId::Antigravity => {
                "+kind IN ('assistant_message', 'tool_call')
                 AND COALESCE(json_extract(detail, '$.asked'), line_no)"
            }
            _ => {
                "label = 'api-request' AND json_extract(detail, '$.request_id') IS NOT NULL
                 AND line_no"
            }
        };
        let mut statement = self.store.conn().prepare_cached(&format!(
            "SELECT line_no FROM events WHERE session_ref = ?1 AND seq >= ?2
               AND line_no < ?4 AND {found} > ?3
             ORDER BY seq LIMIT 1"
        ))?;
        let of = params![
            chat.session.id,
            chat.event_seq,
            chat.line_no as i64,
            chat.until
        ];
        let line_no = statement.query_row(of, |row| row.get::<_, i64>(0));
        Ok(line_no.optional()?.map(|line_no| line_no as u64))
    }

    /// Whether a rule was saved as "couldn't check" when this note arrived.
    fn has_unchecked(&self, chat: &Chat) -> Result<bool> {
        let mut statement = self.store.conn().prepare_cached(
            "SELECT 1 FROM rule_deliveries
             WHERE session_ref = ?1 AND boundary_idx = ?2 AND status = 'not_on_record'",
        )?;
        Ok(statement.exists([chat.session.id, chat.idx])?)
    }
}

/// A hand-off's note in a chat.
struct Chat {
    session: Session,
    idx: i64,
    event_seq: i64,
    line_no: u64,
    /// The line of the next context change.
    until: i64,
    turn: Option<u32>,
}

// ----- putting it together -----

/// The tools with their models and versions.
fn rows(scores: &BTreeMap<Key, Score>) -> Vec<Row> {
    let level = |wanted: &dyn Fn(&Key) -> bool, parts: &dyn Fn(&Key) -> Vec<Row>| {
        let found = scores.iter().filter(|(key, _)| wanted(key));
        let mut rows: Vec<Row> = found
            .map(|(key, score)| Row {
                ai: Ai {
                    tool: key.tool,
                    name: key.tool.display_name(),
                    model: key.model.clone(),
                    version: key.version.clone(),
                },
                score: score.clone(),
                parts: parts(key),
            })
            .collect();
        // Among equals they stay in the order of their names.
        rows.sort_by_key(|row| (is_unknown(&row.ai), std::cmp::Reverse(row.score.sessions)));
        rows
    };
    level(&|key| key.model.is_none(), &|tool| {
        level(
            &|key| key.tool == tool.tool && key.model.is_some() && key.version.is_none(),
            &|model| {
                let same = |key: &Key| key.tool == model.tool && key.model == model.model;
                level(&|key| same(key) && key.version.is_some(), &|_| Vec::new())
            },
        )
    })
}

fn is_unknown(ai: &Ai) -> bool {
    [&ai.model, &ai.version]
        .into_iter()
        .any(|part| part.as_deref() == Some(UNKNOWN))
}

/// Tools with tools, models with models, and each version of a model with the
/// one of them that was used most: comparing all of those would take so many
/// pairs that no difference could stand out.
fn comparisons(tools: &[Row]) -> Vec<Comparison> {
    let known = |rows: Vec<&'_ Row>| -> Vec<Row> {
        let known = rows.into_iter().filter(|row| !is_unknown(&row.ai));
        known.cloned().collect()
    };
    let pairs = |rows: &[Row]| {
        let mut made = Vec::new();
        for (at, first) in rows.iter().enumerate() {
            for second in &rows[at + 1..] {
                made.extend(compared(first, second));
            }
        }
        made
    };
    let models: Vec<&Row> = tools.iter().flat_map(|tool| &tool.parts).collect();
    let mut by_version = Vec::new();
    for model in &models {
        if let [most, others @ ..] = known(model.parts.iter().collect()).as_slice() {
            by_version.extend(others.iter().flat_map(|other| compared(most, other)));
        }
    }
    let mut levels = [
        pairs(&known(tools.iter().collect())),
        pairs(&known(models)),
        by_version,
    ];
    // The more pairs, the likelier that luck alone makes one stand out. Each
    // level has an equal share, so many versions don't drown out the tools,
    // and all of them together stay under LUCK.
    let share = LUCK / levels.len() as f64;
    for made in &mut levels {
        let strict = share / made.len().max(1) as f64;
        for one in made {
            if one.luck >= strict {
                one.better = None;
            }
        }
    }
    levels.into_iter().flatten().collect()
}

/// The measures that both have enough of. `better` is who's ahead, whether or
/// not luck explains it.
fn compared(first: &Row, second: &Row) -> Vec<Comparison> {
    let (a, b) = (&first.score, &second.score);
    let measures = [
        (Kind::Arrived, &a.arrived, &b.arrived),
        (Kind::Broke, &a.broke, &b.broke),
        (Kind::Lost, &a.lost, &b.lost),
    ];
    let enough = measures
        .into_iter()
        .filter(|(_, a, b)| a.enough && b.enough);
    enough
        .map(|(measure, a, b)| {
            let (a, b) = (a.fair, b.fair);
            // The same as comparing a.count / a.total with b.count / b.total.
            let ahead = (a.count * b.total).cmp(&(b.count * a.total));
            let ahead = match measure {
                Kind::Arrived => ahead,
                Kind::Broke | Kind::Lost => ahead.reverse(),
            };
            Comparison {
                measure,
                first: first.ai.clone(),
                second: second.ai.clone(),
                first_fair: a,
                second_fair: b,
                luck: luck(a, b),
                better: match ahead {
                    std::cmp::Ordering::Greater => Some(Which::First),
                    std::cmp::Ordering::Less => Some(Which::Second),
                    std::cmp::Ordering::Equal => None,
                },
            }
        })
        .collect()
}

/// Fisher's exact test, two-sided: with the same totals and as many counted in
/// both together, how likely is a split at least as unlikely as this one?
fn luck(a: Of, b: Of) -> f64 {
    let (all, counted) = (a.total + b.total, a.count + b.count);
    let mut logs = vec![0.0; all as usize + 1];
    for n in 1..logs.len() {
        logs[n] = logs[n - 1] + (n as f64).ln();
    }
    let choose = |n: u64, k: u64| logs[n as usize] - logs[k as usize] - logs[(n - k) as usize];
    let split = |in_a: u64| {
        (choose(a.total, in_a) + choose(b.total, counted - in_a) - choose(all, counted)).exp()
    };
    let this = split(a.count) * (1.0 + 1e-7);
    let splits = counted.saturating_sub(b.total)..=a.total.min(counted);
    let as_unlikely = splits.map(split).filter(|one| *one <= this);
    as_unlikely.sum::<f64>().min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luck_is_fishers_exact_test() {
        let of = |count, total| Of { count, total };
        for (a, b, expected) in [
            (of(0, 5), of(5, 5), 2.0 / 252.0),
            (of(3, 4), of(1, 4), 0.485_714),
            (of(1, 9), of(11, 15), 0.009_422),
            (of(0, 10), of(3, 10), 0.210_526),
            (of(4, 8), of(4, 8), 1.0),
            (of(0, 6), of(0, 9), 1.0),
        ] {
            assert!((luck(a, b) - expected).abs() < 1e-5, "{a:?} {b:?}");
            assert!((luck(b, a) - expected).abs() < 1e-5, "{b:?} {a:?}");
        }
        // Large counts stay numbers.
        let large = luck(of(900, 50_000), of(1_200, 50_000));
        assert!(large > 0.0 && large < 1e-6, "{large}");
    }

    #[test]
    fn a_line_between_two_versions_is_unknown() {
        let known = [(3, "1"), (9, "1"), (12, "2")];
        let known = known.map(|(line, version)| (line, version.to_string()));
        let versions = Versions::AtLines(known.to_vec());
        let at = |line| versions.at(line, None).to_string();
        assert_eq!(
            [1, 3, 5, 9, 10, 12, 99].map(at),
            ["1", "1", "1", "1", UNKNOWN, "2", "2"]
        );
    }

    #[test]
    fn the_method_says_the_limits_in_use() {
        let method = method().join(" ");
        assert!(method.contains(&format!("Under {ENOUGH} sessions")));
        assert!(method.contains(&format!("under {}%", LUCK * 100.0)));
    }
}
