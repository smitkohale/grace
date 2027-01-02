//! `grace moment` (spec §8.9): looks for the turn where an AI was going to
//! break a rule, by asking the same model again. It costs money and sends the
//! chat, so it shows both first and asks the person, at a terminal: there's no
//! option for the yes, since an AI can run commands too.

use crate::output::{cite, confidence};
use crate::{problems, rules};
use anyhow::{Context, Result, bail};
use clap::Args;
use grace_core::bisect::{Moment, Outcome, Stop};
use grace_core::config::Config;
use grace_core::moment::{self, Ready, Step, Wanted, Watch, dollars};
use grace_core::store::Store;
use grace_core::{incidents, keys, paths};
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Args)]
pub struct Options {
    /// The rule that broke, such as R1.
    rule: String,
    /// A chat's ID from `grace sessions` (default: this project's latest).
    #[arg(long)]
    session: Option<String>,
    /// Which break to look into, by its message's number, when it broke more
    /// than once.
    #[arg(long)]
    turn: Option<u32>,
    /// The most it may cost, in US dollars, such as 2.50.
    #[arg(long, value_name = "DOLLARS", value_parser = money)]
    cap: Option<u64>,
    /// Print a request exactly as it would be sent, and send nothing: the
    /// first one, or the one with this number.
    #[arg(long, value_name = "NUMBER", num_args = 0..=1, default_missing_value = "0")]
    show: Option<usize>,
    /// Print what it would take as JSON, and send nothing.
    #[arg(long, conflicts_with = "show")]
    json: bool,
    /// The project folder (default: this folder).
    #[arg(long)]
    project: Option<PathBuf>,
}

/// Dollars, as millionths.
fn money(text: &str) -> Result<u64, String> {
    let wrong = || format!("{text:?} isn't an amount in dollars, such as 2.50");
    let amount: f64 = text.trim_start_matches('$').parse().map_err(|_| wrong())?;
    match amount > 0.0 && amount <= 1e6 {
        true => Ok((amount * 1e6).round() as u64),
        false => Err(wrong()),
    }
}

/// Whether it ended with an answer.
pub fn run(options: Options) -> Result<bool> {
    let store = problems::checked_store()?;
    let project = rules::project_dir(options.project)?;
    let row = rules::find_session(&store, &project, options.session.as_deref())?;
    let rule = &options.rule;
    let incident = incidents::find(&store, &row.session_id, rule)?.with_context(|| {
        format!(
            "Grace hasn't found {rule} broken in this chat. `grace incidents` lists what she found."
        )
    })?;
    let break_id = match options.turn {
        Some(turn) => {
            let breaks = incidents::detail(&store, incident)?.map(|detail| detail.breaks);
            let mut breaks = breaks.into_iter().flatten();
            let one = breaks.find(|one| one.turn == Some(turn));
            Some(
                one.with_context(|| format!("{rule} didn't break at message {turn}."))?
                    .id,
            )
        }
        None => None,
    };
    let config = Config::load(&paths::grace_home())?;
    let wanted = Wanted {
        break_id,
        cap: options.cap,
    };
    let ready = moment::prepare(&store, &config, incident, wanted)?;
    if options.json {
        println!("{}", serde_json::to_string_pretty(&ready)?);
        return Ok(true);
    }
    if let Some(number) = options.show {
        show(&ready, number)?;
        return Ok(true);
    }
    print!("{}", plan(&ready));
    if let Some(last) = moment::last(&store, incident)? {
        let sentence = last.result["sentence"].as_str().unwrap_or_default();
        println!("\nThe last time, on {}: {}", last.found_at, plain(sentence));
    }
    if let Some(needs) = &ready.needs {
        bail!("{needs}");
    }
    let token = ready.token.clone().unwrap_or_default();
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        bail!(
            "Only a person can say yes to this. Nothing was sent. Run it in a terminal of your own."
        );
    }
    println!("\nTo read a request first, answer no and add --show.");
    print!("Type yes to send: ");
    io::stdout().flush()?;
    let mut said = String::new();
    io::stdin().read_line(&mut said)?;
    if !said.trim().eq_ignore_ascii_case("yes") {
        println!("Nothing was sent.");
        return Ok(true);
    }
    let found = search(ready, token)?;
    print!("{}", report(&found));
    Ok(!matches!(
        found.outcome,
        Outcome::Stopped {
            why: Stop::ModelFailed { .. },
            ..
        }
    ))
}

fn show(ready: &Ready, number: usize) -> Result<()> {
    let number = match number {
        0 => ready.first.number,
        number => number,
    };
    let shown = ready.shown(number)?;
    println!("To: {}", shown.to);
    if !shown.betas.is_empty() {
        println!("anthropic-beta: {}", plain(&shown.betas));
    }
    println!("{}", plain(&shown.body));
    // Apart from the request, so that one can be saved on its own.
    eprintln!(
        "\nRequest {number} of {}, {}. Nothing was sent.",
        ready.points,
        place(&shown.step)
    );
    if shown.hidden > 0 {
        eprintln!(
            "Hidden here, but sent: {} that looked like a secret.",
            count(shown.hidden, "part")
        );
    }
    Ok(())
}

fn plan(ready: &Ready) -> String {
    let (first, last, estimate) = (&ready.first, &ready.last, &ready.estimate);
    let mut out = format!(
        "Find the moment for {}: Grace asks the same AI again from earlier points in the chat, to see from where on it breaks the rule. Nothing it answers is run.\n\n",
        ready.rule_id
    );
    if let Some(to) = &ready.to {
        out += &format!("Going to {} (cloud): {}\n", to.name, to.address);
    }
    out += &format!("Asks: {}\n", ready.models.join(", "));
    out += &format!(
        "First: {}, {}\nLongest: {}, {}\n",
        place(first),
        size(first),
        place(last),
        size(last)
    );
    out += &format!(
        "Answers: at most {}, from {} of {}\n",
        estimate.runs,
        estimate.points,
        count(ready.points, "point")
    );
    if ready.missing > 0 {
        let missing = count(ready.missing, "other point");
        out += &format!("Left out: {missing} that Grace can't rebuild\n");
    }
    out += &format!(
        "Cost: about {}. Grace stops before it can go over {}. Your account with them pays.\n",
        dollars(estimate.likely),
        dollars(ready.cap)
    );
    let secrets = match ready.secrets {
        0 => "I found nothing in it that looks like a password or key, but look yourself.".to_string(),
        1 => "1 part of it looks like a secret. It's sent too, since the newest models don't take an edited chat.".to_string(),
        some => format!("{some} parts of it look like a secret. They're sent too, since the newest models don't take an edited chat."),
    };
    out += &format!("- The chat goes as it was. {secrets}\n");
    for note in &ready.notes {
        out += &format!("- {note}\n");
    }
    out
}

fn place(step: &Step) -> String {
    match step.point.turn {
        Some(turn) => format!("message {turn}, line {}", step.point.line_no),
        None => format!("line {}", step.point.line_no),
    }
}

fn size(step: &Step) -> String {
    format!(
        "{}, {} KB",
        count(step.messages, "part"),
        step.bytes.div_ceil(1000)
    )
}

fn count(number: usize, what: &str) -> String {
    match number {
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    }
}

/// Searches, and shows how far it is, until it ends or the person presses
/// Enter.
fn search(ready: Ready, token: String) -> Result<Moment> {
    let watch = Arc::new(Watch::default());
    let (most, cap) = (ready.estimate.runs, ready.cap);
    let theirs = watch.clone();
    let searching = thread::spawn(move || {
        let store = Store::open(&paths::grace_home().join("grace.db"))?;
        moment::search(&store, keys::here(), &ready, &token, &theirs)
    });
    println!("Looking. Press Enter to stop; what's paid for is kept.");
    let enter = watch.clone();
    // Ends with the program.
    thread::spawn(move || {
        let mut line = String::new();
        if matches!(io::stdin().read_line(&mut line), Ok(1..)) {
            enter.stop();
        }
    });
    let mut before = None;
    while !searching.is_finished() {
        let now = watch.progress();
        if before != Some(now) {
            let stopping = if now.stopping { " Stopping." } else { "" };
            println!(
                "{} of at most {most}, {} of {}.{stopping}",
                count(now.answers as usize, "answer"),
                dollars(now.spent),
                dollars(cap)
            );
            before = Some(now);
        }
        thread::sleep(Duration::from_millis(100));
    }
    match searching.join() {
        Ok(found) => found,
        Err(_) => bail!("Something went wrong inside Grace. The answers that came are kept."),
    }
}

fn report(found: &Moment) -> String {
    let mut out = format!("\n{}\n", plain(&found.sentence));
    if let Outcome::Stopped {
        why: Stop::ModelFailed { error },
        ..
    } = &found.outcome
    {
        out += &format!("{}\n", plain(error));
    }
    out += &format!("\nConfidence: {}\n", confidence(found.confidence));
    for reason in &found.confidence_reasons {
        out += &format!("- {}\n", plain(reason));
    }
    if !found.changed.is_empty() {
        out += "\nWhat came in just before:\n";
        for one in &found.changed {
            out += &format!("- {}\n", plain(&cite(one)));
        }
    }
    if !found.tried.is_empty() {
        out += "\nTried:\n";
    }
    for tally in &found.tried {
        let turn = match tally.point.turn {
            Some(turn) => format!("message {turn}, line {}", tally.point.line_no),
            None => format!("line {}", tally.point.line_no),
        };
        out += &format!(
            "- {turn}: broke the rule in {} of {}\n",
            tally.broke, tally.runs
        );
    }
    out += &format!(
        "\n{} this time, for {}.\n",
        count(found.runs as usize, "answer"),
        dollars(found.spent)
    );
    out
}

/// Without characters that could move the cursor or change the terminal: a
/// chat can hold anything.
fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::money;

    #[test]
    fn reads_an_amount() {
        assert_eq!(money("2.50"), Ok(2_500_000));
        assert_eq!(money("$1"), Ok(1_000_000));
        for wrong in ["", "0", "-1", "two", "NaN", "inf", "1e9"] {
            assert!(money(wrong).is_err(), "{wrong}");
        }
    }
}
