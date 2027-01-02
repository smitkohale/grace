//! What Antigravity's chat shows about a break. It keeps only the last request
//! it sent its model. When that's the one behind the call that broke the rule,
//! all of the evidence is there; for an earlier call, none of it is.

use super::{BreakPoint, Broke, Confidence, Found, Judge, VerdictKind};
use crate::adapters::antigravity::rules::RuleFiles;
use crate::evidence::{self, RequestRef};
use crate::manifest::antigravity::{NOT_KEPT, home_of, on_record};
use crate::manifest::{ContextChange, Status, classify};
use anyhow::Result;

pub(super) fn found(judge: &Judge, at: &BreakPoint) -> Result<Found> {
    let id = &judge.rule.id;
    let mut found = Found {
        status: Status::NotOnRecord,
        citations: Vec::new(),
        chats: Vec::new(),
        stood: None,
        gone: None,
        conflict: None,
        confidence: Confidence::High,
        confidence_reasons: Vec::new(),
    };
    let Some(answer) = answer_at(judge, at) else {
        return Ok(unknown(found, id));
    };
    let recorded = on_record(judge.store, judge.session_ref, &judge.requests)?;
    let behind = recorded.filter(|(_, request)| request.steps.contains(&answer.line_no));
    let Some((_, request)) = behind else {
        return Ok(unknown(found, id));
    };
    found.status = classify(&judge.rule.text, &request.text());
    found.confidence_reasons.push(format!(
        "What Antigravity sent its model for step {} is on record.",
        answer.line_no
    ));
    if answer.line_no != at.line_no {
        // At the break itself, one line can't say both.
        found.citations.push(judge.cite(
            "What Antigravity sent the model before it",
            answer.line_no,
            judge.turn_at(answer.seq)?,
        ));
    }
    match found.status {
        Status::Reached | Status::Changed => {
            let changes = judge.changes.iter().rev();
            let current = changes.clone().find(|change| change.event_seq <= at.seq);
            let start = current.map_or(0, |change| change.event_seq);
            found.conflict = judge.overriding(start..at.seq)?;
        }
        Status::CutShort => {
            found.gone = Some(judge.stopped_in("what it received", &request.text()));
        }
        Status::Lost | Status::NotOnRecord => {
            let shrank = |change: &&ContextChange| {
                change.kind == "compaction" && change.event_seq <= answer.seq
            };
            if let Some(change) = judge.changes.iter().rev().find(shrank) {
                found.confidence = Confidence::Medium;
                found.gone = Some((
                    VerdictKind::NotOnRecord,
                    None,
                    format!(
                        "{id} wasn't in what it received. Antigravity doesn't keep what it sent before the compaction on step {}, so Grace can't tell whether {id} was lost there.",
                        change.line_no
                    ),
                ));
                return Ok(found);
            }
            let earlier = judge
                .requests
                .first()
                .is_some_and(|first| first.seq < answer.seq);
            if earlier {
                found.confidence = Confidence::Medium;
                found.confidence_reasons.push(NOT_KEPT.to_string());
            }
            let file = evidence::source_file(judge.store, judge.session_ref)?;
            let files = RuleFiles::find(home_of(&file), judge.project, None);
            let why = files.why_not(&judge.rule.text);
            found.confidence_reasons.push(
                "Why it wasn't there comes from the project's files as they are now.".to_string(),
            );
            let why = (why.reason(), why.because(id));
            let (citations, chats) = (&mut found.citations, &mut found.chats);
            found.gone = Some(judge.never_had(at.line_no, why, citations, chats)?);
        }
    }
    Ok(found)
}

fn unknown(mut found: Found, id: &str) -> Found {
    found.confidence = Confidence::Low;
    found.confidence_reasons =
        vec!["What Antigravity sent its model before the break isn't on record.".to_string()];
    let clause = format!("Grace can't tell whether {id} reached it. {NOT_KEPT}");
    found.gone = Some((VerdictKind::NotOnRecord, None, clause));
    found
}

/// The answer that made the call, or the last one in a turn that someone
/// pointed out.
fn answer_at<'j>(judge: &'j Judge, at: &BreakPoint) -> Option<&'j RequestRef> {
    let mut answers = judge.requests.iter();
    match at.broke {
        Broke::Flag { .. } | Broke::Report { .. } => answers.rfind(|one| one.seq <= at.seq),
        _ => answers.find(|one| one.line_no == at.line_no),
    }
}

/// Whether the model had the rule for this answer: its step, when that's still
/// on record.
pub(super) fn had(judge: &Judge, answer: &RequestRef) -> Result<Option<u64>> {
    let recorded = on_record(judge.store, judge.session_ref, &judge.requests)?;
    let had = recorded.filter(|(one, request)| {
        one.line_no == answer.line_no
            && matches!(
                classify(&judge.rule.text, &request.text()),
                Status::Reached | Status::Changed
            )
    });
    Ok(had.map(|(one, _)| one.line_no))
}
