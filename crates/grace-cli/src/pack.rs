//! `grace pack`: a brief to paste into any chat (spec §8.7). The app's
//! Continue buttons are the main way to get one.

use crate::left_off;
use anyhow::Result;
use clap::Args;
use clap::builder::PossibleValuesParser;
use grace_core::ollama_proxy::thousands;
use grace_core::pack::{self, LeftOut, Target};
use grace_core::{listed, timefmt};

#[derive(Args)]
pub struct Options {
    /// A project's name or folder (default: the project you're in, or the
    /// one you worked on last).
    project: Option<String>,
    /// Where you'll paste it.
    #[arg(long = "for", value_name = "CHAT", default_value = "generic",
          value_parser = PossibleValuesParser::new(Target::ALL.map(Target::as_str)))]
    target: String,
    /// The most tokens it may take (default: what suits that chat).
    #[arg(long)]
    budget: Option<usize>,
    /// Don't read new session data first.
    #[arg(long)]
    no_scan: bool,
}

/// Prints the pack alone, so it can be piped, and what to know about it on
/// stderr.
pub fn run(options: Options) -> Result<()> {
    let store = left_off::store(options.no_scan)?;
    let project = left_off::project_for(&store, options.project)?;
    let target = Target::parse(&options.target).unwrap_or(Target::Generic);
    let pack = pack::for_project(&store, &project, target, options.budget, timefmt::now_ms())?;
    println!("{}", pack.text);
    eprintln!(
        "\nFor {}: about {} of {} tokens. {}",
        target.display_name(),
        thousands(pack.tokens),
        thousands(pack.budget),
        left_out(&pack.left_out)
    );
    Ok(())
}

fn left_out(left_out: &LeftOut) -> String {
    let count = |count: usize, one: &str, more: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        count => Some(format!("{count} {more}")),
    };
    let rules: Vec<&str> = left_out.rules.iter().map(|rule| rule.id.as_str()).collect();
    let parts = [
        (!rules.is_empty()).then(|| listed(&rules)),
        count(left_out.decisions.len(), "decision", "decisions"),
        count(
            left_out.profile.len(),
            "line of your profile",
            "lines of your profile",
        ),
        count(
            left_out.left_off.len(),
            "line on where you left off",
            "lines on where you left off",
        ),
    ];
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    match parts.is_empty() {
        true => "Nothing was left out.".into(),
        false => format!("Left out: {}.", parts.join("; ")),
    }
}
