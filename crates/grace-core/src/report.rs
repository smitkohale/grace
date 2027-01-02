//! The report Grace saves with a fix, `.grace/incidents/<YYYY-MM-DD>-<rule>.md`,
//! in the spec's no-blame sections (design §7). It cites the transcript rather
//! than quoting it: the only words it repeats are the rule's, the part of the
//! call that broke it, and the person's own note on a flag.

use crate::connect::PlannedChange;
use crate::evidence;
use crate::fixes::{FixKind, FixPlan};
use crate::incidents::{IncidentDetail, TimelineItem};
use crate::manifest::{self, Status};
use crate::regression;
use crate::verdict::Confidence;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

pub(crate) fn incidents_dir(project: &Path) -> PathBuf {
    project.join(".grace").join("incidents")
}

/// `.grace/incidents/<YYYY-MM-DD>-<rule>.md`, for the day the rule first
/// broke in the session; `-2`, `-3` and so on when that name is taken.
pub fn report_path(project: &Path, incident: &IncidentDetail) -> PathBuf {
    incidents_dir(project).join(format!("{}.md", file_stem(project, incident)))
}

/// The name a report and its test share: the first of `<day>-<rule>`,
/// `<day>-<rule>-2` and so on that neither a report nor a test has yet.
pub(crate) fn file_stem(project: &Path, incident: &IncidentDetail) -> String {
    let base = format!("{}-{}", day(incident), incident.row.rule_id);
    let free = |stem: &str| {
        !incidents_dir(project).join(format!("{stem}.md")).exists()
            && !regression::tests_dir(project)
                .join(format!("{stem}.toml"))
                .exists()
    };
    if free(&base) {
        return base;
    }
    let mut n = 2;
    loop {
        let stem = format!("{base}-{n}");
        if free(&stem) {
            return stem;
        }
        n += 1;
    }
}

/// The day the rule first broke, as the transcript dates it; failing that,
/// the day Grace opened the incident.
fn day(incident: &IncidentDetail) -> &str {
    let is_day = |day: &&str| day.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    incident
        .breaks
        .first()
        .and_then(|one| one.ts.as_deref())
        .and_then(|ts| ts.get(..10))
        .filter(is_day)
        .or_else(|| incident.row.opened_at.get(..10))
        .unwrap_or("undated")
}

/// The report, in Markdown.
pub fn render_report(incident: &IncidentDetail, fix: &FixPlan) -> String {
    let row = &incident.row;
    let id = row.rule_id.as_str();
    let first = incident.breaks.first();
    let mut out = String::new();
    let _ = writeln!(out, "# {id} broke in {}\n", row.project_name);

    out.push_str("## Summary\n\n");
    if let Some(one) = first {
        let _ = writeln!(out, "{}\n", one.verdict.sentence);
    }
    let _ = writeln!(out, "- Rule: {id}, “{}”", row.rule_text);
    if let Some(one) = first {
        let _ = writeln!(
            out,
            "- Verdict: {} ({} confidence)",
            one.verdict.label(row.tool),
            confidence(one.verdict.confidence)
        );
    }
    let _ = writeln!(
        out,
        "- Chat: {}, in {}",
        incident.session_id,
        manifest::file_name(&incident.source_file)
    );
    let _ = writeln!(
        out,
        "- Times it broke in this chat: {}\n",
        incident.breaks.len()
    );

    out.push_str("## Timeline\n\n");
    if incident.timeline.is_empty() {
        out.push_str("- Nothing on record.\n");
    }
    for item in &incident.timeline {
        let _ = writeln!(out, "- {}", timeline_line(incident, item));
    }

    out.push_str("\n## Evidence\n\n");
    let mut seen = HashSet::new();
    for citation in incident
        .breaks
        .iter()
        .flat_map(|one| &one.verdict.citations)
    {
        let line = (&citation.session_id, citation.line);
        if !seen.insert((line, citation.what.clone())) {
            continue;
        }
        let turn = citation
            .turn
            .map(|turn| format!(", message {turn}"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "- {}: {}, chat {}, {} {}{turn}",
            citation.what,
            citation.file,
            citation.session_id,
            evidence::place_in(&citation.file),
            citation.line
        );
    }
    if seen.is_empty() {
        out.push_str("- No lines of the chat on record.\n");
    }

    out.push_str("\n## Probable cause\n\n");
    match first {
        Some(one) => {
            let label = one.verdict.label(row.tool);
            let _ = writeln!(out, "{label}. {}", one.verdict.explanation);
        }
        None => out.push_str("Not known.\n"),
    }

    out.push_str("\n## Contributing factors\n\n");
    let mut factors: Vec<String> = Vec::new();
    if let Some(one) = first {
        factors.extend(one.verdict.confidence_reasons.iter().cloned());
        if one.verdict.changed_wording {
            factors.push(format!("{id} arrived worded differently from keep.toml."));
        }
    }
    if incident.breaks.len() > 1 {
        factors.push(format!(
            "{id} broke {} times in this chat.",
            incident.breaks.len()
        ));
    }
    if factors.is_empty() {
        factors.push("None found.".into());
    }
    for factor in &factors {
        let _ = writeln!(out, "- {factor}");
    }

    out.push_str("\n## Fix\n\n");
    let _ = writeln!(out, "{}", fix.summary);
    if let Some(advice) = &fix.advice {
        let _ = writeln!(out, "\n{advice}");
    }
    let made: Vec<&PlannedChange> = fix
        .changes
        .iter()
        .filter(|change| !is_record(change))
        .collect();
    if !made.is_empty() {
        out.push('\n');
    }
    for change in made {
        let _ = writeln!(out, "- {}", change.summary);
    }

    out.push_str("\n## Test\n\n");
    if fix.kind == FixKind::Advice || fix.expect.is_empty() {
        out.push_str("None: there was nothing for Grace to change, so there's nothing for `grace test` to check.\n");
    } else {
        out.push_str("Grace saved a test with this report. `grace test` checks that:\n\n");
        for clause in fix.expect.describe(id) {
            let _ = writeln!(out, "- {clause}");
        }
    }
    out
}

/// One timeline line: where, then what happened.
fn timeline_line(incident: &IncidentDetail, item: &TimelineItem) -> String {
    let id = incident.row.rule_id.as_str();
    let at = match item.turn {
        Some(turn) => format!("Line {}, message {turn}", item.line_no),
        None => format!("Line {}", item.line_no),
    };
    if item.kind == "break" {
        let found = incident
            .breaks
            .iter()
            .find(|one| one.line_no == item.line_no);
        let what = match found {
            Some(one) if one.found_by == "flag" => match &one.note {
                Some(note) => format!("you flagged this message as breaking {id}: “{note}”"),
                None => format!("you flagged this message as breaking {id}"),
            },
            Some(one) if one.found_by == "report" => {
                let ai = incident.row.tool.display_name();
                match &one.note {
                    Some(note) => {
                        format!("{ai} reported that it broke {id} here (model opinion): “{note}”")
                    }
                    None => format!("{ai} reported that it broke {id} here"),
                }
            }
            Some(one) => match &one.matched {
                Some(part) => format!("{id} broke: `{part}`"),
                None => format!("{id} broke"),
            },
            None => format!("{id} broke"),
        };
        return format!("{at}: {what}.");
    }
    let change = match item.kind.as_str() {
        "session_start" => "Chat started",
        "compaction" => "Chat summarised",
        "resume" => "Resumed from an earlier chat",
        "model_switch" => "Switched model",
        "instructions_changed" => "Got new rules",
        "handoff" => "Moved here from another chat",
        other => other,
    };
    let delivery = match item.delivery {
        Some(Status::Reached) => format!(" {id} arrived."),
        Some(Status::CutShort) => format!(" {id} arrived cut short."),
        Some(Status::Changed) => format!(" {id} arrived worded differently."),
        Some(Status::Lost) => format!(" {id} didn't arrive."),
        Some(Status::NotOnRecord) => format!(" It isn't on record whether {id} arrived."),
        None => String::new(),
    };
    format!("{at}: {change}.{delivery}")
}

fn confidence(level: Confidence) -> &'static str {
    match level {
        Confidence::High => "high",
        Confidence::Medium => "medium",
        Confidence::Low => "low",
    }
}

/// The report or the test itself, among a fix's changes.
fn is_record(change: &PlannedChange) -> bool {
    let path = Path::new(&change.path);
    let folder = path.parent();
    let grace = folder.and_then(Path::parent);
    folder
        .and_then(Path::file_name)
        .is_some_and(|name| name == "incidents" || name == "tests")
        && grace
            .and_then(Path::file_name)
            .is_some_and(|name| name == ".grace")
}
