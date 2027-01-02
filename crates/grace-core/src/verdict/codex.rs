//! What a Codex chat shows about a break. Its file holds everything the model
//! had been given, so the evidence is all of that, up to the moment the model
//! asked for the call that broke the rule.

use super::{BreakPoint, Broke, Citation, Confidence, Decided, Found, Judge, VerdictKind};
use crate::adapters::codex::agents_md::{self, AgentsMd};
use crate::adapters::codex::context::{self, Given, Kind, Part};
use crate::adapters::codex::messages;
use crate::evidence;
use crate::manifest::{Absent, ContextChange, Status, classify, file_name};
use anyhow::{Result, anyhow};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};

/// Where the model had the rule.
#[derive(Clone, Copy)]
enum Place {
    AgentsMd,
    /// An index into [`Given::parts`].
    Part(usize),
}

pub(super) fn found(judge: &Judge, at: &BreakPoint) -> Result<Found> {
    let asked = asked_at(judge, at)?;
    let changes = judge.changes.iter().filter(|c| c.line_no < asked);
    let changes: Vec<&ContextChange> = changes.collect();

    let given = given_at(judge, asked)?;
    let given = given.ok_or_else(|| anyhow!("line {asked} isn't there any more"))?;
    let evidence = Evidence { judge, given };
    let mut chats = evidence.chats();

    let id = &judge.rule.id;
    let holds = holding(judge, &evidence.given);
    let mut status = holds.map_or(Status::Lost, |(status, _)| status);
    let mut citations = Vec::new();
    let mut confidence = Confidence::High;
    let mut confidence_reasons = vec![format!(
        "Everything Codex received before the break is on record, up to line {}.",
        asked - 1
    )];
    let mut conflict = None;
    let gone = if let Some(missing) = evidence.given.missing
        && status != Status::Reached
    {
        status = Status::NotOnRecord;
        confidence = Confidence::Low;
        confidence_reasons =
            vec!["Part of what Codex received before the break isn't on record.".to_string()];
        let clause = format!(
            "Grace can't tell whether {id} reached it. {}",
            missing.why()
        );
        Some((VerdictKind::NotOnRecord, None, clause))
    } else if let Some((status, place)) = holds {
        let what = evidence.holds_rule(status, place);
        citations.push(evidence.cite(what, spot(&evidence.given, place))?);
        if status == Status::CutShort {
            Some(evidence.cut_short(place))
        } else {
            conflict = evidence.overriding()?;
            None
        }
    } else {
        if evidence.given.sealed {
            confidence = Confidence::Medium;
            confidence_reasons.push(format!(
                "Codex's own summary of the earlier chat is encrypted, so Grace can't look for {id} in it."
            ));
        }
        let held = held_before(judge, &changes)?;
        let lost = changes
            .iter()
            .rev()
            .find_map(|change| Some((change, *held.get(&just_before(change))?)));
        Some(match lost {
            Some((change, was)) => {
                citations.push(evidence.cite(format!("Where {id} last reached it"), was)?);
                citations.push(judge.cite(
                    super::change_what(&change.kind),
                    change.line_no,
                    judge.turn_at(change.event_seq)?,
                ));
                judge.lost_at(change)
            }
            None => {
                let why = evidence.why_not_there(&mut citations, &mut confidence_reasons)?;
                judge.never_had(asked, why, &mut citations, &mut chats)?
            }
        })
    };
    Ok(Found {
        status,
        citations,
        chats,
        stood: None,
        gone,
        conflict,
        confidence,
        confidence_reasons,
    })
}

/// Where the rule was in what the model had for its answer on this line, and
/// the chats that line can be from. `None` when it wasn't there.
pub(super) fn had(
    judge: &Judge,
    answer: u64,
    what: String,
) -> Result<Option<(Citation, Vec<String>)>> {
    let Some(given) = given_at(judge, answer)? else {
        return Ok(None);
    };
    let Some((Status::Reached | Status::Changed, place)) = holding(judge, &given) else {
        return Ok(None);
    };
    let evidence = Evidence { judge, given };
    let cited = evidence.cite(what, spot(&evidence.given, place))?;
    Ok(Some((cited, evidence.chats())))
}

/// All that the model had been given before this line.
fn given_at(judge: &Judge, line: u64) -> Result<Option<Given>> {
    let mut last = None;
    let look = &mut |_, given: &Given| last = Some(given.clone());
    let lines = BTreeSet::from([line]);
    context::given_before(judge.store, judge.session_ref, &lines, look)?;
    Ok(last)
}

/// Where the rule was before each of these changes, by [`just_before`]. A look
/// at each takes a while in a long chat, so it's only for a rule that's gone.
fn held_before(judge: &Judge, changes: &[&ContextChange]) -> Result<HashMap<u64, Spot>> {
    let mut held = HashMap::new();
    let look = &mut |line: u64, given: &Given| {
        if let Some((_, place)) = holding(judge, given) {
            held.insert(line, spot(given, place));
        }
    };
    let lines = changes.iter().map(|change| just_before(change)).collect();
    context::given_before(judge.store, judge.session_ref, &lines, look)?;
    Ok(held)
}

/// The line where the model asked for the call that broke the rule: its
/// record can come later. For a flagged turn, its last answer in there.
fn asked_at(judge: &Judge, at: &BreakPoint) -> Result<u64> {
    if matches!(at.broke, Broke::Flag { .. } | Broke::Report { .. }) {
        let mut answers = judge.requests.iter().map(|answer| answer.line_no);
        let last = answers.rfind(|line| *line <= at.line_no);
        return Ok(last.unwrap_or(at.line_no + 1));
    }
    let detail: Option<String> = judge
        .store
        .conn()
        .query_row(
            "SELECT detail FROM events WHERE session_ref = ?1 AND seq = ?2",
            params![judge.session_ref, at.seq as i64],
            |row| row.get(0),
        )
        .optional()?;
    let detail: Value = serde_json::from_str(&detail.unwrap_or_default()).unwrap_or(Value::Null);
    Ok(detail["asked"].as_u64().unwrap_or(at.line_no))
}

/// What was given before this line is what the model had before the change. A
/// fork's own line is what gives it the first chat.
fn just_before(change: &ContextChange) -> u64 {
    match change.kind.as_str() {
        "resume" => change.line_no + 1,
        _ => change.line_no,
    }
}

/// How the model had the rule, and where: in AGENTS.md if it's there, or else
/// in the latest message or answer with it.
fn holding(judge: &Judge, given: &Given) -> Option<(Status, Place)> {
    let rule = &judge.rule.text;
    let status = classify(rule, &given.text());
    if status == Status::Lost {
        return None;
    }
    let rules = given.rules.as_ref();
    if rules.is_some_and(|rules| classify(rule, &rules.text) == status) {
        return Some((status, Place::AgentsMd));
    }
    let mut parts = given.parts.iter();
    let part = parts.rposition(|part| classify(rule, &part.text) == status)?;
    Some((status, Place::Part(part)))
}

/// A line in one of the chats. `prompt` says that the person wrote it.
#[derive(Clone, Copy)]
struct Spot {
    chat: usize,
    line_no: u64,
    prompt: bool,
}

fn spot(given: &Given, place: Place) -> Spot {
    match (place, &given.rules) {
        (Place::Part(index), _) => {
            let part = &given.parts[index];
            Spot {
                chat: part.chat,
                line_no: part.line_no,
                prompt: part.kind == Kind::Prompt,
            }
        }
        (Place::AgentsMd, rules) => Spot {
            chat: rules.as_ref().map_or(0, |rules| rules.chat),
            line_no: rules.as_ref().map_or(0, |rules| rules.line_no),
            prompt: false,
        },
    }
}

/// Everything the model had been given at the break.
struct Evidence<'j> {
    judge: &'j Judge<'j>,
    given: Given,
}

impl Evidence<'_> {
    /// The chat, and the ones it continues.
    fn chats(&self) -> Vec<String> {
        let chats = self.given.chats.iter();
        chats.map(|chat| chat.session_id.clone()).collect()
    }

    fn cite(&self, what: impl Into<String>, spot: Spot) -> Result<Citation> {
        let chat = &self.given.chats[spot.chat];
        Ok(Citation {
            what: what.into(),
            file: file_name(&chat.file.to_string_lossy()).to_string(),
            session_id: chat.session_id.clone(),
            line: spot.line_no,
            turn: self.turn(chat.session_ref, spot)?,
        })
    }

    /// The turn a line belongs to. A prompt's own event comes just after it.
    fn turn(&self, session_ref: i64, spot: Spot) -> Result<Option<u32>> {
        let query = match spot.prompt {
            true => {
                "SELECT turn FROM events WHERE session_ref = ?1 AND line_no >= ?2
                 AND kind = 'user_message' ORDER BY line_no LIMIT 1"
            }
            false => {
                "SELECT turn FROM events WHERE session_ref = ?1 AND line_no <= ?2
                 AND turn IS NOT NULL ORDER BY line_no DESC, seq DESC LIMIT 1"
            }
        };
        let line = i64::try_from(spot.line_no).unwrap_or(i64::MAX);
        let turn: Option<Option<i64>> = self
            .judge
            .store
            .conn()
            .query_row(query, params![session_ref, line], |row| row.get(0))
            .optional()?;
        Ok(turn.flatten().and_then(|turn| u32::try_from(turn).ok()))
    }

    /// What the line that holds the rule shows.
    fn holds_rule(&self, status: Status, place: Place) -> String {
        let id = &self.judge.rule.id;
        match (place, status) {
            (Place::AgentsMd, Status::CutShort) => "AGENTS.md, cut short".to_string(),
            (Place::AgentsMd, _) => "AGENTS.md loaded".to_string(),
            (Place::Part(index), _) => match self.given.parts[index].kind {
                Kind::Prompt => format!("The user message with {id}"),
                Kind::Added => format!("The injected message with {id}"),
                Kind::Output => format!("The tool result with {id}"),
            },
        }
    }

    fn cut_short(&self, place: Place) -> Decided {
        match (place, &self.given.rules) {
            (Place::Part(index), _) => {
                let part = &self.given.parts[index];
                self.judge.stopped_in("what it received", &part.text)
            }
            (Place::AgentsMd, rules) => {
                let text = rules.as_ref().map_or("", |rules| rules.text.as_str());
                self.judge.stopped_in("AGENTS.md", text)
            }
        }
    }

    /// Why the rule never was in what the model had: the reason, and how a
    /// sentence ends with it. The model's own AGENTS.md says that it wasn't;
    /// for why, there are only the project's files.
    fn why_not_there(
        &self,
        citations: &mut Vec<Citation>,
        confidence_reasons: &mut Vec<String>,
    ) -> Result<(&'static str, String)> {
        let (judge, id) = (self.judge, &self.judge.rule.id);
        let loaded = self.given.rules.is_some();
        if loaded {
            let what = format!("AGENTS.md loaded without {id}");
            citations.push(self.cite(what, spot(&self.given, Place::AgentsMd))?);
        }
        let file = evidence::source_file(judge.store, judge.session_ref)?;
        let files = AgentsMd::find(agents_md::home_of(&file), judge.project, None);
        if let Some(why) = files.why_not(&judge.rule.text, loaded) {
            confidence_reasons.push(
                "Why it wasn't there comes from the project's files as they are now.".to_string(),
            );
            return Ok((why.reason(), why.because(id)));
        }
        let absent = Absent::of(|name| loaded && name == "AGENTS.md", judge.project);
        Ok((absent.reason(), absent.because(id)))
    }

    /// The latest prompt, answer of a tool, or AGENTS.md that asks for what
    /// the rule forbids, and how the sentence names it. What Codex adds itself
    /// doesn't count: it can name commands without asking for them.
    fn overriding(&self) -> Result<Option<(Citation, String)>> {
        let judge = self.judge;
        let Some(compiled) = judge.forbids() else {
            return Ok(None);
        };
        let asks = |text: &str| judge.asks_for_it(&compiled, text);
        let part_asks = |part: &Part| match part.kind {
            Kind::Prompt => asks(messages::words(&part.text)),
            Kind::Added => false,
            Kind::Output => asks(&part.text),
        };
        let parts = &self.given.parts;
        let part = parts.iter().rposition(part_asks);
        let rules = self.given.rules.as_ref();
        let rules = rules.filter(|rules| part.is_none_or(|part| part < rules.after));
        let place = match (rules.is_some_and(|rules| asks(&rules.text)), part) {
            (true, _) => Place::AgentsMd,
            (false, Some(part)) => Place::Part(part),
            (false, None) => return Ok(None),
        };
        let id = &judge.rule.id;
        let spot = spot(&self.given, place);
        let line = match spot.chat {
            0 => format!("line {}", spot.line_no),
            _ => format!("line {} of the chat it continues", spot.line_no),
        };
        let (what, source) = match place {
            Place::AgentsMd => (
                format!("AGENTS.md, which contradicted {id}"),
                format!("AGENTS.md, loaded on {line},"),
            ),
            Place::Part(_) if spot.prompt => (
                format!("The user message that contradicted {id}"),
                format!("a user message on {line}"),
            ),
            Place::Part(_) => (
                format!("The tool result that contradicted {id}"),
                format!("a tool result on {line}"),
            ),
        };
        Ok(Some((self.cite(what, spot)?, source)))
    }
}
