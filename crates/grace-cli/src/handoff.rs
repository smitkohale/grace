//! `grace handoff`: carrying on in another AI, from the terminal (spec §8.5).
//! The app's Continue button is the main way in.

use crate::left_off;
use anyhow::Result;
use clap::Args;
use clap::builder::{PossibleValuesParser, TypedValueParser};
use grace_core::config::Config;
use grace_core::connect::PlannedChange;
use grace_core::discover::DiscoveryEnv;
use grace_core::handoff::{self, Plan};
use grace_core::open_in::App;
use grace_core::{ToolId, listed, process, timefmt};
use std::io::Write;
use std::process::Stdio;

#[derive(Args)]
pub struct Options {
    /// A project's name or folder (default: the project you're in, or the
    /// one you worked on last).
    project: Option<String>,
    /// The AI to carry on in.
    #[arg(long, value_name = "AI", value_parser = ai())]
    to: ToolId,
    /// Carry on from the last session with this AI.
    #[arg(long, value_name = "AI", value_parser = ai())]
    from: Option<ToolId>,
    /// Carry on from the last session (the default).
    #[arg(long)]
    last: bool,
    /// If some rules wouldn't arrive, put them where the other AI loads them.
    /// You can undo it later.
    #[arg(long, conflicts_with = "without_rules")]
    yes: bool,
    /// Go on even if some rules won't arrive.
    #[arg(long)]
    without_rules: bool,
    /// Only print the note. Nothing is copied or opened.
    #[arg(long)]
    print: bool,
    /// Don't read new session data first.
    #[arg(long)]
    no_scan: bool,
}

fn ai() -> impl TypedValueParser<Value = ToolId> {
    PossibleValuesParser::new(["claude-code", "codex", "antigravity"]).map(|name| {
        match name.as_str() {
            "codex" => ToolId::Codex,
            "antigravity" => ToolId::Antigravity,
            _ => ToolId::ClaudeCode,
        }
    })
}

/// Hands the project's work over. Returns `false` when it didn't, because
/// some rules wouldn't arrive.
pub fn hand_off(options: Options) -> Result<bool> {
    let Options { to, from, .. } = options;
    let env = DiscoveryEnv::from_system();
    let mut store = left_off::store(options.no_scan)?;
    let project = left_off::project_for(&store, options.project)?;
    // Another program can read what's printed, so that's only the note then.
    let say = |text: &str| match options.print {
        true => eprintln!("{text}"),
        false => println!("{text}"),
    };

    let plan = handoff::plan(&store, &env, &project, to, from)?;
    let decided = options.yes || options.without_rules;
    if let Some(text) = left_behind(&plan)
        && !decided
    {
        say(&text);
        return Ok(false);
    }
    let now = timefmt::now_ms();
    let started = handoff::start(&mut store, &env, &project, to, from, options.yes, now)?;
    for change in &started.made.changes {
        let (path, id) = (&change.path, change.id);
        let verb = match change.created_file {
            true => "Created",
            false => "Changed",
        };
        say(&format!("{verb} {path}. Undo with `grace undo {id}`.\n"));
    }
    println!("{}", started.handoff.note);

    if !options.print {
        let copied = copy(&started.handoff.note);
        let opening = handoff::opening(&env, &started.handoff);
        let opened = opening.and_then(|opening| match opening.start() {
            Ok(()) => Some((opening.app, opening.filled)),
            Err(err) => {
                let app = opening.app.display_name();
                println!("\nGrace couldn't open {app}: {err:#}");
                None
            }
        });
        println!("\n{}", what_to_do(to, &project.path, copied, opened));
    }
    if !Config::load(&env.grace_home)?.tool_enabled(to) {
        say(&format!(
            "\nGrace isn't reading {}'s sessions, so she can't check what arrives. You can turn that on in Grace.",
            to.display_name()
        ));
    }
    Ok(true)
}

/// Which rules and decisions the other AI wouldn't get, what Grace would
/// change about it, and how to go on. `None` when it gets them all.
fn left_behind(plan: &Plan) -> Option<String> {
    let all = plan.rules.iter().chain(&plan.decisions);
    let missing = all.filter(|one| !one.loads).map(|one| one.id.as_str());
    let missing: Vec<&str> = missing.collect();
    if missing.is_empty() {
        return None;
    }
    let mut text = format!(
        "{} wouldn't get {}.\n",
        plan.to.display_name(),
        listed(&missing)
    );
    if let Some(advice) = &plan.advice {
        text += &format!("{advice}\n");
    }
    if plan.changes.is_empty() {
        text += "\nNothing was opened. Put that right and run this again, or go on without them with --without-rules.";
        return Some(text);
    }
    text += "\nGrace would change this first:\n";
    for change in &plan.changes {
        text += &format!("\n  {}\n{}", change.path, changed(change));
    }
    text += "\nNothing was changed or opened. Run this again with --yes to change it and carry on (you can undo it later), or go on without them with --without-rules.";
    Some(text)
}

/// What a change takes out and puts in, for the terminal.
pub(crate) fn changed(change: &PlannedChange) -> String {
    let before = change.before.as_deref().unwrap_or_default();
    let lines = changed_lines(before, &change.after).into_iter();
    lines.map(|line| format!("    {line}\n")).collect()
}

/// The lines a change takes out and puts in, from the first one that differs
/// to the last.
fn changed_lines(before: &str, after: &str) -> Vec<String> {
    let before: Vec<&str> = before.lines().collect();
    let after: Vec<&str> = after.lines().collect();
    let same = |(old, new): &(&&str, &&str)| old == new;
    let start = before.iter().zip(&after).take_while(same).count();
    let (before, after) = (&before[start..], &after[start..]);
    let backwards = before.iter().rev().zip(after.iter().rev());
    let end = backwards.take_while(same).count();
    let gone = before[..before.len() - end].iter();
    let new = after[..after.len() - end].iter();
    gone.map(|line| format!("- {line}"))
        .chain(new.map(|line| format!("+ {line}")))
        .collect()
}

/// Puts text on the clipboard with the program this computer has for it.
fn copy(text: &str) -> bool {
    let programs: &[&[&str]] = if cfg!(windows) {
        &[&["clip"]]
    } else if cfg!(target_os = "macos") {
        &[&["pbcopy"]]
    } else {
        &[
            &["wl-copy"],
            &["xclip", "-selection", "clipboard"],
            &["xsel", "--input", "--clipboard"],
        ]
    };
    let bytes: Vec<u8> = if cfg!(windows) {
        // `clip` reads UTF-16. It would keep a byte order mark as a letter.
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    } else {
        text.into()
    };
    programs.iter().any(|program| {
        let mut command = process::command(program[0]);
        command
            .args(&program[1..])
            // What a Mac goes by to tell what these bytes are.
            .env("LC_CTYPE", "UTF-8")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let Ok(mut started) = command.spawn() else {
            return false;
        };
        let mut input = started.stdin.take();
        let written = input.as_mut().map(|input| input.write_all(&bytes));
        drop(input);
        let ended = started.wait();
        matches!(written, Some(Ok(()))) && ended.is_ok_and(|status| status.success())
    })
}

/// What's left for the person, now that the note is there. `opened` says
/// which app, and whether its link had the note.
fn what_to_do(to: ToolId, folder: &str, copied: bool, opened: Option<(App, bool)>) -> String {
    let tool = to.display_name();
    let copied = match copied {
        true => "The note is copied.",
        false => "Grace couldn't copy the note, so copy it from here.",
    };
    let rest = match opened {
        Some((app, true)) => format!(
            "Grace is opening {} with it. If the message box is empty, paste it. Then press Enter.",
            app.display_name()
        ),
        Some((app, false)) => format!(
            "Grace is opening {}. Start a new {tool} chat there, paste the note and press Enter.",
            app.display_name()
        ),
        None => {
            format!("Start a new {tool} chat in {folder}, paste the note and press Enter.")
        }
    };
    format!("{copied} {rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_shows_only_the_lines_that_differ() {
        let before = "# Notes\n\n- [R1] Use npm.\n- [R2] Test first.\n";
        let after = "# Notes\n\n- [R1] Use pnpm.\n- [R3] Ask first.\n- [R2] Test first.\n";
        assert_eq!(
            changed_lines(before, after),
            [
                "- - [R1] Use npm.",
                "+ - [R1] Use pnpm.",
                "+ - [R3] Ask first."
            ]
        );
        assert_eq!(changed_lines("", "@AGENTS.md\n"), ["+ @AGENTS.md"]);
        assert_eq!(changed_lines("a\nb\na\n", "a\n"), ["- b", "- a"]);
        assert_eq!(changed_lines("a\r\n", "a\r\nb\r\n"), ["+ b"]);
        assert_eq!(changed_lines(before, before), [""; 0]);
    }

    #[test]
    fn says_what_is_left_to_do() {
        let say = |copied, opened| what_to_do(ToolId::Codex, r"C:\Maple & Moss", copied, opened);
        assert_eq!(
            say(true, Some((App::VsCode, true))),
            "The note is copied. Grace is opening VS Code with it. If the message box is empty, paste it. Then press Enter."
        );
        assert_eq!(
            say(true, Some((App::Codex, false))),
            "The note is copied. Grace is opening the Codex app. Start a new Codex chat there, paste the note and press Enter."
        );
        assert_eq!(
            say(false, None),
            r"Grace couldn't copy the note, so copy it from here. Start a new Codex chat in C:\Maple & Moss, paste the note and press Enter."
        );
    }
}
