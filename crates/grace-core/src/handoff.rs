//! Hand-offs (spec §8.5): carrying on in another AI from where one left off.
//!
//! The person's first message to the other AI is a note on where they left
//! off. Its last line is a mark, and that's how Grace knows the chat when she
//! reads it.

use crate::adapters::codex::agents_md::AgentsMd;
use crate::connect::{self, PlannedChange};
use crate::discover::DiscoveryEnv;
use crate::fixes::{self, AppliedSwitch, SwitchPlan};
use crate::keep::{self, Keep, Rule};
use crate::manifest::{self, Cleaned, Status};
use crate::open_in::{self, App, Opening};
use crate::resume::{self, Card};
use crate::store::{ProjectRow, Store};
use crate::{ToolId, evidence, listed, timefmt};
use anyhow::{Result, anyhow, bail};
use regex::Regex;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::Path;
use std::sync::LazyLock;

/// What a note's last line says before its mark.
pub(crate) const MARK: &str = "Grace hand-off ";
/// None that can be taken for another one, such as 0 and O.
const DIGITS: &[u8] = b"23456789";
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ";
/// A digit, a letter, a digit and a letter, so that it never spells a word.
const SHAPE: [&[u8]; 4] = [DIGITS, LETTERS, DIGITS, LETTERS];
/// How many there are.
const MARKS: u64 = ((DIGITS.len() * LETTERS.len()) as u64).pow(2);
const ASKED: &str = "Last asked: “";
/// How each line of a note starts (`resume::handoff_note` writes them), and
/// whether it says what the person wants.
const LINES: [(&str, bool); 11] = [
    ("Please carry on with my work in ", true),
    ("Last session: ", false),
    (ASKED, true),
    ("In progress: ", true),
    ("To do: ", true),
    ("My own to-dos: ", true),
    ("Files changed: ", false),
    ("Open problems, rules an AI broke: ", false),
    ("Uncommitted: ", false),
    ("Next step: ", true),
    (MARK, false),
];
/// What Claude Code's app puts around text that was pasted.
const PASTED_END: &str = "</pasted_content>";
static PASTED: LazyLock<Regex> = LazyLock::new(|| Regex::new("</?pasted_content[^>]*>").unwrap());

/// A rule or decision of the project, when its work was handed over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carried {
    pub id: String,
    pub text: String,
    /// It was in what the other AI loads when a chat starts. The person was
    /// shown the ones that weren't, and went on without them.
    pub loads: bool,
}

/// What it takes to carry on in another AI, before anything is written or
/// opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    /// Where the person left off.
    pub from: ToolId,
    pub to: ToolId,
    /// The app Grace opens. Without one, the person starts the chat.
    pub app: Option<App>,
    pub rules: Vec<Carried>,
    pub decisions: Vec<Carried>,
    /// What brings along those that wouldn't load.
    pub changes: Vec<PlannedChange>,
    /// What keeps some out that only the person can change.
    pub advice: Option<String>,
}

/// A note Grace wrote, and what was to come with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Handoff {
    pub mark: String,
    pub project_path: String,
    pub from_tool: ToolId,
    pub from_session_id: String,
    pub to_tool: ToolId,
    pub created_at: String,
    pub note: String,
    pub rules: Vec<Carried>,
    pub decisions: Vec<Carried>,
}

/// A hand-off that waits for the person to send the note.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Started {
    pub handoff: Handoff,
    /// What was changed to bring the rules along.
    pub made: AppliedSwitch,
}

/// A chat with a note in it, and what the AI got there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Arrival {
    pub session_ref: i64,
    pub tool: ToolId,
    /// The line with the note.
    pub line_no: u64,
    /// The chat's folder, when that isn't the project's.
    pub elsewhere: Option<String>,
    pub note: NoteArrived,
    pub rules: Vec<Arrived>,
    pub decisions: Vec<Arrived>,
}

impl Arrival {
    /// Whether this rule would have loaded, and then wasn't there.
    pub fn lost(&self, rule: &Rule) -> bool {
        self.rules.iter().any(|one| {
            let same = one.carried.id == rule.id && one.carried.text == rule.text;
            same && one.carried.loads && one.status == Some(Status::Lost)
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Arrived {
    #[serde(flatten)]
    pub carried: Carried,
    /// `None` until the AI has answered.
    pub status: Option<Status>,
}

/// What it takes to carry on in `to`, from the project's last session, or its
/// last one with `from`.
pub fn plan(
    store: &Store,
    env: &DiscoveryEnv,
    project: &ProjectRow,
    to: ToolId,
    from: Option<ToolId>,
) -> Result<Plan> {
    Ok(prepare(store, env, project, to, from)?.1)
}

/// The plan, and the card that the note is written from.
fn prepare(
    store: &Store,
    env: &DiscoveryEnv,
    project: &ProjectRow,
    to: ToolId,
    from: Option<ToolId>,
) -> Result<(Card, Plan)> {
    if !matches!(to, ToolId::ClaudeCode | ToolId::Codex) {
        bail!(
            "Grace can't carry on in {} yet, only in Claude Code or Codex.",
            to.display_name()
        );
    }
    let Some(card) = resume::card_from(store, project.id, from)? else {
        let tool = from.map_or(String::new(), |from| format!("{} ", from.display_name()));
        bail!(
            "There's no {tool}session in {} yet, so there's nothing to carry on from.",
            project.name
        );
    };
    if card.last_session.tool == to {
        bail!(
            "You left off in {} already. Open your last session there to carry on.",
            to.display_name()
        );
    }

    let folder = Path::new(&project.path);
    if !folder.is_dir() {
        bail!(
            "{}'s folder isn't at {} any more, so there's nowhere to carry on.",
            project.name,
            project.path
        );
    }
    let (rules, decisions) = carried(folder, &Loaded::find(to, env, folder, &[]))?;
    let mut left_behind = rules.iter().chain(&decisions).filter(|one| !one.loads);
    let left_behind: Vec<&Carried> = left_behind.by_ref().collect();
    let (changes, advice) = match left_behind.is_empty() {
        true => (Vec::new(), None),
        false => bring_along(to, env, folder, &left_behind),
    };
    let plan = Plan {
        from: card.last_session.tool,
        to,
        app: open_in::find(to, env).map(|found| found.app),
        rules,
        decisions,
        changes,
        advice,
    };
    Ok((card, plan))
}

/// What Grace would change so that these load too, and what keeps some out
/// that only the person can change.
fn bring_along(
    to: ToolId,
    env: &DiscoveryEnv,
    folder: &Path,
    left_behind: &[&Carried],
) -> (Vec<PlannedChange>, Option<String>) {
    let mut changes = match connect::planned(folder) {
        Ok(changes) => changes,
        Err(err) => return (Vec::new(), Some(err.to_string())),
    };
    // CLAUDE.md is no use to Codex.
    changes.retain(|change| to != ToolId::Codex || change.file == "AGENTS.md");
    for change in &mut changes {
        change.optional = false;
    }
    let after = Loaded::find(to, env, folder, &changes);
    let mut left_behind = left_behind.iter().copied();
    let kept_out: Vec<&Carried> = left_behind.clone().filter(|one| !after.has(one)).collect();
    if !left_behind.any(|one| after.has(one)) {
        changes.clear();
    }
    let advice = after.advice(&kept_out);
    (changes, advice)
}

/// The project's rules and decisions, and whether each would load.
fn carried(folder: &Path, loaded: &Loaded) -> Result<(Vec<Carried>, Vec<Carried>)> {
    let Some(keep) = Keep::load(folder)? else {
        return Ok((Vec::new(), Vec::new()));
    };
    let one = |id: String, text: String| {
        let mut one = Carried {
            id,
            text,
            loads: false,
        };
        one.loads = loaded.has(&one);
        one
    };
    let rules = keep.rules()?.into_iter();
    let decisions = keep.decisions()?.into_iter();
    Ok((
        rules.map(|rule| one(rule.id, rule.text)).collect(),
        decisions.map(|made| one(made.id, made.text)).collect(),
    ))
}

/// What an AI loads by itself when a chat starts in a folder.
enum Loaded {
    ClaudeCode(Vec<String>),
    Codex(AgentsMd),
}

impl Loaded {
    /// `changes` count as made.
    fn find(to: ToolId, env: &DiscoveryEnv, folder: &Path, changes: &[PlannedChange]) -> Loaded {
        let planned = |name: &str| {
            let change = changes.iter().find(|change| change.file == name)?;
            Some(change.after.clone())
        };
        if to == ToolId::Codex {
            let agents = planned("AGENTS.md");
            let files = AgentsMd::find(Some(&env.codex_home), folder, agents.as_deref());
            return Loaded::Codex(files);
        }
        let file =
            |name: &str| planned(name).or_else(|| fs::read_to_string(folder.join(name)).ok());
        let mut files = Vec::from_iter(file("CLAUDE.md"));
        let imports = |text: &String| keep::with_agents_import(text).is_none();
        if files.iter().all(imports) {
            files.extend(file("AGENTS.md"));
        }
        Loaded::ClaudeCode(files)
    }

    fn has(&self, one: &Carried) -> bool {
        match self {
            Loaded::ClaudeCode(files) => files
                .iter()
                .any(|file| manifest::holds_rule(&one.text, file)),
            Loaded::Codex(files) => files.loads(&one.text),
        }
    }

    /// What keeps these out, and what the person can do about it.
    fn advice(&self, kept_out: &[&Carried]) -> Option<String> {
        let Loaded::Codex(files) = self else {
            return None;
        };
        let why = |one: &Carried| files.why_not(&one.text, false);
        let (first, rest) = kept_out.split_first()?;
        let reason = why(first)?;
        let mut advice = reason.remedy(&first.id)?;
        let same = rest.iter().filter(|one| why(one) == Some(reason));
        let same: Vec<&str> = same.map(|one| one.id.as_str()).collect();
        if reason.names_the_rule() && !same.is_empty() {
            advice += &format!(" The same goes for {}.", listed(&same));
        }
        Some(advice)
    }
}

/// Writes the note, and brings the rules along if `add_rules` says so. Nothing
/// is opened yet.
pub fn start(
    store: &mut Store,
    env: &DiscoveryEnv,
    project: &ProjectRow,
    to: ToolId,
    from: Option<ToolId>,
    add_rules: bool,
    now_ms: i64,
) -> Result<Started> {
    let (mut card, mut plan) = prepare(store, env, project, to, from)?;
    if !add_rules {
        plan.changes.clear();
    }
    let changes = SwitchPlan {
        on: true,
        summary: format!("Put your rules where {} loads them.", to.display_name()),
        changes: plan.changes,
    };
    let made = fixes::apply_switch(store, &env.grace_home, None, &project.path, changes, &[])?;

    let folder = Path::new(&project.path);
    let (rules, decisions) = carried(folder, &Loaded::find(to, env, folder, &[]))?;
    resume::with_uncommitted(&mut card, resume::uncommitted(folder));
    let handoff = Handoff {
        mark: String::new(),
        project_path: project.path.clone(),
        from_tool: plan.from,
        from_session_id: card.last_session.session_id.clone(),
        to_tool: to,
        created_at: timefmt::format_rfc3339_ms(now_ms),
        note: String::new(),
        rules,
        decisions,
    };
    let handoff = save(store, handoff, |mark| {
        resume::handoff_note(&card, now_ms, mark)
    })?;
    Ok(Started { handoff, made })
}

/// Saves a hand-off with a mark that no other one has, and the note that
/// `note` writes with it.
fn save(store: &Store, mut handoff: Handoff, note: impl Fn(&str) -> String) -> Result<Handoff> {
    let mut taken = store
        .conn()
        .prepare("SELECT 1 FROM handoffs WHERE mark = ?1")?;
    // No two of these hash alike, and their keys are random.
    let first = RandomState::new().hash_one(MARK);
    for next in 0..MARKS {
        handoff.mark = nth_mark(first.wrapping_add(next));
        if taken.exists([&handoff.mark])? {
            continue;
        }
        handoff.note = note(&handoff.mark);
        let saved = store.conn().execute(
            "INSERT INTO handoffs
                 (mark, project_path, from_tool, from_session_id, to_tool, created_at, note, rules, decisions)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (mark) DO NOTHING",
            params![
                handoff.mark,
                handoff.project_path,
                handoff.from_tool.as_str(),
                handoff.from_session_id,
                handoff.to_tool.as_str(),
                handoff.created_at,
                handoff.note,
                serde_json::to_string(&handoff.rules)?,
                serde_json::to_string(&handoff.decisions)?,
            ],
        )?;
        if saved == 1 {
            return Ok(handoff);
        }
    }
    bail!("Grace has used every mark she has for a hand-off.")
}

/// How to open the other AI's app with the note. Without one, the person
/// starts the chat.
pub fn opening(env: &DiscoveryEnv, handoff: &Handoff) -> Option<Opening> {
    let found = open_in::find(handoff.to_tool, env)?;
    Some(found.opening(&handoff.note, Path::new(&handoff.project_path)))
}

/// The hand-off with this mark, if Grace wrote its note on this computer.
pub fn get(store: &Store, mark: &str) -> Result<Option<Handoff>> {
    let row = store
        .conn()
        .query_row(
            "SELECT project_path, from_tool, from_session_id, to_tool, created_at, note, rules, decisions
             FROM handoffs WHERE mark = ?1",
            [mark],
            |row| {
                let mut text = [const { String::new() }; 8];
                for (index, text) in text.iter_mut().enumerate() {
                    *text = row.get(index)?;
                }
                Ok(text)
            },
        )
        .optional()?;
    let Some(
        [
            project_path,
            from,
            from_session_id,
            to,
            created_at,
            note,
            rules,
            decisions,
        ],
    ) = row
    else {
        return Ok(None);
    };
    let tool = |name: &str| ToolId::parse(name).ok_or_else(|| anyhow!("unknown tool {name:?}"));
    Ok(Some(Handoff {
        mark: mark.to_string(),
        project_path,
        from_tool: tool(&from)?,
        from_session_id,
        to_tool: tool(&to)?,
        created_at,
        note,
        rules: serde_json::from_str(&rules)?,
        decisions: serde_json::from_str(&decisions)?,
    }))
}

/// The chats that the note was sent in, the first one first: none yet, one, or
/// more. One whose file can't be read any more is left out.
pub fn arrivals(store: &Store, handoff: &Handoff) -> Result<Vec<Arrival>> {
    // The first time in each chat.
    let mut statement = store.conn().prepare_cached(
        "SELECT b.session_ref, MIN(b.idx), b.line_no, s.tool, p.path
         FROM boundaries b JOIN latest_sessions s ON s.id = b.session_ref
         LEFT JOIN projects p ON p.id = s.project_id
         WHERE b.kind = 'handoff' AND json_extract(b.detail, '$.mark') = ?1
         GROUP BY b.session_ref ORDER BY b.ts, b.session_ref",
    )?;
    let sent = statement.query_map([&handoff.mark], |row| {
        Ok(Sent {
            session_ref: row.get(0)?,
            idx: row.get(1)?,
            line_no: row.get::<_, i64>(2)? as u64,
            tool: row.get(3)?,
            project: row.get(4)?,
        })
    })?;
    let mut arrivals = Vec::new();
    for sent in sent {
        let sent = sent?;
        let Ok(message) = message_at(store, &sent) else {
            continue;
        };
        let Some(tool) = ToolId::parse(&sent.tool) else {
            continue;
        };
        let all = || handoff.rules.iter().chain(&handoff.decisions);
        let rules: Vec<Rule> = all().map(Carried::as_rule).collect();
        let check = manifest::check_change(store, sent.session_ref, &rules, sent.idx)?;
        let mut statuses = check.into_iter().flat_map(|check| check.deliveries);
        let mut arrived = all().map(|one| Arrived {
            carried: one.clone(),
            status: statuses.next().map(|delivery| delivery.status),
        });
        arrivals.push(Arrival {
            session_ref: sent.session_ref,
            tool,
            line_no: sent.line_no,
            elsewhere: sent.project.filter(|path| *path != handoff.project_path),
            note: how_much_of(&handoff.note, &message),
            rules: arrived.by_ref().take(handoff.rules.len()).collect(),
            decisions: arrived.collect(),
        });
    }
    Ok(arrivals)
}

/// Whether this context change came with a note that Grace wrote on this
/// computer.
pub(crate) fn is_known(store: &Store, session_ref: i64, boundary_idx: i64) -> Result<bool> {
    let mut statement = store.conn().prepare_cached(
        "SELECT 1 FROM boundaries b JOIN handoffs h ON h.mark = json_extract(b.detail, '$.mark')
         WHERE b.session_ref = ?1 AND b.idx = ?2",
    )?;
    Ok(statement.exists([session_ref, boundary_idx])?)
}

/// The hand-offs whose chats hold more than at the last look for lost rules,
/// and how much that is. Those the person was told about are left out.
pub(crate) fn to_check(store: &Store) -> Result<Vec<(String, i64)>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT h.mark, SUM(s.file_size) AS size
         FROM handoffs h
         JOIN boundaries b ON b.kind = 'handoff' AND json_extract(b.detail, '$.mark') = h.mark
         JOIN latest_sessions s ON s.id = b.session_ref
         WHERE h.alerted_at IS NULL
         GROUP BY h.mark HAVING size IS NOT h.checked_size
         ORDER BY h.created_at, h.mark",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

pub(crate) fn checked(store: &Store, mark: &str, size: i64, alerted: bool) -> Result<()> {
    let at = alerted.then(timefmt::now_rfc3339);
    store.conn().execute(
        "UPDATE handoffs SET checked_size = ?2, alerted_at = ?3 WHERE mark = ?1",
        params![mark, size, at],
    )?;
    Ok(())
}

/// A note in a chat.
struct Sent {
    session_ref: i64,
    idx: i64,
    line_no: u64,
    tool: String,
    project: Option<String>,
}

/// The whole message that a note came in.
fn message_at(store: &Store, sent: &Sent) -> Result<String> {
    let offset: i64 = store.conn().query_row(
        "SELECT json_extract(detail, '$.offset') FROM events
         WHERE session_ref = ?1 AND line_no = ?2 AND kind = 'user_message'",
        params![sent.session_ref, sent.line_no as i64],
        |row| row.get(0),
    )?;
    let entry = evidence::entry_at(store, sent.session_ref, offset as u64)?;
    Ok(evidence::user_text(&entry))
}

impl Carried {
    fn as_rule(&self) -> Rule {
        Rule {
            id: self.id.clone(),
            text: self.text.clone(),
            pinned: false,
            applies_to: Vec::new(),
            check: None,
        }
    }
}

/// How much of a note arrived.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteArrived {
    /// Every line, word for word. The person can have added some.
    Whole,
    /// Every line, but some say it in other words.
    Edited,
    Part,
}

/// Every mark there is, one for each number, and then again from the start.
fn nth_mark(mut number: u64) -> String {
    let pick = |set: &&[u8]| {
        let sets = set.len() as u64;
        let picked = set[(number % sets) as usize];
        number /= sets;
        char::from(picked)
    };
    SHAPE.iter().map(pick).collect()
}

fn is_mark(text: &str) -> bool {
    let fits = |(byte, set): (u8, &&[u8])| set.contains(&byte);
    text.len() == SHAPE.len() && text.bytes().zip(&SHAPE).all(fits)
}

/// The mark of the note in a message, if it holds one. It ends a line, so
/// that writing about a hand-off doesn't count as one.
pub(crate) fn mark_in(message: &str) -> Option<&str> {
    message.lines().rev().find_map(mark_of)
}

/// Whether a note starts in this text, which can be cut before its mark.
pub(crate) fn starts_in(text: &str) -> bool {
    text.contains(LINES[0].0) || mark_in(text).is_some()
}

/// Whether this line of a note only says how things stand. It can name what a
/// rule forbids, without asking for it.
pub(crate) fn only_tells(line: &str) -> bool {
    LINES
        .iter()
        .any(|(start, wanted)| !wanted && line.starts_with(start))
}

fn mark_of(line: &str) -> Option<&str> {
    let line = line.trim_end();
    let line = line.strip_suffix(PASTED_END).unwrap_or(line);
    let (_, mark) = line.trim_end().rsplit_once(MARK)?;
    is_mark(mark).then_some(mark)
}

/// What a message with a note asks for: the person's own words around the
/// note, or else what the note says they last asked.
pub(crate) fn asked_in(message: &str) -> Option<String> {
    let message = PASTED.replace_all(message, "");
    let lines: Vec<&str> = message.lines().collect();
    let ours = |line: &&str| LINES.iter().any(|(start, _)| line.starts_with(start));
    let first = lines.iter().position(ours)?;
    let last = lines.iter().rposition(|line| mark_of(line).is_some())?;
    // Between the note's lines, only what isn't one of them.
    let own = lines
        .iter()
        .enumerate()
        .filter(|(at, line)| *at < first || *at > last || !ours(line))
        .map(|(_, line)| line.trim());
    let mut words = String::new();
    for line in own {
        if !line.is_empty() || !words.ends_with("\n\n") {
            words += line;
            words += "\n";
        }
    }
    let words = words.trim();
    if !words.is_empty() {
        return Some(words.to_string());
    }
    let asked = message.split_once(ASKED)?.1.lines().next()?;
    // A note can have lost its line breaks.
    let asked = asked
        .strip_suffix('”')
        .or_else(|| Some(asked.split_once('”')?.0))
        .unwrap_or(asked);
    Some(asked.to_string())
}

fn how_much_of(note: &str, message: &str) -> NoteArrived {
    let message = Cleaned::new(message);
    let mut arrived = NoteArrived::Whole;
    for line in note.lines() {
        match message.classify(line) {
            Status::Reached => {}
            Status::Changed => arrived = NoteArrived::Edited,
            _ => return NoteArrived::Part,
        }
    }
    arrived
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const NOTE: &str = "Please carry on with my work in Maple & Moss, from where I left off. Grace wrote this note on 2026-12-17 12:00 UTC.\n\
        Last session: Claude Code, 2026-12-17 08:49 to 10:09 UTC (1 h 20 min), 2 turns.\n\
        Last asked: “Add a price to every item”\n\
        In progress: “Price the teas”. To do: “Price the cakes” (+2 more).\n\
        My own to-dos: “Call the printer”.\n\
        Files changed: menu.md.\n\
        Open problems, rules an AI broke: R1 “Use pnpm, never npm.”.\n\
        Uncommitted: 2 files.\n\
        Next step: carry on with “Price the teas”.\n\
        Grace hand-off 7K2F";

    #[test]
    fn a_mark_is_a_digit_a_letter_a_digit_and_a_letter() {
        assert_eq!(MARKS, 33_856);
        let marks: BTreeSet<String> = (0..MARKS).map(nth_mark).collect();
        assert_eq!(marks.len() as u64, MARKS, "each number has its own");
        assert_eq!(nth_mark(MARKS + 1), nth_mark(1));
        for mark in marks.iter().step_by(500) {
            assert_eq!(mark.len(), 4, "{mark:?}");
            let fits = |(byte, set): (u8, &&[u8])| set.contains(&byte);
            assert!(mark.bytes().zip(SHAPE.iter()).all(fits), "{mark:?}");
            assert_eq!(mark_in(&format!("{MARK}{mark}")), Some(mark.as_str()));
        }
    }

    #[test]
    fn a_mark_ends_a_line_of_the_message() {
        assert_eq!(mark_in(NOTE), Some("7K2F"));
        for sent in [
            "Grace hand-off 7K2F",
            "Fix the header first.\n\nGrace hand-off 7K2F\n",
            "Grace hand-off 7K2F \r\nAnd be quick.",
            // An app can take the line breaks out, or wrap what's pasted.
            "Next step: “Price the teas”. Grace hand-off 7K2F",
            "<pasted_content id=\"a1\">Grace hand-off 7K2F</pasted_content>",
            // With two notes, it goes on from the last one.
            "Grace hand-off 3B4C\nGrace hand-off 7K2F",
        ] {
            assert_eq!(mark_in(sent), Some("7K2F"), "{sent:?}");
        }
        for sent in [
            "",
            "Add a price to every item",
            "What is Grace hand-off 7K2F?",
            "The note ends with “Grace hand-off 7K2F”",
            "Grace hand-off 7K2F didn't work",
            "Grace hand-off 7K2",
            "Grace hand-off 7K2F9",
            "Grace hand-off 7k2f",
            "Grace hand-off 7é2F",
            "Grace hand-off ",
        ] {
            assert_eq!(mark_in(sent), None, "{sent:?}");
        }
    }

    #[test]
    fn a_note_asks_what_the_person_last_asked() {
        assert_eq!(asked_in(NOTE).as_deref(), Some("Add a price to every item"));
        let wrapped = format!("<pasted_content id=\"a1\">\n{NOTE}\n</pasted_content>");
        assert_eq!(
            asked_in(&wrapped).as_deref(),
            Some("Add a price to every item")
        );
        // Only its end, and nothing asked.
        assert_eq!(asked_in("Uncommitted: 2 files.\nGrace hand-off 7K2F"), None);
    }

    #[test]
    fn what_the_person_adds_to_the_note_is_what_they_ask() {
        let sent = format!("Start with the cakes.\n\n{NOTE}\n\nUse whole rupees.\n");
        assert_eq!(
            asked_in(&sent).as_deref(),
            Some("Start with the cakes.\n\nUse whole rupees.")
        );
    }

    #[test]
    fn says_how_much_of_the_note_arrived() {
        assert_eq!(how_much_of(NOTE, NOTE), NoteArrived::Whole);
        // The person's own words, and other line breaks or none, change nothing.
        for sent in [
            format!("Start with the cakes.\n\n{NOTE}\nThanks!"),
            NOTE.replace('\n', "\r\n"),
            NOTE.replace('\n', " "),
        ] {
            assert_eq!(how_much_of(NOTE, &sent), NoteArrived::Whole, "{sent}");
        }
        let edited = NOTE.replace("Add a price to every item", "Add the price to all items");
        assert_eq!(how_much_of(NOTE, &edited), NoteArrived::Edited);
        // Pasted from the middle on, or with a line taken out.
        let (_, end) = NOTE.split_once("My own").unwrap();
        assert_eq!(how_much_of(NOTE, end), NoteArrived::Part);
        let shorter = NOTE.replace("My own to-dos: “Call the printer”.\n", "");
        assert_eq!(how_much_of(NOTE, &shorter), NoteArrived::Part);
        // Edited and cut: there's less of it, so that's what counts.
        assert_eq!(
            how_much_of(NOTE, &edited.replace("Uncommitted: 2 files.\n", "")),
            NoteArrived::Part
        );
    }
}
