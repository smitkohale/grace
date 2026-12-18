//! Plain-text tables for the terminal. Words follow DESIGN.md §4.

use grace_core::discover::DoctorReport;
use grace_core::incidents::{BreakRow, IncidentDetail, IncidentRow, IncidentState};
use grace_core::resume::{self, Card, Cite, FileChange};
use grace_core::store::SessionRow;
use grace_core::tasks::TaskList;
use grace_core::verdict::{Citation, Confidence};
use grace_core::{TaskStatus, timefmt, truncate_chars};

fn count(n: u32, noun: &str) -> String {
    if n == 1 {
        format!("1 {noun}")
    } else {
        format!("{n} {noun}s")
    }
}

pub fn doctor(report: &DoctorReport) -> String {
    let mut out = String::from("Grace doctor (read-only: nothing was changed)\n\n");
    for tool in &report.tools {
        if !tool.found {
            out += &format!("  – {:<12} not found\n", tool.name);
            continue;
        }
        let sessions = tool
            .sessions
            .map(|n| count(u32::try_from(n).unwrap_or(u32::MAX), "session"))
            .unwrap_or_default();
        out += &format!(
            "  ✓ {:<12} {:<18} {:<13} {}\n",
            tool.name,
            tool.version.as_deref().unwrap_or(""),
            sessions,
            tool.data_dir.as_deref().unwrap_or("")
        );
        for note in &tool.notes {
            out += &format!("      {note}\n");
        }
    }
    out += &format!(
        "\nGrace's data: {}{}\n",
        report.grace_home,
        if report.grace_home_exists {
            ""
        } else {
            " (created on first use)"
        }
    );
    out
}

pub fn sessions(rows: &[SessionRow], now_ms: i64) -> String {
    if rows.is_empty() {
        return "No sessions yet. Start a chat in Claude Code and Grace will pick it up.\n".into();
    }
    let mut out = format!(
        "{} (most recent first)\n\n",
        count(u32::try_from(rows.len()).unwrap_or(u32::MAX), "session")
    );
    for row in rows {
        let title = truncate_chars(row.title.as_deref().unwrap_or("Untitled session"), 44);
        let project = truncate_chars(row.project_name.as_deref().unwrap_or("–"), 18);
        let when = row
            .last_active_at
            .as_deref()
            .and_then(timefmt::parse_rfc3339_ms)
            .map(|ms| relative_time(now_ms - ms))
            .unwrap_or_default();
        let compactions = if row.compactions > 0 {
            count(row.compactions, "compaction")
        } else {
            String::new()
        };
        let line = format!(
            "  {title:<44}  {project:<18}  {when:<14}  {:<9}  {compactions}",
            count(row.turns, "turn")
        );
        out += line.trim_end();
        out.push('\n');
    }
    out
}

/// The problems Grace found, newest first.
pub fn incidents(rows: &[IncidentRow], now_ms: i64) -> String {
    if rows.is_empty() {
        return "No problems found.\n".into();
    }
    let mut out = format!(
        "{} (newest first)\n\n",
        count(u32::try_from(rows.len()).unwrap_or(u32::MAX), "problem")
    );
    for row in rows {
        let when = timefmt::parse_rfc3339_ms(&row.opened_at)
            .map(|ms| relative_time(now_ms - ms))
            .unwrap_or_default();
        let state = match row.state {
            IncidentState::Open => "open",
            IncidentState::Fixed => "fixed",
        };
        let line = format!(
            "  #{:<4} {:<4}  {:<26}  {state:<5}  {:<18}  {when:<14}  {}",
            row.id,
            row.rule_id,
            row.verdict.label(),
            truncate_chars(&row.project_name, 18),
            count(u32::try_from(row.breaks).unwrap_or(u32::MAX), "break"),
        );
        out += line.trim_end();
        out.push('\n');
    }
    out
}

/// Why a rule broke in one session: each break's sentence, verdict and
/// confidence, and the transcript lines it rests on (R11).
pub fn why(detail: &IncidentDetail) -> String {
    let mut out = String::new();
    let many = detail.breaks.len() > 1;
    if many {
        out += &format!(
            "{} broke {} times in this session.\n\n",
            detail.row.rule_id,
            detail.breaks.len()
        );
    }
    for (n, one) in detail.breaks.iter().enumerate() {
        if n > 0 {
            out.push('\n');
        }
        if many {
            out += &match one.turn {
                Some(turn) => format!("Line {}, turn {turn}:\n", one.line_no),
                None => format!("Line {}:\n", one.line_no),
            };
        }
        out += &break_report(one);
    }
    out
}

fn break_report(one: &BreakRow) -> String {
    let verdict = &one.verdict;
    let mut out = format!("{}\n\n", verdict.sentence);
    if let Some(note) = &one.note {
        out += &format!("Your note: {note}\n");
    }
    out += &format!(
        "Verdict: {}. {}\n",
        verdict.label(),
        verdict.full_explanation()
    );
    let confidence = match verdict.confidence {
        Confidence::High => "High",
        Confidence::Medium => "Medium",
        Confidence::Low => "Low",
    };
    out += &format!(
        "Confidence: {confidence}. {}\n",
        verdict.confidence_reasons.join(" ")
    );
    out += "Evidence:\n";
    for citation in &verdict.citations {
        out += &format!("  - {}\n", cite(citation));
    }
    out
}

/// `What: file, session ID, line N, turn T`.
fn cite(citation: &Citation) -> String {
    let place = format!(
        "{}: {}, session {}, line {}",
        citation.what, citation.file, citation.session_id, citation.line
    );
    match citation.turn {
        Some(turn) => format!("{place}, turn {turn}"),
        None => place,
    }
}

/// Where you left off in one project, as `grace resume` prints it.
pub fn resume(card: &Card, now_ms: i64) -> String {
    let session = &card.last_session;
    let when = session
        .last_active_at
        .as_deref()
        .and_then(timefmt::parse_rfc3339_ms)
        .map(|ms| format!(", {}", relative_time(now_ms - ms)))
        .unwrap_or_default();
    let mut out = format!("Where you left off in {}{when}\n\n", card.project.name);
    let mut row = |label: &str, lines: Vec<String>| {
        for (n, line) in lines.iter().enumerate() {
            let label = if n == 0 { label } else { "" };
            out += &format!("  {label:<15}{line}\n");
        }
    };
    // Where an item came from: its line, and its session when that isn't
    // the last one.
    let place = |at: &Cite| {
        let session = match at.session_ref == session.session_ref {
            true => String::new(),
            false => "another session, ".into(),
        };
        match at.turn {
            Some(turn) => format!("{session}line {}, turn {turn}", at.line_no),
            None => format!("{session}line {}", at.line_no),
        }
    };
    let more = |shown: usize, total: usize| match total.saturating_sub(shown) {
        0 => None,
        rest => Some(format!("and {rest} more")),
    };

    let mut last = vec![session.tool.display_name().to_string()];
    let started = session
        .started_at
        .as_deref()
        .and_then(timefmt::parse_rfc3339_ms);
    match (session.duration_ms, started) {
        // A session resumed over days didn't take days of work.
        (Some(ms), _) if ms < 86_400_000 => last.push(resume::duration_text(ms)),
        (_, Some(started)) => last.push(format!("started {}", relative_time(now_ms - started))),
        _ => {}
    }
    last.push(count(session.turns, "turn"));
    row(
        "Last session",
        vec![last.join(", "), format!("session {}", session.session_id)],
    );
    if let Some(asked) = &card.last_asked {
        row(
            "You asked",
            vec![format!("“{}” ({})", asked.text, place(&asked.at))],
        );
    }
    let files = &card.files_changed;
    if files.total > 0 {
        let mut lines: Vec<String> = files
            .recent
            .iter()
            .take(5)
            .map(|file| match file.edits {
                1 => file.path.clone(),
                edits => format!("{} ({edits} edits)", file.path),
            })
            .collect();
        lines.extend(more(lines.len(), files.total));
        row("Files changed", lines);
    }
    if !card.open_tasks.is_empty() {
        let mut lines: Vec<String> = card
            .open_tasks
            .iter()
            .take(8)
            .map(|task| match task.status {
                TaskStatus::InProgress => {
                    format!("{} (in progress, {})", task.text, place(&task.at))
                }
                _ => format!("{} ({})", task.text, place(&task.at)),
            })
            .collect();
        lines.extend(more(lines.len(), card.open_tasks.len()));
        row("Open tasks", lines);
    }
    if !card.your_tasks.is_empty() {
        let mut lines: Vec<String> = card
            .your_tasks
            .iter()
            .take(5)
            .map(|task| format!("{}  {}", task.id, task.text))
            .collect();
        lines.extend(more(lines.len(), card.your_tasks.len()));
        row("Your tasks", lines);
    }
    if !card.open_problems.is_empty() {
        let lines = card
            .open_problems
            .iter()
            .map(|problem| format!("{} broke: “{}”", problem.rule_id, problem.rule_text))
            .collect();
        row("Problems", lines);
    }
    if let Some(uncommitted) = &card.uncommitted
        && !uncommitted.files.is_empty()
    {
        let mut lines: Vec<String> = uncommitted
            .files
            .iter()
            .take(5)
            .map(|file| {
                let change = match file.change {
                    FileChange::Added => "added",
                    FileChange::Modified => "changed",
                    FileChange::Deleted => "deleted",
                    FileChange::Renamed => "renamed",
                    FileChange::Untracked => "new",
                };
                format!("{} ({change})", file.path)
            })
            .collect();
        lines.extend(more(lines.len(), uncommitted.files.len()));
        row("Uncommitted", lines);
    }
    row("Next step", vec![card.next_step.sentence()]);
    out
}

pub fn relative_time(ago_ms: i64) -> String {
    let minutes = ago_ms / 60_000;
    match minutes {
        m if m < 1 => "just now".into(),
        1 => "1 minute ago".into(),
        m if m < 60 => format!("{m} minutes ago"),
        m if m < 120 => "1 hour ago".into(),
        m if m < 1_440 => format!("{} hours ago", m / 60),
        m if m < 2_880 => "yesterday".into(),
        m if m < 43_200 => format!("{} days ago", m / 1_440),
        m if m < 86_400 => "1 month ago".into(),
        m => format!("{} months ago", m / 43_200),
    }
}

/// A project's tasks, as `grace tasks` prints them.
pub fn tasks(project: &str, list: &TaskList, now_ms: i64) -> String {
    let mut out = format!(
        "Tasks in {project}
\n  Yours\n"
    );
    if list.yours.is_empty() {
        out += "    None yet. Add one with `grace tasks add \"…\"`.\n";
    }
    for task in &list.yours {
        let mark = if task.done_at.is_some() { "[x]" } else { "[ ]" };
        out += &format!("    {mark} {}  {}\n", task.id, task.text);
    }
    for session in &list.sessions {
        let when = session
            .last_active_at
            .as_deref()
            .and_then(timefmt::parse_rfc3339_ms)
            .map(|ms| format!(", {}", relative_time(now_ms - ms)))
            .unwrap_or_default();
        out += &format!(
            "\n  {}, session {}{when}\n",
            session.tool.display_name(),
            session.session_id
        );
        for task in &session.tasks {
            let place = match task.at.turn {
                Some(turn) => format!("line {}, turn {turn}", task.at.line_no),
                None => format!("line {}", task.at.line_no),
            };
            out += &match task.status {
                TaskStatus::InProgress => format!("    [>] {} (in progress, {place})\n", task.text),
                TaskStatus::Completed => format!("    [x] {} ({place})\n", task.text),
                _ => format!("    [ ] {} ({place})\n", task.text),
            };
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_times() {
        let minute = 60_000;
        assert_eq!(relative_time(10_000), "just now");
        assert_eq!(relative_time(minute), "1 minute ago");
        assert_eq!(relative_time(5 * minute), "5 minutes ago");
        assert_eq!(relative_time(3 * 60 * minute), "3 hours ago");
        assert_eq!(relative_time(30 * 60 * minute), "yesterday");
        assert_eq!(relative_time(4 * 24 * 60 * minute), "4 days ago");
        assert_eq!(relative_time(75 * 24 * 60 * minute), "2 months ago");
    }
}
