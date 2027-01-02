//! Where Grace's hooks go. Claude Code has them in each project's own
//! settings. Codex has one list for every project, so there an entry stays as
//! long as any project needs it.

use crate::claude_settings::{self, HookPlan};
use crate::codex_settings::{self, CodexHooks, HookState, HookStates};
use crate::config::Config;
use crate::connect::PlannedChange;
use crate::discover::{self, DiscoveryEnv};
use crate::hook::SelfTestResult;
use crate::hooks_file::read_text;
use crate::keep::{Keep, Rule};
use crate::store::Store;
use crate::{ToolId, briefs, changes, sidecar};
use anyhow::{Result, bail};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The AIs that get Grace's hooks, and the program the hooks run.
#[derive(Debug, Clone)]
pub struct Hooks {
    pub grace_home: PathBuf,
    /// The CLI that applying a hook change copies into Grace's folder.
    /// Without it, the hooks need the copy that's already there.
    pub cli: Option<PathBuf>,
    /// The AIs that Grace reads on this computer.
    pub ais: Vec<ToolId>,
    /// Codex's own folder.
    pub codex_home: PathBuf,
}

/// Whether an AI runs one of Grace's hooks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Runs {
    pub tool: ToolId,
    pub state: HookState,
}

/// A file's text as it is, or as the changes at hand will leave it.
pub(crate) type Read<'r> = &'r dyn Fn(&Path) -> Result<Option<String>>;

impl Hooks {
    /// For the AIs that Grace reads here, or Claude Code while there's none.
    pub fn new(env: &DiscoveryEnv, config: &Config, cli: Option<PathBuf>) -> Hooks {
        let mut ais = discover::reads(env, config);
        if ais.is_empty() {
            ais.push(ToolId::ClaudeCode);
        }
        Hooks {
            grace_home: env.grace_home.clone(),
            cli,
            ais,
            codex_home: env.codex_home.clone(),
        }
    }

    /// The same, for `ai` too: the one that broke a rule.
    pub(crate) fn also(&self, ai: ToolId) -> Hooks {
        let mut ais = vec![ToolId::ClaudeCode, ToolId::Codex];
        ais.retain(|one| *one == ai || self.covers(*one));
        Hooks {
            ais,
            ..self.clone()
        }
    }

    fn covers(&self, ai: ToolId) -> bool {
        self.ais.contains(&ai)
    }

    /// The AIs by name: "Claude Code", or "Claude Code or Codex".
    pub(crate) fn names(&self, between: &str) -> String {
        let names: Vec<&str> = self.ais.iter().map(|ai| ai.display_name()).collect();
        names.join(&format!(" {between} "))
    }

    /// Grace's hooks run the CLI in her folder: it has to be there, or one to
    /// copy.
    pub(crate) fn ready(&self) -> Result<()> {
        if self.cli.is_none() && self.program_is_missing() {
            bail!(
                "Grace's safety check program isn't on this computer yet, so this wouldn't work. Open the Grace app once, then try again."
            );
        }
        Ok(())
    }

    pub(crate) fn install_program(&self) -> Result<()> {
        if let Some(cli) = &self.cli {
            sidecar::install(cli, &self.grace_home)?;
        }
        Ok(())
    }

    pub(crate) fn program_is_missing(&self) -> bool {
        !self.program().is_file()
    }

    fn program(&self) -> PathBuf {
        sidecar::installed_cli(&self.grace_home)
    }

    /// Claude Code's settings for `project`, with Grace's hooks as `plan`.
    pub(crate) fn in_claude_code(
        &self,
        project: &Path,
        plan: &HookPlan,
    ) -> Result<Vec<PlannedChange>> {
        claude_settings::planned(project, &self.program(), plan)
    }

    /// Codex's own settings, with these hooks of Grace's.
    pub(crate) fn in_codex(&self, wanted: CodexHooks) -> Result<Option<PlannedChange>> {
        codex_settings::planned(&self.codex_home, &self.program(), wanted)
    }

    /// Whether Codex runs Grace's hooks. They're off while their program is
    /// missing, whatever its settings say.
    pub fn states_in_codex(&self) -> HookStates {
        let states = codex_settings::states(&self.codex_home, &self.grace_home);
        let runs = codex_settings::running_in(&self.codex_home);
        let state = |runs: bool, state| if runs { state } else { HookState::Off };
        HookStates {
            pre_tool_use: state(runs.pre_tool_use, states.pre_tool_use),
            session_start: state(runs.session_start, states.session_start),
        }
    }

    /// Whether each AI asks Grace before a call in `project`. Nothing when no
    /// rule there has its block on.
    pub fn blocks(&self, project: &Path) -> Result<Vec<Runs>> {
        let rules = Keep::load(project)?.map_or(Ok(Vec::new()), |keep| keep.rules())?;
        if !rules.iter().any(blocks) {
            return Ok(Vec::new());
        }
        self.runs(
            claude_settings::running_in(project)?.pre_tool_use.is_some(),
            |codex| codex.pre_tool_use,
        )
    }

    /// Whether each AI's new sessions in `project` get the note. Nothing when
    /// it's off.
    pub fn notes(&self, project: &Path) -> Result<Vec<Runs>> {
        if !briefs::is_on(&self.grace_home, project) {
            return Ok(Vec::new());
        }
        self.runs(
            claude_settings::running_in(project)?.session_start_brief,
            |codex| codex.session_start,
        )
    }

    fn runs(&self, claude_code: bool, codex: fn(HookStates) -> HookState) -> Result<Vec<Runs>> {
        let state = |tool: ToolId| match tool {
            ToolId::Codex => codex(self.states_in_codex()),
            _ if claude_code => HookState::On,
            _ => HookState::Off,
        };
        let runs = self.ais.iter().map(|&tool| Runs {
            tool,
            state: state(tool),
        });
        Ok(runs.collect())
    }

    /// The self-test of the hook that `ai` has for `project`.
    pub fn self_test(&self, ai: ToolId, project: &Path) -> Result<Vec<SelfTestResult>> {
        match ai {
            ToolId::Codex => codex_settings::self_test(&self.codex_home, project, &self.grace_home),
            _ => claude_settings::self_test(project, &self.grace_home),
        }
    }

    /// Whether a new session of `ai` in `project` gets its note, or why not.
    /// `None` when the note is off.
    pub fn test_note(&self, ai: ToolId, project: &Path) -> Option<Result<(), String>> {
        let home = &self.grace_home;
        match ai {
            ToolId::Codex => briefs::is_on(home, project)
                .then(|| codex_settings::test_brief(&self.codex_home, project, home)),
            _ => claude_settings::test_brief(project, home),
        }
    }

    /// What the blocks in `keep`, the project's rules as they will be, change
    /// in the AIs' settings. `on` when one was turned on: that's when an AI
    /// without the hook gets it.
    pub(crate) fn for_blocks(
        &self,
        store: &Store,
        project: &Path,
        keep: &Keep,
        on: bool,
    ) -> Result<Vec<PlannedChange>> {
        let mut changes = Vec::new();
        let now = claude_settings::installed_in(project)?;
        if self.covers(ToolId::ClaudeCode) || now.pre_tool_use.is_some() {
            let plan = claude_settings::plan_for(&keep.rules()?, &now);
            changes.extend(self.in_claude_code(project, &plan)?);
        }
        let Some(now) = self.now_in_codex()? else {
            return Ok(changes);
        };
        let pre_tool_use = match on {
            true => now.pre_tool_use || self.covers(ToolId::Codex),
            false => {
                let (file, text) = (Keep::path_for(project), keep.to_text());
                let read = |path: &Path| match path == file {
                    true => Ok(Some(text.clone())),
                    false => read_text(path),
                };
                now.pre_tool_use
                    && (has_blocks(project, &read) || self.needed(store, &read)?.pre_tool_use)
            }
        };
        changes.extend(self.in_codex(CodexHooks {
            pre_tool_use,
            ..now
        })?);
        Ok(changes)
    }

    /// What turning `project`'s note at the start of a session on or off
    /// changes. In Claude Code the hook in the project's settings says that
    /// it's on. Without Claude Code, a list in Grace's folder does.
    pub(crate) fn for_note(
        &self,
        store: &Store,
        project: &Path,
        name: &str,
        on: bool,
    ) -> Result<Vec<PlannedChange>> {
        let mut changes = Vec::new();
        let claude_code = self.covers(ToolId::ClaudeCode);
        if claude_code || !on {
            let plan = HookPlan {
                session_start_brief: on,
                ..claude_settings::installed_in(project)?
            };
            changes.extend(self.in_claude_code(project, &plan)?);
        }
        if !claude_code || !on {
            changes.extend(briefs::listed(&self.grace_home, project, name, on)?);
        }
        let Some(now) = self.now_in_codex()? else {
            return Ok(changes);
        };
        let session_start = match on {
            true => now.session_start || self.covers(ToolId::Codex),
            false => {
                let read = |path: &Path| {
                    let planned = changes
                        .iter()
                        .find(|change| Path::new(&change.path) == path);
                    match planned {
                        Some(change) => Ok(Some(change.after.clone())),
                        None => read_text(path),
                    }
                };
                now.session_start && self.needed(store, &read)?.session_start
            }
        };
        changes.extend(self.in_codex(CodexHooks {
            session_start,
            ..now
        })?);
        Ok(changes)
    }

    /// Grace's hooks in Codex's settings. `None` when those don't matter: she
    /// doesn't read Codex, and has nothing there that she can see.
    fn now_in_codex(&self) -> Result<Option<CodexHooks>> {
        let now = codex_settings::installed_in(&self.codex_home);
        if self.covers(ToolId::Codex) {
            return now.map(Some);
        }
        Ok(now.ok().filter(|now| *now != CodexHooks::default()))
    }

    fn needed(&self, store: &Store, read: Read) -> Result<CodexHooks> {
        needed_in_codex(store, &self.grace_home, read)
    }
}

/// The hooks that any of the projects needs in Codex's settings. A project
/// whose sessions are gone isn't listed any more, but Grace remembers that she
/// changed its rules.
pub(crate) fn needed_in_codex(store: &Store, grace_home: &Path, read: Read) -> Result<CodexHooks> {
    let listed = store.list_projects()?.into_iter();
    let mut folders: BTreeSet<PathBuf> = listed.map(|project| project.path.into()).collect();
    for change in changes::list(store)? {
        let path = Path::new(&change.path);
        let folder = path.parent().and_then(Path::parent);
        folders.extend(
            folder
                .filter(|folder| Keep::path_for(folder) == path)
                .map(Into::into),
        );
    }
    let mut needed = CodexHooks::default();
    for folder in &folders {
        needed.pre_tool_use |= has_blocks(folder, read);
        needed.session_start |= briefs::is_on_in(grace_home, folder, read);
    }
    Ok(needed)
}

/// Whether a rule in the project has its block on. Rules that Grace can't read
/// right now may have one.
fn has_blocks(project: &Path, read: Read) -> bool {
    let path = Keep::path_for(project);
    let rules = read(&path).and_then(|text| match text {
        Some(text) => Keep::parse(&path, &text)?.rules(),
        None => Ok(Vec::new()),
    });
    rules.map_or(true, |rules| rules.iter().any(blocks))
}

fn blocks(rule: &Rule) -> bool {
    rule.check.as_ref().is_some_and(|check| check.block)
}
