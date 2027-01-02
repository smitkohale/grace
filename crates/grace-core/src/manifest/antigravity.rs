//! The delivery check for Antigravity. Its database keeps one request whole,
//! the last one, so that's the only proof there is: a rule arrived when its
//! own words are in there. What a chat's earlier parts had isn't on record.

use super::{Check, Cleaned, Delivery, Manifest, Status, context_changes};
use crate::adapters::antigravity::chat::{self, Request};
use crate::adapters::antigravity::rules::RuleFiles;
use crate::evidence::{self, RequestRef};
use crate::keep::Rule;
use crate::store::Store;
use anyhow::Result;
use std::path::Path;
use std::sync::PoisonError;

pub(crate) const NOT_KEPT: &str = "Antigravity keeps only the last request it sent its model, so what came before that isn't on record.";

/// The request on record, and the answer that came of it. `None` when it can't
/// be told which answer that is.
pub(crate) fn on_record(
    store: &Store,
    session_ref: i64,
    answers: &[RequestRef],
) -> Result<Option<(RequestRef, Request)>> {
    let file = evidence::source_file(store, session_ref)?;
    let chat = chat::shared(&file)?;
    let chat = chat.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(chat.request().and_then(|request| {
        let mut answers = answers.iter();
        let answer = answers.find(|answer| request.steps.contains(&answer.line_no))?;
        Some((answer.clone(), request))
    }))
}

/// The session's context changes, or only this one. A change is checked with
/// the request on record when that came after it, and before the next one.
pub(super) fn check_changes(
    store: &Store,
    session_ref: i64,
    rules: &[Rule],
    only: Option<i64>,
) -> Result<Vec<Check>> {
    let changes = context_changes(store, session_ref)?;
    let answers = evidence::requests(store, session_ref)?;
    let recorded = on_record(store, session_ref, &answers)?;
    let mut checks = Vec::new();
    for (i, change) in changes.iter().enumerate() {
        if only.is_some_and(|only| only != change.idx) {
            continue;
        }
        let until = changes.get(i + 1).map_or(u64::MAX, |next| next.event_seq);
        let after = |answer: &&RequestRef| (change.event_seq..until).contains(&answer.seq);
        let proof = recorded.as_ref().filter(|(answer, _)| after(&answer));
        let request = match proof {
            Some((answer, _)) => Some(answer),
            None => answers.iter().find(after),
        };
        let text = proof.map(|(_, request)| request.told());
        let received = text.as_deref().map(Cleaned::new);
        let delivery = |rule: &Rule, line_no| Delivery {
            rule_id: rule.id.clone(),
            rule_text: rule.text.clone(),
            pinned: rule.pinned,
            status: received
                .as_ref()
                .map_or(Status::NotOnRecord, |all| all.classify(&rule.text)),
            line_no,
        };
        checks.push(Check {
            boundary_idx: change.idx,
            kind: change.kind.clone(),
            line_no: change.line_no,
            request_line: request.map(|request| request.line_no),
            files_loaded: Vec::new(),
            deliveries: request.map_or_else(Vec::new, |request| {
                let line = request.line_no;
                rules.iter().map(|rule| delivery(rule, line)).collect()
            }),
            missing: (request.is_some() && proof.is_none()).then(|| NOT_KEPT.to_string()),
        });
    }
    Ok(checks)
}

pub(super) fn check_session(
    store: &Store,
    session_ref: i64,
    rules: &[Rule],
    project: Option<&Path>,
) -> Result<Manifest> {
    let checks = check_changes(store, session_ref, rules, None)?;
    let file = evidence::source_file(store, session_ref)?;
    let last = checks.iter().rfind(|check| check.request_line.is_some());
    let mut absent = last
        .into_iter()
        .flat_map(|check| &check.deliveries)
        .filter(|one| !matches!(one.status, Status::Reached | Status::NotOnRecord))
        .peekable();
    let kept_out = project
        .filter(|_| absent.peek().is_some())
        .and_then(|project| {
            let files = RuleFiles::find(home_of(&file), project, None);
            absent.find_map(|one| files.why_not(&one.rule_text).advice(&one.rule_id))
        });
    Ok(Manifest {
        session_ref,
        checks,
        shadowing: kept_out,
    })
}

/// `~/.gemini`, above a chat's file.
pub(crate) fn home_of(file: &Path) -> Option<&Path> {
    let is_product = |folder: &&Path| {
        let name = folder.file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| crate::adapters::antigravity::PRODUCTS.contains(&name))
    };
    file.ancestors().find(is_product)?.parent()
}
