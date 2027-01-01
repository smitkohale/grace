//! `grace suggest`: which AI suits a job (spec §8.6).

use crate::left_off;
use anyhow::Result;
use grace_core::catalog::{Entry, GoodAt};
use grace_core::computer;
use grace_core::suggest::{self, DAYS, Of, Record, Suggestion, Wanted};
use grace_core::timefmt::now_ms;

pub fn run(job: &str, free: bool, local: bool, json: bool, no_scan: bool) -> Result<()> {
    let store = left_off::store(no_scan)?;
    let wanted = Wanted { job, free, local };
    let found = suggest::suggest(&store, &wanted, computer::this(), now_ms())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&found)?);
        return Ok(());
    }
    if found.picks.is_empty() {
        println!("I know no AI that fits all of that.");
    }
    if found.job.private && !local {
        println!(
            "That sounded private, so I only looked at AIs that run on this computer. To see the others, describe the job without saying so.\n"
        );
    }
    for (at, pick) in found.picks.iter().enumerate() {
        println!("{}{}", if at == 0 { "" } else { "\n" }, card(at + 1, pick));
    }
    if found.too_big > 0 {
        println!(
            "\n{} more would run on your own computer, but need more memory than this one has.",
            found.too_big
        );
    }
    Ok(())
}

fn good_at(one: GoodAt) -> &'static str {
    match one {
        GoodAt::Coding => "coding",
        GoodAt::HardProblems => "hard problems",
        GoodAt::LongJobs => "long jobs",
        GoodAt::Everyday => "everyday work",
        GoodAt::QuickJobs => "quick jobs",
        GoodAt::Writing => "writing",
        GoodAt::Images => "pictures",
    }
}

fn price(facts: &Entry) -> Option<String> {
    Some(format!(
        "${:.2} in, ${:.2} out for a million tokens, with an API key",
        facts.input?, facts.output?
    ))
}

/// Both parts, always: the facts, and "From your projects".
fn card(number: usize, pick: &Suggestion) -> String {
    let facts = pick.facts;
    let mut lines = vec![format!("{number}. {} ({})", facts.name, facts.provider)];
    let mut matches: Vec<&str> = pick.matches.iter().map(|one| good_at(*one)).collect();
    if pick.reads_long_text {
        matches.push("long texts");
    }
    if !matches.is_empty() {
        lines.push(format!("   Good at: {}", matches.join(", ")));
    }
    lines.push(format!("   Why: {}", facts.why));
    if let Some(free) = &facts.free {
        lines.push(format!("   {free}"));
    }
    if let Some(price) = price(facts) {
        lines.push(format!("   Price: {price}"));
    }
    lines.push(format!("   Reads up to {} tokens at once", facts.context));
    if let Some(needs) = pick.needs_gb {
        let whose = if pick.estimated { " (my estimate)" } else { "" };
        lines.push(format!("   Needs {needs} GB of memory{whose}"));
    }
    if let Some(name) = &facts.ollama {
        lines.push(format!("   Get it: ollama pull {name}"));
    }
    let old = if pick.old {
        ", more than 60 days ago"
    } else {
        ""
    };
    lines.push(format!(
        "   Last checked {}{old}: {}",
        facts.last_verified, facts.source
    ));
    lines.push("   From your projects:".into());
    lines.extend(
        yours(pick.yours.as_ref())
            .into_iter()
            .map(|line| format!("     {line}")),
    );
    lines.join("\n")
}

fn yours(record: Option<&Record>) -> Vec<String> {
    let Some(record) = record.filter(|record| record.enough) else {
        return vec!["Not enough yet".into()];
    };
    let of = |of: Of| format!("{} of {}", of.count, of.total);
    let mut lines = vec![format!("{}, the last {DAYS} days", record.name)];
    if record.arrived.total > 0 {
        lines.push(format!("Rules that arrived: {}", of(record.arrived)));
    } else {
        lines.push("Rules that arrived: none checked yet".into());
    }
    lines.push(format!("Sessions with a broken rule: {}", of(record.broke)));
    if record.lost.total > 0 {
        lines.push(format!("Hand-offs that lost a rule: {}", of(record.lost)));
    } else {
        lines.push("Hand-offs that lost a rule: no hand-offs yet".into());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use grace_core::ToolId;

    #[test]
    fn says_not_enough_yet_or_the_counts_with_totals() {
        let mut record = Record {
            tool: ToolId::Codex,
            name: "Codex",
            sessions: 4,
            enough: false,
            arrived: Of {
                count: 212,
                total: 220,
            },
            broke: Of { count: 1, total: 9 },
            lost: Of::default(),
        };
        assert_eq!(yours(None), ["Not enough yet"]);
        assert_eq!(yours(Some(&record)), ["Not enough yet"]);
        record.enough = true;
        assert_eq!(
            yours(Some(&record)),
            [
                "Codex, the last 90 days",
                "Rules that arrived: 212 of 220",
                "Sessions with a broken rule: 1 of 9",
                "Hand-offs that lost a rule: no hand-offs yet",
            ]
        );
    }
}
