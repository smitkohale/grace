//! `grace hook`: what Claude Code and Codex run before tool calls and when a
//! session starts or is compacted, and a test that it works.

use crate::rules;
use anyhow::{Context, Result, bail};
use grace_core::claude_settings::{self, HookPlan};
use grace_core::codex_settings::{self, CodexHooks, HookStates};
use grace_core::config::Config;
use grace_core::discover::DiscoveryEnv;
use grace_core::hook::{self, HookInput, SelfTestResult, codex};
use grace_core::hooks::Hooks;
use grace_core::keep::Keep;
use grace_core::store::Store;
use grace_core::{ToolId, ask, briefs, changes, listed, paths, safe_stop};
use std::ffi::OsStr;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// The AI in `grace hook AI EVENT`.
pub fn ai(name: &OsStr) -> Option<ToolId> {
    match name.to_str()? {
        "claude-code" => Some(ToolId::ClaudeCode),
        "codex" => Some(ToolId::Codex),
        _ => None,
    }
}

/// Answers one hook call of `ai`: `pre-tool-use` or `session-start`.
/// Whatever goes wrong, it says nothing, so the call goes ahead; the reason
/// goes to Grace's hook log.
pub fn answer(ai: ToolId, event: &OsStr) {
    // Read everything first, so the AI never writes into a closed pipe.
    let mut input = Vec::new();
    let read = io::stdin().read_to_end(&mut input);
    let event = match event.to_str() {
        Some("pre-tool-use") => "PreToolUse",
        Some("session-start") => "SessionStart",
        _ => return,
    };
    let grace_home = paths::grace_home();
    let parsed = read
        .map_err(anyhow::Error::from)
        .and_then(|_| Ok(serde_json::from_slice::<HookInput>(&input)?))
        .with_context(|| format!("Grace couldn't read what {} sent", ai.display_name()));
    let input = match parsed {
        Ok(input) => input,
        Err(err) => return hook::unreadable(ai, event, err, &grace_home),
    };
    let reply = match (ai, event) {
        (ToolId::Codex, "PreToolUse") => codex::pre_tool_use(&input, &grace_home),
        (ToolId::Codex, _) => codex::session_start(&input, &grace_home),
        (_, "PreToolUse") => hook::pre_tool_use(&input, &grace_home),
        _ => hook::session_start(&input, &grace_home),
    };
    if let Some(json) = hook::reply_json(&reply, event) {
        let _ = writeln!(io::stdout().lock(), "{json}");
    }
}

/// Tests Grace's hooks in the AIs that she reads: that each rule with Block on
/// refuses a sample call, and that a new session gets the project's brief when
/// it's on. With a `command` it tests only that one, as a hook. `Ok(false)`
/// when something doesn't work or couldn't be tested.
pub fn self_test(project: Option<PathBuf>, command: Vec<String>) -> Result<bool> {
    let folder = rules::project_dir(project)?;
    let with_rules = hook::find_project(&folder);
    let mut tests = Vec::new();
    if command.is_empty() {
        let env = DiscoveryEnv::from_system();
        let hooks = Hooks::new(&env, &Config::load(&env.grace_home)?, None);
        let around = nearest_project(&folder, &hooks.grace_home);
        for ai in hooks.ais.clone() {
            let blocks = match &with_rules {
                Some(project) => hooks.self_test(ai, project)?,
                None => Vec::new(),
            };
            let states = (ai == ToolId::Codex).then(|| hooks.states_in_codex());
            tests.push(Tested {
                ai,
                blocks,
                unasked: states.and_then(HookStates::check_problem),
                note: hooks.test_note(ai, &around),
                unsent: states.and_then(HookStates::note_problem),
            });
        }
    } else if let Some(project) = &with_rules {
        let codex = command.iter().any(|word| word == "codex");
        let ai = match codex {
            true => ToolId::Codex,
            false => ToolId::ClaudeCode,
        };
        tests.push(Tested {
            ai,
            blocks: hook::self_test(ai, project, &|_| Ok(command.clone()))?,
            unasked: None,
            note: None,
            unsent: None,
        });
    }
    tests.retain(|test| !test.blocks.is_empty() || test.note.is_some());
    if tests.is_empty() {
        if with_rules.is_none() {
            bail!(
                "{} has no rules yet. Run `grace init` there first.",
                folder.display()
            );
        }
        println!("No rule has Block on, so there's nothing to test.");
        return Ok(true);
    }
    let mut all_well = true;
    for (n, test) in tests.iter().enumerate() {
        if tests.len() > 1 {
            let space = if n > 0 { "\n" } else { "" };
            println!("{space}{}", test.ai.display_name());
        }
        all_well &= test.print();
    }
    Ok(all_well)
}

/// What the self-test found out about one AI.
struct Tested {
    ai: ToolId,
    blocks: Vec<SelfTestResult>,
    /// Why the AI doesn't ask Grace about a call, although her hook works.
    unasked: Option<String>,
    /// Whether a new session gets the note, when that's on.
    note: Option<Result<(), String>>,
    unsent: Option<String>,
}

impl Tested {
    /// Prints it; whether everything works.
    fn print(&self) -> bool {
        let mut works = self.blocks.is_empty() || print_blocks(&self.blocks);
        if let Some(why) = self.unasked.as_ref().filter(|_| works) {
            println!("{why}");
            works = false;
        }
        let not = "A new session doesn't get the note on where you left off.";
        match (&self.note, &self.unsent) {
            (None, _) => return works,
            (Some(Ok(())), None) => {
                println!("A new session gets the note on where you left off.");
                return works;
            }
            (Some(Ok(())), Some(why)) => println!("{not} {why}"),
            (Some(Err(why)), _) => println!(
                "{not} {why}\nTo repair it, turn it off and on again on the project's Overview tab in Grace."
            ),
        }
        false
    }
}

/// The nearest folder at or above `folder` with rules, with Grace's hooks or
/// with its brief on, or else `folder`. The brief can be on in a project
/// without rules, inside one that has them.
fn nearest_project(folder: &Path, grace_home: &Path) -> PathBuf {
    folder
        .ancestors()
        .find(|dir| {
            Keep::path_for(dir).is_file()
                || claude_settings::installed_in(dir)
                    .is_ok_and(|hooks| hooks != HookPlan::default())
                || briefs::is_on(grace_home, dir)
                || safe_stop::is_on(grace_home, dir)
        })
        .unwrap_or(folder)
        .to_path_buf()
}

/// Prints what each block did with its sample call; whether all refused.
fn print_blocks(results: &[SelfTestResult]) -> bool {
    for result in results {
        let status = match (result.refused, result.sample.is_empty()) {
            (true, _) => "refused",
            (false, false) => "let through",
            (false, true) => "not tested",
        };
        let line = format!("{}  {status:<11}  {}", result.rule_id, result.sample);
        println!("{}", line.trim_end());
        if !result.refused {
            println!("    {}", result.message);
        }
    }
    let refused = results.iter().filter(|result| result.refused).count();
    let (blocks, their) = match results.len() {
        1 => ("block", "its"),
        _ => ("blocks", "their"),
    };
    println!(
        "{refused} of {} {blocks} refused {their} sample call.",
        results.len()
    );
    let through: Vec<&str> = results
        .iter()
        .filter(|result| !result.refused && !result.sample.is_empty())
        .map(|result| result.rule_id.as_str())
        .collect();
    if !through.is_empty() {
        let ids = listed(&through);
        println!("To repair Grace's hook, turn Block off and on again for {ids} in Grace.");
    }
    refused == results.len()
}

/// Takes Grace's hooks out of the project's Claude Code settings, or with
/// `all`, out of every project's that Grace's change history names and out of
/// Codex's, along with the entries that let an AI ask Grace. Without `yes` it only shows what it would change.
pub fn remove(all: bool, project: Option<PathBuf>, yes: bool) -> Result<()> {
    let env = DiscoveryEnv::from_system();
    let codex = codex_settings::hooks_path(&env.codex_home);
    let files: Vec<PathBuf> = if all {
        // Without Grace's database there's no history to read. Opening it
        // would create it, and the uninstaller runs this for people who never
        // opened Grace too.
        let mut files = match env.grace_home.join("grace.db").is_file() {
            true => settings_files(&rules::open_store()?.0)?,
            false => Vec::new(),
        };
        if !files.contains(&codex) {
            files.push(codex);
        }
        files
    } else {
        let folder = rules::project_dir(project)?;
        let project = nearest_project(&folder, &env.grace_home);
        vec![claude_settings::settings_path(&project)]
    };
    let mut planned = Vec::new();
    let mut failed = 0;
    for path in files {
        let current = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                eprintln!("Couldn't read {}: {err}", path.display());
                failed += 1;
                continue;
            }
        };
        let ai = its_ai(&path);
        match safe_stop::settings::without_grace(ai, &current) {
            Ok(Some(after)) => planned.push((path, after, ai)),
            Ok(None) => {}
            Err(err) => {
                eprintln!("Couldn't change {}: {err}", path.display());
                failed += 1;
            }
        }
    }
    let mut asking = Vec::new();
    for ai in [ToolId::ClaudeCode, ToolId::Codex] {
        match ask::is_there(&env, ai) {
            _ if !all => {}
            Ok(true) => asking.push(ai),
            Ok(false) => {}
            Err(err) => {
                eprintln!(
                    "Couldn't check whether {} can ask Grace: {err:#}",
                    ai.display_name()
                );
                failed += 1;
            }
        }
    }
    if planned.is_empty() && asking.is_empty() && failed == 0 {
        match all {
            true => println!(
                "Grace's hooks aren't in any project's Claude Code settings, nor in Codex's, and no AI can ask her."
            ),
            false => println!("Grace's hooks aren't in this project's Claude Code settings."),
        }
    } else if !yes {
        if !planned.is_empty() || !asking.is_empty() {
            println!("Grace would take her entries out of:");
            for (path, ..) in &planned {
                println!("  {}", path.display());
            }
            for ai in &asking {
                println!("  {}", ask::settings_path(&env, *ai).display());
            }
            println!(
                "Nothing was changed. Run again with --yes to remove them; you can undo it later."
            );
        }
    } else if !planned.is_empty() {
        let (mut store, grace_home) = rules::open_store()?;
        let mut names: Vec<&str> = planned.iter().map(|(.., ai)| ai.display_name()).collect();
        names.dedup();
        let what = |names: &[&str]| format!("Took Grace's hooks out of {}", listed(names));
        let group = changes::begin_group(&store, &what(&names))?;
        for (path, after, ai) in &planned {
            let write = changes::Write {
                path,
                contents: after,
                summary: &what(&[ai.display_name()]),
                group: Some(group),
                structural: None,
            };
            match changes::write(&mut store, &grace_home, &write) {
                Ok(Some(change)) => println!(
                    "Took Grace's hooks out of {}. Undo with `grace undo {}`.",
                    path.display(),
                    change.id
                ),
                Ok(None) => {}
                Err(err) => {
                    eprintln!("Couldn't change {}: {err:#}", path.display());
                    failed += 1;
                }
            }
        }
    }
    if yes && !asking.is_empty() {
        let (mut store, _) = rules::open_store()?;
        for ai in asking {
            let app = ai.display_name();
            match ask::remove(&mut store, &env, ai) {
                Ok(Some(change)) => println!(
                    "{app} can't ask Grace any more. Undo with `grace undo {}`.",
                    change.id
                ),
                Ok(None) => {}
                Err(err) => {
                    eprintln!("Couldn't stop {app} from asking Grace: {err:#}");
                    failed += 1;
                }
            }
        }
    }
    let in_codex = codex_settings::installed_in(&env.codex_home).unwrap_or_default();
    let for_safe_stop = !safe_stop::projects(&env.grace_home).is_empty();
    if !all && (in_codex != CodexHooks::default() || for_safe_stop) {
        println!(
            "Codex has one entry for all your projects, so that one stays. To take it out too, use `grace hook remove --all`."
        );
    }
    if failed > 0 {
        bail!("{failed} settings files couldn't be changed; the rest were.");
    }
    Ok(())
}

/// Whose settings a file is.
fn its_ai(settings: &Path) -> ToolId {
    match settings.ends_with(codex_settings::hooks_path(Path::new(""))) {
        true => ToolId::Codex,
        false => ToolId::ClaudeCode,
    }
}

/// The settings files with Grace's hooks that she has written to, from her
/// change history, oldest first. Codex's folder can have been another one.
fn settings_files(store: &Store) -> Result<Vec<PathBuf>> {
    let mut files: Vec<PathBuf> = Vec::new();
    for change in changes::list(store)?.into_iter().rev() {
        let path = PathBuf::from(&change.path);
        let is_settings =
            its_ai(&path) == ToolId::Codex || path.ends_with(".claude/settings.local.json");
        if is_settings && !files.contains(&path) {
            files.push(path);
        }
    }
    Ok(files)
}
