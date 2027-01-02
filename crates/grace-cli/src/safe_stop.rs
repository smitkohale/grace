//! `grace safe-stop` and `grace checkpoints` (spec §8.8), and the hooks that
//! make checkpoints. Going back asks the person, at a terminal: there's no
//! option for it, since an AI can run commands too.

use crate::{hook, left_off, rules};
use anyhow::{Result, bail};
use clap::{Args, Subcommand};
use grace_core::checkpoints::{self, Checkpoint, Preview, Reason, What, Why};
use grace_core::codex_settings::HookState;
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::hook::{HookInput, Reply, reply_json};
use grace_core::hooks::Hooks;
use grace_core::safe_stop::{self, Event, State};
use grace_core::store::ProjectRow;
use grace_core::{paths, resume, timefmt};
use std::ffi::OsString;
use std::io::{self, IsTerminal, Read, Write};
use std::path::Path;
use std::time::Instant;

/// How many files a preview names.
const SHOWN: usize = 40;

#[derive(Args)]
pub struct Options {
    #[command(subcommand)]
    action: Option<Action>,
    /// A project's name or folder (default: the project you're in, or the
    /// one you worked on last).
    #[arg(long, global = true)]
    project: Option<String>,
    /// Print JSON instead of a summary.
    #[arg(long)]
    json: bool,
    /// Don't read new chats first.
    #[arg(long, global = true)]
    no_scan: bool,
}

#[derive(Subcommand)]
enum Action {
    /// Show what turning save points on would change; with --yes, turn them on.
    On {
        /// Turn them on (you can undo it later).
        #[arg(long)]
        yes: bool,
    },
    /// Show what turning save points off would change; with --yes, turn them
    /// off.
    Off {
        /// Turn them off (you can undo it later).
        #[arg(long)]
        yes: bool,
    },
    /// Go back to a save point. Shows what would change, then asks you.
    Back {
        /// The save point, as `grace checkpoints` names it.
        checkpoint: String,
    },
}

// ---- The hooks ----

/// Answers one call of Safe stop's hooks: `args` are the AI and the event.
/// Whatever goes wrong, it says nothing, so the work goes on.
pub fn answer(args: &[OsString], started: Instant) {
    // Read everything first, so the AI never writes into a closed pipe.
    let mut input = Vec::new();
    let read = io::stdin().read_to_end(&mut input);
    let [ai, event] = args else { return };
    let event = event.to_str().and_then(Event::named);
    let (Ok(_), Some(ai), Some((event, name))) = (read, hook::ai(ai), event) else {
        return;
    };
    let Ok(input) = serde_json::from_slice::<HookInput>(&input) else {
        return;
    };
    let said = safe_stop::hook(ai, event, input, &paths::grace_home(), started);
    if let Some(json) = said.and_then(|text| reply_json(&Reply::Context(text), name)) {
        let _ = writeln!(io::stdout().lock(), "{json}");
    }
}

// ---- The commands ----

fn hooks() -> Result<Hooks> {
    let env = DiscoveryEnv::from_system();
    Ok(Hooks::new(&env, &Config::load(&env.grace_home)?, None))
}

pub fn run(options: Options) -> Result<()> {
    let store = left_off::store(options.no_scan)?;
    let project = left_off::project_for(&store, options.project)?;
    match options.action {
        None => show(&project, options.json),
        Some(Action::On { yes }) => switch(&project, true, yes),
        Some(Action::Off { yes }) => switch(&project, false, yes),
        Some(Action::Back { checkpoint }) => {
            let card = resume::card(&store, project.id).ok().flatten();
            go_back(&project, &checkpoint, card.as_ref())
        }
    }
}

/// `grace checkpoints`.
pub fn checkpoints(project: Option<String>, json: bool, no_scan: bool) -> Result<()> {
    let store = left_off::store(no_scan)?;
    let project = left_off::project_for(&store, project)?;
    let found = checkpoints::list(Path::new(&project.path))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&found)?);
    } else if found.is_empty() {
        println!("There are no save points of {} yet.", project.name);
    } else {
        found.iter().for_each(|one| println!("{}", line(one)));
        println!(
            "\nTo go back to one: `grace safe-stop back ID`. It shows what would change first."
        );
    }
    Ok(())
}

/// "1 file", "3 files".
fn many(count: usize, what: &str) -> String {
    let end = if count == 1 { "" } else { "s" };
    format!("{count} {what}{end}")
}

fn when(ms: i64) -> String {
    let at = timefmt::format_rfc3339_ms(ms);
    format!("{} {} UTC", &at[..10], &at[11..16])
}

fn line(one: &Checkpoint) -> String {
    let why = match one.reason {
        Reason::SessionStart => "a chat started",
        Reason::RiskyCommand => "before a risky command",
        Reason::BeforeRestore => "before going back",
        Reason::Asked => "you made it, or an AI asked you to step in",
    };
    format!("{}  {}  {why}", one.id, when(one.made_ms))
}

fn show(project: &ProjectRow, json: bool) -> Result<()> {
    let state = safe_stop::state(&hooks()?, Path::new(&project.path), timefmt::now_ms())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&state)?);
        return Ok(());
    }
    let (name, on) = (&project.name, if state.on { "on" } else { "off" });
    println!("Save points are {on} in {name}.");
    print_details(&state);
    Ok(())
}

fn print_details(state: &State) {
    if let Some(why) = &state.unavailable {
        println!("They can't work here: {why}");
    }
    for runs in &state.runs {
        let app = runs.tool.display_name();
        match runs.state {
            HookState::On => {}
            HookState::Off => {
                println!(
                    "{app} doesn't have Grace's hooks for them. Turn save points off and on again."
                )
            }
            HookState::SwitchedOff => println!("Grace's hooks for them are switched off in {app}."),
            HookState::Waiting => println!(
                "{app} waits for your Trust: open Settings > Hooks there, and press Trust beside Grace's."
            ),
        }
    }
    if let Some(cut_off) = &state.cut_off {
        println!(
            "Going back stopped partway. Some files may be missing from the project. They're in:"
        );
        for folder in &cut_off.folders {
            println!("  {}", folder.display());
        }
        if let Some(id) = &cut_off.bring_back {
            println!("Bring them back with `grace safe-stop back {id}`.");
        }
    }
    if let Some(asked) = &state.asked {
        let who = asked.ai.map_or("An AI", |ai| ai.display_name());
        let why = asked.text.as_deref().unwrap_or("It didn't say why.");
        println!("{who} asked you to step in: {why}");
    }
    if let Some(newest) = state.missed.first() {
        let why = newest.text.as_deref().unwrap_or_default();
        println!(
            "Times in the last 7 days that work went ahead without a save point: {}. The latest: {why}",
            state.missed.len()
        );
    }
    match state.checkpoints.as_slice() {
        [] => {}
        [newest, ..] => println!(
            "{}, the newest from {}. `grace checkpoints` lists them.",
            many(state.checkpoints.len(), "save point"),
            when(newest.made_ms)
        ),
    }
}

fn switch(project: &ProjectRow, on: bool, yes: bool) -> Result<()> {
    let hooks = hooks()?;
    let (name, word) = (&project.name, if on { "on" } else { "off" });
    if !yes {
        let plan = safe_stop::plan(&hooks, project, on)?;
        if plan.changes.is_empty() {
            println!("Save points are {word} in {name} already.");
            return Ok(());
        }
        println!("{}\nGrace would change:", plan.summary);
        for change in &plan.changes {
            let only = match change.optional {
                true => " (only in the app)",
                false => "",
            };
            println!("  {}{only}\n    {}.", change.path, change.summary);
        }
        if on {
            println!(
                "The copies stay on this computer, in the project's .git folder. Only `git push --mirror` would send them along."
            );
        }
        println!("Nothing was changed. Run again with --yes to do it; you can undo it later.");
        return Ok(());
    }
    let (mut store, _) = rules::open_store()?;
    let done = safe_stop::apply(&mut store, &hooks, project, on, &[], timefmt::now_ms())?;
    println!("Save points are {word} in {name}.");
    // Each file is a change of its own, and one alone leaves the others.
    let changes = done.switch.changes.iter().rev();
    let undo: Vec<String> = changes
        .map(|change| format!("`grace undo {}`", change.id))
        .collect();
    if !undo.is_empty() {
        println!("Undo with {}.", undo.join(" and "));
    }
    if let Some(problem) = done.problem {
        println!("The first save point couldn't be made: {problem}");
    }
    if on {
        let state = safe_stop::state(&hooks, Path::new(&project.path), timefmt::now_ms())?;
        print_details(&state);
    }
    Ok(())
}

fn print_preview(preview: &Preview) {
    println!("Going back to {}:", when(preview.checkpoint.made_ms));
    for file in preview.files.iter().take(SHOWN) {
        let what = match file.what {
            What::Changes => "changes",
            What::Appears => "comes back",
            What::Goes => "goes",
        };
        println!("  {what:<10}  {}", file.path);
    }
    if let Some(more) = preview
        .files
        .len()
        .checked_sub(SHOWN)
        .filter(|&more| more > 0)
    {
        println!("  and {} more", many(more, "file"));
    }
    if !preview.staged.is_empty() {
        println!(
            "Git's list of changes ready to save changes for {}.",
            many(preview.staged.len(), "file")
        );
    }
    if preview.commits_since > 0 {
        println!("Commits made since then stay: {}.", preview.commits_since);
    }
    let left = preview
        .left_alone
        .iter()
        .filter(|one| one.why != Why::Ignored);
    for one in left.take(SHOWN) {
        println!("  stays as it is: {}", one.path);
    }
}

fn go_back(project: &ProjectRow, id: &str, card: Option<&resume::Card>) -> Result<()> {
    let folder = Path::new(&project.path);
    let preview = checkpoints::preview(folder, id)?;
    if preview.is_empty() {
        println!("The files are as they were at that save point already.");
        return Ok(());
    }
    print_preview(&preview);
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        bail!(
            "Only a person can go back. Nothing was changed. Run this in a terminal of your own, or use the Grace app."
        );
    }
    println!("\nStop the AI in this project first. You can undo this afterwards.");
    print!("Type yes to go back: ");
    io::stdout().flush()?;
    let mut said = String::new();
    io::stdin().read_line(&mut said)?;
    if !said.trim().eq_ignore_ascii_case("yes") {
        println!("Nothing was changed.");
        return Ok(());
    }
    let home = paths::grace_home();
    let now = timefmt::now_ms();
    let went = safe_stop::go_back(&home, folder, id, &preview.seen, true, card, now)?;
    println!("The files are back as they were.");
    if let Some(undo) = &went.restored.undo {
        println!("To undo this: `grace safe-stop back {}`.", undo.id);
    }
    if let Some(kept) = &went.restored.kept {
        println!("The files from before are also in {}.", kept.display());
    }
    if let Some(problem) = &went.problem {
        println!("Tell the AI yourself that you went back. Grace couldn't: {problem}");
    }
    Ok(())
}
