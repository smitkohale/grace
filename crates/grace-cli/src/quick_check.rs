//! `grace quick-check`: whether an AI still knows the rules (spec §8.8). It
//! spends the person's own tokens, so it always shows the cost and asks.

use crate::chat::yes;
use crate::{hook, left_off, rules};
use anyhow::{Context, Result};
use clap::Args;
use grace_core::discover::DiscoveryEnv;
use grace_core::quick_ask::{self as quick, Done, Ready, Wanted};
use grace_core::quick_check::Mark;
use std::ffi::OsStr;
use std::path::Path;

#[derive(Args)]
pub struct Options {
    /// A project's name or folder (default: the project you're in, or the one
    /// you worked on last).
    #[arg(long)]
    project: Option<String>,
    /// claude-code or codex (default: the one your latest chat is with).
    #[arg(long)]
    ai: Option<String>,
    /// Ask a copy of this chat: an ID from `grace sessions` (default: the
    /// project's latest). The chat itself stays as it is.
    #[arg(long, conflicts_with = "new")]
    session: Option<String>,
    /// Ask in a new chat, to see whether the rules arrive at all.
    #[arg(long)]
    new: bool,
}

/// Returns false when the AI missed a rule.
pub fn run(options: Options) -> Result<bool> {
    let ai = options
        .ai
        .as_deref()
        .map(|ai| hook::ai(OsStr::new(ai)).context("Name the AI: claude-code or codex."));
    let ai = ai.transpose()?;
    let store = left_off::store(false)?;
    let project = left_off::project_for(&store, options.project)?;
    let session = options.session.map(|id| {
        let found = rules::find_session(&store, Path::new(&project.path), Some(&id))?;
        anyhow::Ok(found.id)
    });
    let wanted = Wanted {
        ai,
        session: session.transpose()?,
        new_chat: options.new,
    };
    let env = DiscoveryEnv::from_system();
    let ready = quick::prepare(&store, &env, &project, wanted)?;
    println!("{}", shown(&ready, &project.name));
    if !yes("\nAsk now? [y/N] ")? {
        println!("Nothing was asked.");
        return Ok(true);
    }
    println!("Asking. This can take a few minutes.");
    let done = quick::ask(&store, &project, &ready, &ready.token)?;
    println!("\n{}", result(&done));
    Ok(done.outcome.missed.is_empty() || !done.outcome.counts)
}

fn shown(ready: &Ready, project: &str) -> String {
    let app = ready.plan.ai.display_name();
    let place = match &ready.session {
        Some(chat) => {
            let title = chat.title.as_deref().unwrap_or(&chat.session_id);
            format!("a copy of your {app} chat “{title}”. The chat itself stays as it is")
        }
        None => format!("a new {app} chat"),
    };
    let prompt: Vec<String> = ready
        .plan
        .prompt
        .lines()
        .map(|line| format!("  {line}").trim_end().to_string())
        .collect();
    format!(
        "{project}: Grace would ask this in {place}.\n\n{}\n\n{}",
        prompt.join("\n"),
        ready.plan.cost.sentence
    )
}

fn result(done: &Done) -> String {
    let mut lines = vec![done.outcome.summary.clone()];
    for answer in &done.outcome.answers {
        let mark = match answer.mark {
            Mark::Right => "Right",
            Mark::Wrong => "Wrong",
            Mark::DidntKnow => "Didn't know",
            Mark::NoAnswer => "No answer",
        };
        let question = &answer.question;
        lines.push(format!(
            "\n  {}  {mark}: {}",
            question.rule_id, question.text
        ));
        if let Some(said) = &answer.said {
            // R10: an AI's words are kept apart from what Grace knows.
            lines.push(format!("      model opinion: “{said}”"));
        }
    }
    if let Some(tokens) = done.outcome.tokens {
        lines.push(format!("\nIt took {tokens} tokens."));
    }
    lines.join("\n")
}
