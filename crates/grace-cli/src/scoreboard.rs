//! `grace scoreboard`: how well each AI kept your rules (spec §8.10).

use crate::left_off;
use anyhow::Result;
use clap::Args;
use grace_core::scoreboard::{self, Ai, Comparison, DAYS, Kind, Measure, Of, Row, Scope};
use grace_core::scoreboard::{Scoreboard, Spot};
use grace_core::timefmt::now_ms;
use grace_core::{evidence, handoff, listed, manifest};

/// How many places each tool's number names before "and 4 more".
const PLACES: usize = 3;

#[derive(Args)]
pub struct Options {
    /// Only this project, by folder or name (default: all of them).
    #[arg(long, value_name = "PATH")]
    project: Option<String>,
    /// How many days back to look.
    #[arg(long, default_value_t = DAYS, value_parser = clap::value_parser!(i64).range(1..=3650))]
    days: i64,
    /// Print JSON, with every session, line and turn behind the numbers.
    #[arg(long)]
    json: bool,
}

pub fn run(options: Options) -> Result<()> {
    let store = left_off::store(false)?;
    // The latest sessions count too, as in the app.
    manifest::check_latest(&store)?;
    handoff::look_for_lost(&store)?;
    let project = match options.project {
        Some(wanted) => Some(left_off::project_for(&store, Some(wanted))?),
        None => None,
    };
    let scope = Scope {
        days: options.days,
        project: project.as_ref().map(|project| project.path.clone()),
    };
    let board = scoreboard::scoreboard(&store, &scope, now_ms())?;
    if options.json {
        println!("{}", serde_json::to_string_pretty(&board)?);
    } else {
        print!("{}", text(&board, project.as_ref().map(|one| &*one.name)));
    }
    Ok(())
}

fn text(board: &Scoreboard, project: Option<&str>) -> String {
    let place = project.map_or("your projects".to_string(), |name| name.to_string());
    let days = match board.days {
        1 => "the last day".to_string(),
        days => format!("the last {days} days"),
    };
    let mut out = format!("How your AIs kept your rules in {place}, {days}\n");
    if board.tools.is_empty() {
        return out + "\nNo sessions in that time.\n";
    }
    for tool in &board.tools {
        out += &format!("\n{}\n", title(tool));
        out += &measures(board, tool, "  ", true);
        for model in &tool.parts {
            out += &format!("\n  {}\n", title(model));
            out += &measures(board, model, "    ", false);
            // With one version, its numbers are the model's.
            if let [version] = model.parts.as_slice() {
                out += &format!("    Version: {}\n", named(version));
                continue;
            }
            for version in &model.parts {
                out += &format!("    Version {}\n", title(version));
                out += &measures(board, version, "      ", false);
            }
        }
    }
    out += "\nSide by side\n";
    if board.comparisons.is_empty() {
        out += "  Not enough yet to compare any two.\n";
    }
    for one in &board.comparisons {
        out += &format!("  {}\n", compared(one));
    }
    out += "\nHow this is counted\n";
    for line in &board.method {
        out += &format!("  - {line}\n");
    }
    out + "  - `grace scoreboard --json` lists every session, line and turn behind each number.\n"
}

fn named(row: &Row) -> &str {
    let ai = &row.ai;
    let part = ai.version.as_deref().or(ai.model.as_deref());
    part.unwrap_or(ai.name)
}

fn title(row: &Row) -> String {
    let sessions = match row.score.sessions {
        1 => "1 session".to_string(),
        many => format!("{many} sessions"),
    };
    format!("{} ({sessions})", named(row))
}

fn of(of: Of) -> String {
    format!("{} of {}", of.count, of.total)
}

fn measures(board: &Scoreboard, row: &Row, indent: &str, places: bool) -> String {
    let score = &row.score;
    let mut out = String::new();
    let mut line = |measure: &Measure, label: &str, known: String, unit: &str| {
        let fair = measure.fair.total;
        let said = match measure.enough {
            true => known,
            false => format!(
                "Not enough yet (it takes {} {unit}, and there's {fair})",
                board.least
            ),
        };
        out += &format!("{indent}{label}: {said}\n");
        if places && measure.enough {
            out += &cited(board, measure, indent);
        }
    };
    let arrived = &score.arrived;
    line(
        arrived,
        "Rules that arrived",
        format!(
            "{}; every one did in {} sessions",
            of(arrived.all),
            of(arrived.fair)
        ),
        "sessions with rules checked",
    );
    let broke = &score.broke;
    line(
        broke,
        "Sessions with a broken rule",
        format!(
            "{}; checks caught one in {} they watched",
            of(broke.all),
            of(broke.fair)
        ),
        "sessions with a check watching",
    );
    line(
        &score.lost,
        "Hand-offs that lost a rule",
        of(score.lost.all),
        "hand-offs with rules to bring",
    );
    out
}

/// Where rules were lost or broken (R11).
fn cited(board: &Scoreboard, measure: &Measure, indent: &str) -> String {
    let bad = measure
        .evidence
        .iter()
        .filter(|spot| !spot.rules.is_empty());
    let bad: Vec<&Spot> = bad.collect();
    let mut out = String::new();
    for spot in bad.iter().take(PLACES) {
        out += &format!("{indent}  {}\n", place(board, spot));
    }
    if bad.len() > PLACES {
        out += &format!("{indent}  and {} more\n", bad.len() - PLACES);
    }
    out
}

/// `R1 and R2: 1111.jsonl, session 1111, line 41, turn 3`.
fn place(board: &Scoreboard, spot: &Spot) -> String {
    let rules: Vec<&str> = spot.rules.iter().map(String::as_str).collect();
    let mut parts = Vec::new();
    let mut place = "line";
    if let Some(session) = spot.session.and_then(|at| board.sessions.get(at)) {
        place = evidence::place_in(&session.source_file);
        let file = session.source_file.rsplit(['/', '\\']).next();
        parts.push(file.unwrap_or_default().to_string());
        parts.push(format!("session {}", session.session_id));
    }
    parts.extend(spot.line_no.map(|line| format!("{place} {line}")));
    parts.extend(spot.turn.map(|turn| format!("turn {turn}")));
    parts.extend(
        spot.hand_off
            .as_ref()
            .map(|mark| format!("hand-off {mark}")),
    );
    format!("{}: {}", listed(&rules), parts.join(", "))
}

fn full_name(ai: &Ai) -> String {
    let model = ai.model.as_ref().map(|model| format!(", {model}"));
    let version = ai.version.as_ref().map(|version| format!(", {version}"));
    format!(
        "{}{}{}",
        ai.name,
        model.unwrap_or_default(),
        version.unwrap_or_default()
    )
}

fn compared(one: &Comparison) -> String {
    let measure = match one.measure {
        Kind::Arrived => "Sessions where every rule arrived",
        Kind::Broke => "Sessions where a check caught a broken rule",
        Kind::Lost => "Hand-offs that lost a rule",
    };
    let luck = match one.luck * 100.0 {
        less if less < 1.0 => "less than 1%".to_string(),
        percent => format!("{percent:.0}%"),
    };
    let said = match one.better_one() {
        Some(better) => format!(
            "{} did better. Luck alone would give a difference this big {luck} of the time.",
            full_name(better)
        ),
        None => "No clear difference: it could be chance.".into(),
    };
    format!(
        "{measure}: {} {}, {} {}. {said}",
        full_name(&one.first),
        of(one.first_fair),
        full_name(&one.second),
        of(one.second_fair)
    )
}
