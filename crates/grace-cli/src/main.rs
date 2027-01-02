//! `grace`: Grace's command line, for power users and automation (spec §7.2).
//! Everyday use happens in the desktop app; nothing here is needed to use Grace.

mod assets;
mod chat;
mod handoff;
mod hook;
mod left_off;
mod mcp;
mod memory;
mod moment;
mod output;
mod pack;
mod problems;
mod proxy;
mod quick_check;
mod rules;
mod safe_stop;
mod scoreboard;
mod suggest;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use grace_core::ToolId;
use grace_core::api::{self, ApiOptions};
use grace_core::discover::{self, DiscoveryEnv};
use grace_core::store::{SessionQuery, Store};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::{Command as Process, ExitCode};

#[derive(Parser)]
#[command(
    name = "grace",
    version,
    about = "Grace keeps your AIs on the same page. Everything stays on this computer."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show which AI tools are installed and where their chats are. Read-only.
    Doctor {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// List your AI chats, most recent first.
    Sessions {
        /// Only chats in this project folder.
        #[arg(long)]
        project: Option<String>,
        /// Only chats whose title, project or what you asked matches this text.
        #[arg(long)]
        search: Option<String>,
        /// How many chats to show.
        #[arg(long, default_value_t = 20)]
        limit: u32,
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
        /// Don't read new chats first.
        #[arg(long)]
        no_scan: bool,
    },
    /// Ask Grace about your chats, tasks, rules and decisions. An AI
    /// answers if you set one up in the app; otherwise you get what she found.
    Chat {
        /// The question. Leave it out to have a conversation.
        question: Option<String>,
        /// The project, by name or folder (default: the one this folder is in).
        #[arg(long)]
        project: Option<String>,
        /// Look in all projects.
        #[arg(long, conflicts_with = "project")]
        all: bool,
        /// Don't read new chats first.
        #[arg(long)]
        no_scan: bool,
    },
    /// Run Grace's web UI on this computer (for headless or remote machines).
    Serve {
        /// Port on 127.0.0.1; 0 picks a free one.
        #[arg(long, default_value_t = 0)]
        port: u16,
        /// Open it in your browser.
        #[arg(long)]
        open: bool,
        /// Use this access token instead of a random one.
        #[arg(long)]
        token: Option<String>,
        /// Also accept requests from this web origin (for UI development).
        #[arg(long = "allow-origin")]
        allow_origin: Vec<String>,
    },
    /// Set up project rules in .grace/keep.toml, importing them from AGENTS.md and CLAUDE.md.
    Init {
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Add, list or sync project rules.
    Keep {
        #[command(subcommand)]
        action: KeepAction,
    },
    /// Check that every rule reached the AI each time the chat changed: when it
    /// started, was summarised, resumed, switched model or got new rules. Exits
    /// with 1 when an important rule was lost, so it works in CI.
    Manifest {
        /// A chat's ID from `grace sessions` (default: this project's latest).
        #[arg(long)]
        session: Option<String>,
        /// Print JSON instead of a report.
        #[arg(long)]
        json: bool,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// List the changes Grace made to your files, newest first.
    Changes,
    /// Put a file back the way it was before one of Grace's changes.
    Undo {
        /// The change number, from `grace changes`.
        id: i64,
    },
    /// Record a project decision, such as \"Use PostgreSQL, not MySQL\".
    Decide {
        /// The decision, in plain words.
        text: String,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Grace's hook for Claude Code and Codex, and a test that each block
    /// works.
    Hook {
        #[command(subcommand)]
        action: HookAction,
    },
    /// What an AI can ask Grace while it works. Claude Code and Codex start
    /// this themselves, once you let them in the app's Settings.
    Mcp {
        /// claude-code, codex or antigravity.
        ai: String,
    },
    /// Find the moment an AI was going to break a rule, by asking the same
    /// model again. Shows what it would send and cost, then asks you.
    Moment(moment::Options),
    /// Why a rule broke in a chat: the sentence, the verdict, its confidence
    /// and the lines of the chat it rests on.
    Why {
        /// The rule, such as R1.
        rule: String,
        /// This project's latest chat (the default).
        #[arg(long, conflicts_with = "session")]
        last: bool,
        /// A chat's ID from `grace sessions`.
        #[arg(long)]
        session: Option<String>,
        /// Print JSON instead of a report.
        #[arg(long)]
        json: bool,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Say at which message a rule broke, when no check caught it, and see why.
    Flag {
        /// The rule, such as R1.
        rule: String,
        /// The number of the message where it broke, as the app shows it: a
        /// message is one of yours, with the AI's work on it.
        #[arg(long)]
        turn: u32,
        /// What went wrong, in plain words.
        note: Option<String>,
        /// This project's latest chat (the default).
        #[arg(long, conflicts_with = "session")]
        last: bool,
        /// A chat's ID from `grace sessions`.
        #[arg(long)]
        session: Option<String>,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Where you left off in a project: the last chat, what you last asked,
    /// files changed, open tasks and problems, and a next step.
    Resume {
        /// A project's name or folder (default: the project you're in, or
        /// the one you worked on last).
        project: Option<String>,
        /// Print JSON instead of a summary.
        #[arg(long)]
        json: bool,
        /// Don't read new chats first.
        #[arg(long)]
        no_scan: bool,
    },
    /// Carry on in another AI from where you left off. Grace writes a note,
    /// copies it, and opens the other AI with the note typed in; you press
    /// Enter. Exits with 1 when some rules wouldn't arrive and you haven't
    /// said what to do about them.
    Handoff(handoff::Options),
    /// A brief about a project to paste into ChatGPT, Claude, Gemini or any
    /// other chat: rules, decisions and where you left off.
    Pack(pack::Options),
    /// Use Ollama through Grace, so she can keep your chats and say when a
    /// model doesn't get your rules.
    Proxy {
        #[command(subcommand)]
        action: proxy::Action,
    },
    /// Whether save points are on in a project, and going back to one. A save
    /// point is a copy of your files.
    SafeStop(safe_stop::Options),
    /// A project's save points, newest first.
    Checkpoints {
        /// A project's name or folder (default: the project you're in, or
        /// the one you worked on last).
        #[arg(long)]
        project: Option<String>,
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
        /// Don't read new chats first.
        #[arg(long)]
        no_scan: bool,
    },
    /// Which AI suits a job, with the facts and how it did in your projects.
    Suggest {
        /// What you want to do, in your own words.
        job: String,
        /// Only ones that can be used for free.
        #[arg(long)]
        free: bool,
        /// Only ones that run on this computer.
        #[arg(long)]
        local: bool,
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
        /// Don't read new chats first.
        #[arg(long)]
        no_scan: bool,
    },
    /// How well each AI kept your rules, counted from your own chats.
    Scoreboard(scoreboard::Options),
    /// A project's tasks: each AI chat's task list, and yours.
    Tasks {
        #[command(subcommand)]
        action: Option<TasksAction>,
        /// A project's name or folder (default: the project you're in, or
        /// the one you worked on last).
        #[arg(long, global = true)]
        project: Option<String>,
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
        /// Don't read new chats first.
        #[arg(long, global = true)]
        no_scan: bool,
    },
    /// What your AIs wrote down for themselves that goes against the project's
    /// rules. Exits with 1 when there's something.
    Memory(memory::Options),
    /// Ask an AI a few short questions, to see whether it still knows the
    /// rules. Shows what that costs first, and asks you. Exits with 1 when it
    /// missed one.
    QuickCheck(quick_check::Options),
    /// The rules your AIs broke, newest first.
    Incidents {
        /// Only this project folder's.
        #[arg(long)]
        project: Option<PathBuf>,
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
    },
    /// Check the tests Grace saved with its fixes, in .grace/tests. Exits with
    /// 1 when one fails, so it fits CI.
    Test {
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum HookAction {
    /// What Claude Code runs: pre-tool-use or session-start. Reads Claude
    /// Code's input, answers on stdout, and always exits 0.
    ClaudeCode { event: String },
    /// What Codex runs: pre-tool-use or session-start. Reads Codex's input,
    /// answers on stdout, and always exits 0.
    Codex { event: String },
    /// What Antigravity runs: pre-tool-use or pre-invocation. Reads
    /// Antigravity's input, answers on stdout, and always exits 0.
    Antigravity { event: String },
    /// Put Grace's hooks into Antigravity's settings, for all your projects.
    /// Not tried in the real app yet. Shows what would change; --yes changes
    /// it, and you can undo it later.
    Add {
        /// antigravity. The other AIs get theirs with the Block switch.
        #[arg(value_parser = ["antigravity"])]
        ai: String,
        /// Make the change.
        #[arg(long)]
        yes: bool,
    },
    /// Try each rule's block on a step that breaks the rule; and check that a
    /// new chat gets where you left off, when that's on. Exits with 1 when one
    /// doesn't work.
    SelfTest {
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
        /// One hook command to test (default: the ones in the AIs' settings).
        #[arg(last = true, value_name = "COMMAND")]
        command: Vec<String>,
    },
    /// Take Grace's hooks out of the project's Claude Code settings. Shows
    /// what would change; --yes changes it, and you can undo it later.
    Remove {
        /// Every project Grace added its hooks to, and Codex's and
        /// Antigravity's settings.
        #[arg(long, conflicts_with = "project")]
        all: bool,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
        /// Make the change.
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum KeepAction {
    /// Add a rule in plain words.
    Add {
        /// The rule, such as \"Use pnpm, never npm.\"
        text: String,
        /// Mark it Important: Grace tells you when it gets lost, and it goes
        /// first where there isn't room for all your rules.
        #[arg(long)]
        pin: bool,
        /// What counts as breaking the rule, watched in every scan:
        /// bash_forbid=PATTERN, path_forbid=GLOB, text_forbid=PATTERN or
        /// require_before=FIRST => THEN. Blocking is turned on in the app.
        #[arg(long, value_name = "KIND=VALUE")]
        check: Option<String>,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// List the project's rules.
    List {
        /// Print JSON instead of a list.
        #[arg(long)]
        json: bool,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
    /// Show the rules block Grace keeps in AGENTS.md; with --yes, write it.
    Sync {
        /// Write the block (Grace keeps a backup you can undo).
        #[arg(long)]
        yes: bool,
        /// The project folder (default: this folder).
        #[arg(long)]
        project: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let started = std::time::Instant::now();
    // Claude Code and Codex run `grace hook AI EVENT` before tool calls. It
    // skips the argument parser, whose errors exit with 2: both take that as
    // a refusal, and a broken Grace must never stop someone's work.
    let args: Vec<OsString> = std::env::args_os().collect();
    if let [_, first, ai, event] = args.as_slice()
        && first == "hook"
        && let Some(ai) = hook::ai(ai)
        && !event.to_string_lossy().starts_with('-')
    {
        hook::answer(ai, event);
        return ExitCode::SUCCESS;
    }
    // The same for Safe stop's hooks.
    if let [_, first, rest @ ..] = args.as_slice()
        && first == "safe-stop-for"
    {
        safe_stop::answer(rest, started);
        return ExitCode::SUCCESS;
    }
    let cli = Cli::parse_from(args);
    if let Command::Hook {
        action: HookAction::SelfTest { project, command },
    } = cli.command
    {
        return match hook::self_test(project, command) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(err) => {
                eprintln!("Grace couldn't finish: {err:#}");
                ExitCode::from(2)
            }
        };
    }
    if let Command::Manifest {
        session,
        json,
        project,
    } = cli.command
    {
        return match rules::project_dir(project)
            .and_then(|dir| rules::manifest(&dir, session, json))
        {
            Ok(false) => ExitCode::SUCCESS,
            Ok(true) => ExitCode::from(1),
            Err(err) => {
                eprintln!("Grace couldn't finish: {err:#}");
                ExitCode::from(2)
            }
        };
    }
    if let Command::Test { project } = cli.command {
        return match rules::project_dir(project).and_then(|dir| problems::test(&dir)) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(err) => {
                eprintln!("Grace couldn't finish: {err:#}");
                ExitCode::from(2)
            }
        };
    }
    if let Command::Handoff(options) = cli.command {
        return match handoff::hand_off(options) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(err) => {
                eprintln!("Grace couldn't finish: {err:#}");
                ExitCode::from(2)
            }
        };
    }
    if let Command::Memory(options) = cli.command {
        return finished(memory::run(options));
    }
    if let Command::QuickCheck(options) = cli.command {
        return finished(quick_check::run(options));
    }
    let result = match cli.command {
        Command::Manifest { .. }
        | Command::Test { .. }
        | Command::Handoff(_)
        | Command::Memory(_)
        | Command::QuickCheck(_) => {
            unreachable!("handled above")
        }
        Command::Hook { action } => match action {
            HookAction::ClaudeCode { event } => {
                hook::answer(ToolId::ClaudeCode, event.as_ref());
                Ok(())
            }
            HookAction::Codex { event } => {
                hook::answer(ToolId::Codex, event.as_ref());
                Ok(())
            }
            HookAction::Antigravity { event } => {
                hook::answer(ToolId::Antigravity, event.as_ref());
                Ok(())
            }
            HookAction::Add { ai: _, yes } => hook::add_to_antigravity(yes),
            HookAction::SelfTest { .. } => unreachable!("handled above"),
            HookAction::Remove { all, project, yes } => hook::remove(all, project, yes),
        },
        Command::Mcp { ai } => mcp::serve(&ai),
        Command::SafeStop(options) => safe_stop::run(options),
        Command::Checkpoints {
            project,
            json,
            no_scan,
        } => safe_stop::checkpoints(project, json, no_scan),
        Command::Doctor { json } => doctor(json),
        Command::Sessions {
            project,
            search,
            limit,
            json,
            no_scan,
        } => sessions(project, search, limit, json, no_scan),
        Command::Chat {
            question,
            project,
            all,
            no_scan,
        } => chat::run(question, project, all, no_scan),
        Command::Suggest {
            job,
            free,
            local,
            json,
            no_scan,
        } => suggest::run(&job, free, local, json, no_scan),
        Command::Pack(options) => pack::run(options),
        Command::Proxy { action } => proxy::run(action),
        Command::Scoreboard(options) => scoreboard::run(options),
        Command::Serve {
            port,
            open,
            token,
            allow_origin,
        } => serve(port, open, token, allow_origin),
        Command::Init { project } => rules::project_dir(project).and_then(|dir| rules::init(&dir)),
        Command::Keep { action } => match action {
            KeepAction::Add {
                text,
                pin,
                check,
                project,
            } => rules::project_dir(project)
                .and_then(|dir| rules::add(&dir, &text, pin, check.as_deref())),
            KeepAction::List { json, project } => {
                rules::project_dir(project).and_then(|dir| rules::list(&dir, json))
            }
            KeepAction::Sync { yes, project } => {
                rules::project_dir(project).and_then(|dir| rules::sync(&dir, yes))
            }
        },
        Command::Moment(options) => return finished(moment::run(options)),
        Command::Why {
            rule,
            last: _,
            session,
            json,
            project,
        } => rules::project_dir(project).and_then(|dir| problems::why(&dir, &rule, session, json)),
        Command::Flag {
            rule,
            turn,
            note,
            last: _,
            session,
            project,
        } => rules::project_dir(project)
            .and_then(|dir| problems::flag(&dir, &rule, turn, note.as_deref(), session)),
        Command::Resume {
            project,
            json,
            no_scan,
        } => left_off::resume(project, json, no_scan),
        Command::Tasks {
            action,
            project,
            json,
            no_scan,
        } => match action {
            None => left_off::list_tasks(project, json, no_scan),
            Some(TasksAction::Add { text }) => left_off::add_task(&text, project, no_scan),
            Some(TasksAction::Done { id, undo }) => left_off::finish_task(id, undo, no_scan),
        },
        Command::Incidents { project, json } => problems::list(project, json),
        Command::Changes => rules::list_changes(),
        Command::Undo { id } => rules::undo(id),
        Command::Decide { text, project } => {
            rules::project_dir(project).and_then(|dir| rules::decide(&dir, &text))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Grace couldn't finish: {err:#}");
            eprintln!("Your data is safe. Try again, or run `grace doctor` to check your setup.");
            ExitCode::FAILURE
        }
    }
}

/// For commands that exit with 1 when something needs a look.
fn finished(fine: Result<bool>) -> ExitCode {
    match fine {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(err) => {
            eprintln!("Grace couldn't finish: {err:#}");
            ExitCode::from(2)
        }
    }
}

fn doctor(json: bool) -> Result<()> {
    let report = discover::doctor(&DiscoveryEnv::from_system());
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print!("{}", output::doctor(&report));
    }
    Ok(())
}

fn sessions(
    project: Option<String>,
    search: Option<String>,
    limit: u32,
    json: bool,
    no_scan: bool,
) -> Result<()> {
    let store = if no_scan {
        Store::open(&DiscoveryEnv::from_system().grace_home.join("grace.db"))?
    } else {
        rules::scanned_store()?.0
    };
    let filtered = search.is_some() || project.is_some();
    let rows = store.list_sessions(&SessionQuery {
        q: search,
        project,
        limit,
        ..SessionQuery::default()
    })?;
    if json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
    } else if rows.is_empty() && filtered {
        println!("No chats match.");
    } else if rows.is_empty() {
        println!("No chats yet. {}", left_off::how_to_start()?);
    } else {
        print!("{}", output::sessions(&rows, grace_core::timefmt::now_ms()));
    }
    Ok(())
}

fn serve(port: u16, open: bool, token: Option<String>, allow_origin: Vec<String>) -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
            .await
            .with_context(|| format!("couldn't use port {port} on 127.0.0.1"))?;
        let address = listener.local_addr()?;
        let token = token.unwrap_or_else(api::random_token);
        let env = DiscoveryEnv::from_system();
        let opts = ApiOptions {
            keys: grace_core::keys::here(),
            grace_home: env.grace_home.clone(),
            token: token.clone(),
            allowed_origins: allow_origin,
            discovery: env,
            ui: Some(assets::ui()),
            // This program is Grace's CLI: fixes and blocks copy it for
            // Claude Code's hooks to run.
            cli: std::env::current_exe().ok(),
        };
        let url = format!("http://{address}/#token={token}");
        println!("Grace is running at {url}");
        println!("Keep this window open while you use Grace. Press Ctrl+C to stop.");
        if open {
            open_browser(&url);
        }
        let shutdown = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        api::run(listener, api::router(opts), shutdown).await?;
        Ok(())
    })
}

fn open_browser(url: &str) {
    let opened = if cfg!(windows) {
        Process::new("cmd").args(["/C", "start", "", url]).spawn()
    } else if cfg!(target_os = "macos") {
        Process::new("open").arg(url).spawn()
    } else {
        Process::new("xdg-open").arg(url).spawn()
    };
    if opened.is_err() {
        println!("Couldn't open a browser. Copy the address above into one.");
    }
}

#[derive(Subcommand)]
enum TasksAction {
    /// Add a task of your own to the project.
    Add {
        /// What to do.
        text: String,
    },
    /// Mark one of your tasks done.
    Done {
        /// The task's number, from `grace tasks`.
        id: i64,
        /// Mark it not done again.
        #[arg(long)]
        undo: bool,
    },
}
