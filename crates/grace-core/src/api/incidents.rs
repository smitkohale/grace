//! Problems (M2): the rules that broke, why, the evidence, Fix it and its
//! report, and the turns people flag.

use super::{ApiError, ApiResult, Shared, blocking_api};
use crate::Redactor;
use crate::changes::Change;
use crate::config::Config;
use crate::evidence;
use crate::fixes::{self, AppliedFix, FixChoice, FixPlan};
use crate::incidents::{self, IncidentDetail, IncidentRow};
use crate::redact::truncate_chars;
use crate::saved_tests::{self, Failed};
use crate::store::Store;
use crate::verdict::{Citation, Confidence};
use axum::Json;
use axum::extract::{Path, Query, State};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path as FsPath;

/// The most of one transcript line the evidence view shows.
const EVIDENCE_CHARS: usize = 2_000;
/// How much of a request message the evidence view shows either side of the
/// rule's words.
const EXCERPT_RADIUS: usize = 600;

#[derive(Debug, Deserialize)]
pub(super) struct ListParams {
    /// Only this project's problems.
    project: Option<i64>,
}

pub(super) async fn list(
    State(state): State<Shared>,
    Query(params): Query<ListParams>,
) -> ApiResult<Vec<IncidentRow>> {
    let db = state.db_path();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let folder = match params.project {
            Some(id) => Some(store.project(id)?.ok_or(ApiError::NotFound)?.path),
            None => None,
        };
        Ok(Json(incidents::list(&store, folder.as_deref())?))
    })
    .await
}

/// A problem as its screen shows it: the incident, with what its first break's
/// verdict says.
#[derive(Debug, Serialize)]
pub(super) struct IncidentView {
    #[serde(flatten)]
    detail: IncidentDetail,
    /// The project in the store, while it's there.
    project_id: Option<i64>,
    label: String,
    sentence: String,
    explanation: String,
    confidence: Confidence,
    confidence_reasons: Vec<String>,
    citations: Vec<Citation>,
    /// The test saved with its fix, when that no longer holds.
    failed_test: Option<Failed>,
}

fn view(store: &Store, id: i64) -> Result<IncidentView, ApiError> {
    let detail = incidents::detail(store, id)?.ok_or(ApiError::NotFound)?;
    let project_id = store
        .list_projects()?
        .into_iter()
        .find(|project| project.path == detail.row.project_path)
        .map(|project| project.id);
    let first = detail.breaks.first().map(|first| &first.verdict);
    let failed_test = saved_tests::of(store, &detail.row.project_path, id)?;
    Ok(IncidentView {
        failed_test,
        project_id,
        label: first.map_or_else(
            || detail.row.verdict.label().to_string(),
            |verdict| verdict.label(),
        ),
        sentence: first.map(|v| v.sentence.clone()).unwrap_or_default(),
        explanation: first.map(|v| v.full_explanation()).unwrap_or_default(),
        confidence: first.map_or(Confidence::Low, |v| v.confidence),
        confidence_reasons: first
            .map(|v| v.confidence_reasons.clone())
            .unwrap_or_default(),
        citations: first.map(|v| v.citations.clone()).unwrap_or_default(),
        detail,
    })
}

pub(super) async fn detail(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<IncidentView> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        // As it is now, so the page is right after something was fixed.
        if let Some(problem) = incidents::detail(&store, id)?
            && let Err(err) = state
                .hooks()
                .and_then(|hooks| saved_tests::check(&store, &hooks, &problem.row.project_path))
        {
            eprintln!("Grace couldn't check a saved test: {err:#}");
        }
        view(&store, id).map(Json)
    })
    .await
}

/// The person is fine with what the saved test found.
pub(super) async fn test_is_fine(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<IncidentView> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        if !saved_tests::dismiss(&store, id)? {
            return Err(ApiError::NotFound);
        }
        view(&store, id).map(Json)
    })
    .await
}

/// One transcript line a problem rests on, read now from the person's own
/// transcript and redacted.
#[derive(Debug, Serialize)]
pub(super) struct EvidenceLine {
    /// What the line shows, in plain words.
    label: String,
    /// The transcript's file name.
    file: String,
    line: u64,
    turn: Option<u32>,
    text: String,
}

pub(super) async fn evidence(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Vec<EvidenceLine>> {
    let db = state.db_path();
    let grace_home = state.opts.grace_home.clone();
    blocking_api(move || {
        let store = Store::open(&db)?;
        let detail = incidents::detail(&store, id)?.ok_or(ApiError::NotFound)?;
        let redactor = Redactor::new(Config::load(&grace_home)?.redact_emails);
        Ok(Json(evidence_lines(&store, &detail, &redactor)))
    })
    .await
}

/// Every line the breaks' verdicts cite, once each, in transcript order. The
/// sessions that this one goes on from come first.
fn evidence_lines(
    store: &Store,
    detail: &IncidentDetail,
    redactor: &Redactor,
) -> Vec<EvidenceLine> {
    let mut cited: Vec<(&str, BTreeMap<u64, &Citation>)> = Vec::new();
    for found in &detail.breaks {
        let verdict = &found.verdict;
        for citation in verdict.citations.iter().chain(&verdict.conflict) {
            let known = cited.iter().position(|(id, _)| *id == citation.session_id);
            let known = known.unwrap_or_else(|| {
                cited.push((&citation.session_id, BTreeMap::new()));
                cited.len() - 1
            });
            cited[known].1.entry(citation.line).or_insert(citation);
        }
    }
    cited.sort_by_key(|(id, _)| *id == detail.session_id);
    let lines = cited
        .into_iter()
        .flat_map(|(id, cited)| lines_of(store, detail, redactor, id, cited));
    lines.collect()
}

/// The lines cited from one session.
fn lines_of(
    store: &Store,
    detail: &IncidentDetail,
    redactor: &Redactor,
    session_id: &str,
    cited: BTreeMap<u64, &Citation>,
) -> Vec<EvidenceLine> {
    let own = Ok((detail.session_ref, detail.source_file.clone()));
    let session = match session_id == detail.session_id {
        true => own,
        false => store.conn().query_row(
            "SELECT id, source_file FROM latest_sessions WHERE session_id = ?1",
            [session_id],
            |row| Ok((Some(row.get::<_, i64>(0)?), row.get(1)?)),
        ),
    };
    let wanted: BTreeSet<u64> = cited.keys().copied().collect();
    let (session_ref, read) = match session {
        Ok((session_ref, file)) => (
            session_ref,
            evidence::lines_at(FsPath::new(&file), &wanted).ok(),
        ),
        Err(_) => (None, None),
    };
    cited
        .into_values()
        .map(|citation| {
            let text = match &read {
                None => {
                    "The transcript isn't on this computer any more, so Grace can't show this line."
                        .to_string()
                }
                Some(lines) => match lines.get(&citation.line) {
                    None => "This line isn't in the transcript any more.".to_string(),
                    Some(raw) => match serde_json::from_str::<Value>(raw) {
                        Ok(entry) => readable(store, session_ref, &detail.row.rule_text, &entry),
                        Err(_) => "Grace can't read this line.".to_string(),
                    },
                },
            };
            EvidenceLine {
                label: citation.what.clone(),
                file: citation.file.clone(),
                line: citation.line,
                turn: citation.turn,
                // Redact first, so a secret is never cut in half and missed.
                text: truncate_chars(&redactor.redact(&text), EVIDENCE_CHARS),
            }
        })
        .collect()
}

/// A transcript line as plain text. A request is rebuilt from its messages,
/// to show what the model received.
fn readable(store: &Store, session_ref: Option<i64>, rule_text: &str, entry: &Value) -> String {
    if entry["type"] == "api-request"
        && let (Some(session_ref), Some(request_id)) = (session_ref, entry["id"].as_str())
    {
        return request_text(store, session_ref, request_id, rule_text)
            .unwrap_or_else(|err| format!("Grace couldn't rebuild this request: {err:#}"));
    }
    let said = evidence::line_text(entry);
    match entry["sent"].as_str() {
        // What Antigravity sent its model for this step.
        Some(sent) if !rule_text.is_empty() && sent.contains(rule_text) => format!(
            "{said}\n\nWhat the model was sent for it, around the rule:\n{}",
            excerpt(sent, rule_text)
        ),
        _ => said,
    }
}

/// What a request sent the model: how many messages, and the one with the
/// rule's words in it around those words, or else the last one.
fn request_text(
    store: &Store,
    session_ref: i64,
    request_id: &str,
    rule_text: &str,
) -> anyhow::Result<String> {
    let request = evidence::request_messages(store, session_ref, request_id)?;
    let mut text = match request.messages.len() {
        1 => "1 message was sent to the model".to_string(),
        count => format!("{count} messages were sent to the model"),
    };
    if request.unavailable > 0 {
        text.push_str(&format!(
            ", and {} more that Grace no longer has",
            request.unavailable
        ));
    }
    text.push('.');
    let with_rule = request
        .messages
        .iter()
        .find(|message| !rule_text.is_empty() && message.text.contains(rule_text));
    if let Some(message) = with_rule {
        text.push_str(&format!(
            "\n\nThe {} message with the rule, line {}:\n{}",
            message.role,
            message.line_no,
            excerpt(&message.text, rule_text)
        ));
    } else if let Some(last) = request.messages.last() {
        text.push_str(&format!(
            "\n\nThe last {} message, line {}:\n{}",
            last.role, last.line_no, last.text
        ));
    }
    Ok(text)
}

/// About [`EXCERPT_RADIUS`] characters either side of `needle` in `text`.
fn excerpt(text: &str, needle: &str) -> String {
    let Some(at) = text.find(needle) else {
        return text.to_string();
    };
    let start = text[..at]
        .char_indices()
        .rev()
        .nth(EXCERPT_RADIUS - 1)
        .map_or(0, |(i, _)| i);
    let after = at + needle.len();
    let end = text[after..]
        .char_indices()
        .nth(EXCERPT_RADIUS)
        .map_or(text.len(), |(i, _)| after + i);
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        &text[start..end],
        if end < text.len() { "…" } else { "" }
    )
}

/// Fix it's refusals (already fixed, nothing to change, no rules file) are
/// for the person to read.
fn refused(err: anyhow::Error) -> ApiError {
    ApiError::Conflict(format!("{err:#}"))
}

fn exists(store: &Store, id: i64) -> Result<(), ApiError> {
    match incidents::detail(store, id)? {
        Some(_) => Ok(()),
        None => Err(ApiError::NotFound),
    }
}

pub(super) async fn fix_preview(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<FixPlan> {
    blocking_api(move || {
        let store = Store::open(&state.db_path())?;
        exists(&store, id)?;
        fixes::plan(&store, &state.hooks()?, id)
            .map(Json)
            .map_err(refused)
    })
    .await
}

/// Applies the fix as one change group. Optional changes are made only when
/// `files` names them.
pub(super) async fn fix_apply(
    State(state): State<Shared>,
    Path(id): Path<i64>,
    Json(choice): Json<FixChoice>,
) -> ApiResult<AppliedFix> {
    blocking_api(move || {
        let mut store = Store::open(&state.db_path())?;
        exists(&store, id)?;
        fixes::apply(&mut store, &state.hooks()?, id, &choice)
            .map(Json)
            .map_err(refused)
    })
    .await
}

/// Saves the report for a problem that only gets advice.
pub(super) async fn save_report(
    State(state): State<Shared>,
    Path(id): Path<i64>,
) -> ApiResult<Change> {
    blocking_api(move || {
        let mut store = Store::open(&state.db_path())?;
        exists(&store, id)?;
        fixes::save_report(&mut store, &state.hooks()?, id)
            .map(Json)
            .map_err(refused)
    })
    .await
}

#[derive(Debug, Deserialize)]
pub(super) struct NewFlag {
    turn: u32,
    rule_id: String,
    note: Option<String>,
}

/// Records that the person says a turn broke a rule, and returns its problem.
pub(super) async fn flag(
    State(state): State<Shared>,
    Path(session): Path<i64>,
    Json(flag): Json<NewFlag>,
) -> ApiResult<IncidentView> {
    let db = state.db_path();
    blocking_api(move || {
        let mut store = Store::open(&db)?;
        let known: Option<i64> = store
            .conn()
            .query_row("SELECT id FROM sessions WHERE id = ?1", [session], |row| {
                row.get(0)
            })
            .optional()?;
        if known.is_none() {
            return Err(ApiError::NotFound);
        }
        // No rules, an unknown rule or turn: the person's to fix.
        let id = incidents::flag(
            &mut store,
            session,
            flag.turn,
            &flag.rule_id,
            flag.note.as_deref(),
        )
        .map_err(|err| ApiError::BadRequest(format!("{err:#}")))?;
        view(&store, id).map(Json)
    })
    .await
}
