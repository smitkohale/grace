//! Fix it (spec §8.3, design §5): one fix for each verdict. A fix is shown in
//! full before anything is written (R12), then applied as one change group
//! with the incident's report and test, `keep.toml` included, so one undo
//! takes all of it back and reopens the problem (R4).

use crate::ToolId;
use crate::adapters::antigravity::rules::RuleFiles;
use crate::adapters::codex::agents_md::{self, AgentsMd};
use crate::antigravity_settings;
use crate::changes::{self, Change, Structural};
use crate::checks::{self, Call, Check, CheckKind, Compiled, OrderState};
use crate::claude_settings::{self, HookPlan};
use crate::codex_settings::{self, CodexHooks};
use crate::connect::{self, PlannedChange};
use crate::evidence;
use crate::files;
use crate::hook::SelfTestResult;
use crate::hooks::Hooks;
use crate::incidents::{self, BreakRow, IncidentDetail, IncidentState};
use crate::keep::{self, CLAUDE_FILES, Keep, Rule};
use crate::manifest;
use crate::regression::{self, BlockedCall, Expect};
use crate::report;
use crate::saved_tests;
use crate::sidecar;
use crate::store::Store;
use crate::timefmt;
use crate::verdict::VerdictKind;
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixKind {
    /// Grace's block in AGENTS.md, and for Claude Code `@AGENTS.md` in
    /// CLAUDE.md.
    Connect,
    /// Pin the rule, and re-send it after each compaction.
    PinAndResend,
    /// Record which rule wins.
    Decision,
    /// Put Grace's hook back in the AI's settings, then test it.
    RepairHook,
    /// Turn on the rule's block.
    Block,
    /// Nothing to change; what to do instead.
    Advice,
}

impl FixKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FixKind::Connect => "connect",
            FixKind::PinAndResend => "pin_and_resend",
            FixKind::Decision => "decision",
            FixKind::RepairHook => "repair_hook",
            FixKind::Block => "block",
            FixKind::Advice => "advice",
        }
    }

    /// Fixes that rely on Grace's hook, so on its CLI being on this computer.
    fn uses_hook(self) -> bool {
        matches!(
            self,
            FixKind::PinAndResend | FixKind::RepairHook | FixKind::Block
        )
    }
}

/// A fix, as shown before anything is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FixPlan {
    pub kind: FixKind,
    /// What the fix does, in plain words.
    pub summary: String,
    /// Every file it changes, the report and the test included; empty for
    /// advice.
    pub changes: Vec<PlannedChange>,
    /// For advice: what to do instead.
    pub advice: Option<String>,
    /// For a decision: its words, which the person can change.
    pub decision_text: Option<String>,
    /// What the saved test checks; empty for advice.
    pub expect: Expect,
}

/// What the person chose in the preview.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct FixChoice {
    /// The optional changes to make too, by file name, such as `.gitignore`.
    #[serde(default)]
    pub files: Vec<String>,
    /// For a decision: the person's own words, in place of Grace's.
    #[serde(default)]
    pub decision_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedFix {
    pub group_id: i64,
    pub changes: Vec<Change>,
    /// For a repaired hook: the self-test, run after the fix.
    pub self_test: Option<Vec<SelfTestResult>>,
}

/// The fix for an incident, from its first break's verdict. A fix with a hook
/// is refused when Grace's hook couldn't run.
pub fn plan(store: &Store, hooks: &Hooks, incident_id: i64) -> Result<FixPlan> {
    let detail = load(store, incident_id)?;
    let plan = build(store, hooks, &detail, None)?;
    if plan.kind.uses_hook() {
        hooks.ready()?;
    }
    Ok(plan)
}

/// Applies the fix as one change group: its files, the report and the test.
/// Optional changes are made only when `choice.files` names them. While the
/// group stands, the incident counts as fixed; undoing it reopens it.
pub fn apply(
    store: &mut Store,
    hooks: &Hooks,
    incident_id: i64,
    choice: &FixChoice,
) -> Result<AppliedFix> {
    let detail = load(store, incident_id)?;
    let project = &detail.row.project_path;
    if detail.row.state == IncidentState::Fixed
        && saved_tests::of(store, project, incident_id)?.is_none()
    {
        bail!("This problem is already fixed. Undo that fix first to try another.");
    }
    let plan = build(store, hooks, &detail, Some(choice))?;
    if plan.kind == FixKind::Advice {
        bail!(
            "There's nothing for Grace to change for this problem. You can save its report instead."
        );
    }
    if plan.kind.uses_hook() {
        hooks.ready()?;
        hooks.install_program()?;
    }
    let (group, written) = write_group(
        store,
        &hooks.grace_home,
        &detail.row.project_path,
        &plan.summary,
        &plan.changes,
    )?;
    incidents::set_fix_group(store, incident_id, Some(group))?;
    let self_test = (plan.kind == FixKind::RepairHook).then(|| {
        let project = PathBuf::from(&detail.row.project_path);
        let tested = match gemini_home(&detail) {
            Some(home) => antigravity_settings::self_test(home, &project, &hooks.grace_home),
            None => hooks.self_test(detail.row.tool, &project),
        };
        tested.unwrap_or_else(|err| {
            vec![SelfTestResult {
                rule_id: detail.row.rule_id.clone(),
                tool: String::new(),
                sample: String::new(),
                refused: false,
                message: format!("Grace couldn't run the self-test: {err:#}"),
            }]
        })
    });
    Ok(AppliedFix {
        group_id: group,
        changes: written,
        self_test,
    })
}

/// Saves the report for an incident that only gets advice. Other fixes save
/// it, with a test, when they're applied.
pub fn save_report(store: &mut Store, hooks: &Hooks, incident_id: i64) -> Result<Change> {
    let detail = load(store, incident_id)?;
    let plan = build(store, hooks, &detail, None)?;
    if plan.kind != FixKind::Advice {
        bail!("Fix it saves this problem's report, with a test, when it applies the fix.");
    }
    let project = PathBuf::from(&detail.row.project_path);
    let path = report::report_path(&project, &detail);
    let text = report::render_report(&detail, &plan);
    let summary = format!("Saved a report on why {} broke", detail.row.rule_id);
    changes::write(
        store,
        &hooks.grace_home,
        &changes::Write {
            path: &path,
            contents: &text,
            summary: &summary,
            group: None,
            structural: Some(Structural::RemoveNewFile),
        },
    )?
    .ok_or_else(|| anyhow!("{} already holds this report.", path.display()))
}

fn load(store: &Store, incident_id: i64) -> Result<IncidentDetail> {
    incidents::detail(store, incident_id)?
        .ok_or_else(|| anyhow!("There's no problem {incident_id}."))
}

/// Writes `planned` for the project at `project_path` as one change group,
/// undone together. If a file can't be written, what was already written is
/// undone, so half a change never stays. A check or block it changed counts
/// from now.
pub(crate) fn write_group(
    store: &mut Store,
    grace_home: &Path,
    project_path: &str,
    summary: &str,
    planned: &[PlannedChange],
) -> Result<(i64, Vec<Change>)> {
    let group = changes::begin_group(store, summary)?;
    let mut written = Vec::new();
    for change in planned {
        let path = PathBuf::from(&change.path);
        let done = changes::write(
            store,
            grace_home,
            &changes::Write {
                path: &path,
                contents: &change.after,
                summary: &change.summary,
                group: Some(group),
                structural: change.structural.clone(),
            },
        );
        match done {
            Ok(done) => written.extend(done),
            Err(err) => {
                let _ = changes::undo_group(store, grace_home, group);
                return Err(err);
            }
        }
    }
    // The files are written; if this fails, the next scan dates the change
    // by keep.toml's modified time instead.
    let _ = incidents::record_keep(store, project_path);
    Ok((group, written))
}

/// keep.toml, loaded to change, and its text as it is now.
fn load_keep(project: &Path) -> Result<(Keep, String)> {
    let keep =
        Keep::load(project)?.ok_or_else(|| anyhow!("Set up rules for this project first."))?;
    let before = fs::read_to_string(keep.path())
        .with_context(|| format!("couldn't read {}", keep.path().display()))?;
    Ok((keep, before))
}

/// keep.toml with a rule changed, undone by putting back the rule's pin and
/// check as `rule` has them. `None` when nothing would change.
fn keep_change(keep: &Keep, before: String, rule: &Rule, summary: String) -> Option<PlannedChange> {
    let after = keep.to_text();
    (after != before).then(|| PlannedChange {
        file: "keep.toml".into(),
        path: keep.path().display().to_string(),
        summary,
        before: Some(before),
        after,
        optional: false,
        structural: Some(Structural::RestoreRule {
            id: rule.id.clone(),
            pinned: rule.pinned,
            check: rule.check.clone(),
        }),
    })
}

/// Turning something of Grace's on or off, as shown before anything is
/// written: a rule's block (keep.toml and Grace's hooks) or a project's brief
/// (its hook).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SwitchPlan {
    pub on: bool,
    /// What it does, in plain words.
    pub summary: String,
    /// Empty when it's already so.
    pub changes: Vec<PlannedChange>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedSwitch {
    /// `None` when nothing needed changing.
    pub group_id: Option<i64>,
    pub changes: Vec<Change>,
}

/// What turning `rule_id`'s block on or off would change. Turning it on gives
/// a rule without a check Grace's suggestion, and is refused when there's
/// none, or when Grace's hook couldn't run.
pub fn plan_block(
    store: &Store,
    hooks: &Hooks,
    project: &Path,
    rule_id: &str,
    on: bool,
) -> Result<SwitchPlan> {
    let (mut keep, before) = load_keep(project)?;
    let rule = keep
        .rules()?
        .into_iter()
        .find(|rule| rule.id == rule_id)
        .ok_or_else(|| anyhow!("This project has no rule {rule_id}."))?;
    let check = match (on, &rule.check) {
        (true, Some(check)) => Some(Check {
            block: true,
            ..check.clone()
        }),
        (true, None) => match checks::suggest(&rule.text) {
            Some(kind) => Some(Check { kind, block: true }),
            None => bail!(
                "Grace can't tell from {rule_id}'s words what would break it. Give {rule_id} a check under Advanced first."
            ),
        },
        (false, check) => check.clone().map(|check| Check {
            block: false,
            ..check
        }),
    };
    if on {
        hooks.ready()?;
    }
    if check != rule.check {
        keep.set_check(rule_id, check.as_ref())?;
    }
    let what = match (on, &rule.check) {
        (true, None) => {
            format!("Give {rule_id} Grace's suggested check, with its block on, in keep.toml")
        }
        (true, Some(_)) => format!("Turn on {rule_id}'s block in keep.toml"),
        (false, _) => format!("Turn off {rule_id}'s block in keep.toml"),
    };
    let mut changes: Vec<PlannedChange> = keep_change(&keep, before, &rule, what)
        .into_iter()
        .collect();
    changes.extend(hooks.for_blocks(store, project, &keep, on)?);
    let ais = hooks.names("or");
    let summary = match (on, &rule.check) {
        (true, None) => format!(
            "Give {rule_id} Grace's suggested check, and refuse calls that break it before {ais} runs them."
        ),
        (true, Some(_)) => {
            format!("Refuse calls that break {rule_id} before {ais} runs them.")
        }
        (false, _) => {
            format!("Stop refusing calls that break {rule_id}. Grace still notices when it breaks.")
        }
    };
    Ok(SwitchPlan {
        on,
        summary,
        changes,
    })
}

/// Turns `rule_id`'s block on or off as one change group. Optional changes are
/// made only when `files` names them.
pub fn apply_block(
    store: &mut Store,
    hooks: &Hooks,
    project: &Path,
    rule_id: &str,
    on: bool,
    files: &[String],
) -> Result<AppliedSwitch> {
    let plan = plan_block(store, hooks, project, rule_id, on)?;
    // Also when the settings have the hook already: its program can be gone.
    if plan.on {
        hooks.install_program()?;
    }
    let path = project.to_string_lossy();
    apply_switch(store, &hooks.grace_home, &path, plan, files)
}

/// Makes a switch's changes as one change group. Optional changes are made
/// only when `files` names them.
pub(crate) fn apply_switch(
    store: &mut Store,
    grace_home: &Path,
    project_path: &str,
    mut plan: SwitchPlan,
    files: &[String],
) -> Result<AppliedSwitch> {
    plan.changes
        .retain(|change| !change.optional || files.contains(&change.file));
    if plan.changes.is_empty() {
        return Ok(AppliedSwitch {
            group_id: None,
            changes: Vec::new(),
        });
    }
    let (group, changes) = write_group(
        store,
        grace_home,
        project_path,
        &plan.summary,
        &plan.changes,
    )?;
    Ok(AppliedSwitch {
        group_id: Some(group),
        changes,
    })
}

/// Antigravity's folder, `~/.gemini`, when it was Antigravity that broke the
/// rule.
fn gemini_home(detail: &IncidentDetail) -> Option<&Path> {
    let file = Some(Path::new(&detail.source_file));
    let file = file.filter(|_| detail.row.tool == ToolId::Antigravity);
    manifest::antigravity::home_of(file?)
}

/// The fix for the incident's first break, with the report and the test
/// added for anything but advice. With the person's `choice`, it leaves out
/// the optional changes they didn't pick, so the report lists what was made.
fn build(
    store: &Store,
    hooks: &Hooks,
    detail: &IncidentDetail,
    choice: Option<&FixChoice>,
) -> Result<FixPlan> {
    let decision_text = choice.and_then(|choice| choice.decision_text.as_deref());
    let id = detail.row.rule_id.as_str();
    let project = PathBuf::from(&detail.row.project_path);
    let Some(first) = detail.breaks.first() else {
        bail!("This problem has no breaks on record, so there's nothing to fix.");
    };
    let Some(keep) = Keep::load(&project)? else {
        bail!(
            "{} has no rules file any more, so Grace can't fix this.",
            project.display()
        );
    };
    let rules = keep.rules()?;
    let Some(rule) = rules.iter().find(|rule| rule.id == id).cloned() else {
        return Ok(advice(format!(
            "{id} isn't in keep.toml any more, so there's nothing for Grace to change."
        )));
    };
    let codex = detail.row.tool == ToolId::Codex;
    let fix = Fixer {
        store,
        hooks: hooks.also(detail.row.tool),
        tool: detail.row.tool,
        codex_home: agents_md::home_of(Path::new(&detail.source_file)),
        gemini_home: gemini_home(detail),
        project: &project,
        keep_path: keep.path().to_path_buf(),
        rules,
        rule,
        first,
    };
    let antigravity = detail.row.tool == ToolId::Antigravity;
    let mut plan = match first.verdict.kind {
        VerdictKind::NeverLoaded
        | VerdictKind::NotOnRecord
        | VerdictKind::LostAtContextChange
        | VerdictKind::LostInHandoff
            if antigravity =>
        {
            fix.connect_antigravity()?
        }
        VerdictKind::NeverLoaded
        | VerdictKind::NotOnRecord
        | VerdictKind::LostAtContextChange
        | VerdictKind::LostInHandoff
            if codex =>
        {
            fix.connect_codex()?
        }
        VerdictKind::NeverLoaded | VerdictKind::NotOnRecord | VerdictKind::LostInHandoff => {
            fix.connect()?
        }
        VerdictKind::LostAtContextChange => fix.pin_and_resend()?,
        VerdictKind::CutShort => fix.cut_short(),
        VerdictKind::Overridden => fix.decision(decision_text)?,
        VerdictKind::SafetyCheckDidntFire
            if first.verdict.reason.as_deref() == Some("didnt_match") =>
        {
            advice(format!(
                "Grace's safety check ran, but {id}'s check didn't match this call. Widen the check under Advanced on the Rules tab, so it catches calls like this one."
            ))
        }
        VerdictKind::SafetyCheckDidntFire if codex => fix.repair_in_codex()?,
        VerdictKind::SafetyCheckDidntFire if antigravity => fix.repair_in_antigravity()?,
        VerdictKind::SafetyCheckDidntFire => fix.repair_hook()?,
        VerdictKind::Ignored => fix.block()?,
    };
    if let Some(choice) = choice {
        plan.changes
            .retain(|change| !change.optional || choice.files.contains(&change.file));
    }
    if plan.kind != FixKind::Advice {
        let report_path = report::report_path(&project, detail);
        let test_path = regression::test_path(&project, detail);
        let report_text = report::render_report(detail, &plan);
        let test_text = regression::render_test(detail, &plan);
        plan.changes.push(new_file(
            &report_path,
            report_text,
            format!("Save a report on why {id} broke, in .grace/incidents"),
        ));
        plan.changes.push(new_file(
            &test_path,
            test_text,
            "Save a test in .grace/tests, so `grace test` can tell if this comes back".into(),
        ));
    }
    Ok(plan)
}

fn advice(text: String) -> FixPlan {
    FixPlan {
        kind: FixKind::Advice,
        summary:
            "There's nothing for Grace to change for this one. Here's what you can do instead."
                .into(),
        changes: Vec::new(),
        advice: Some(text),
        decision_text: None,
        expect: Expect::default(),
    }
}

fn new_file(path: &Path, contents: String, summary: String) -> PlannedChange {
    PlannedChange {
        file: path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: path.display().to_string(),
        summary,
        before: None,
        after: contents,
        optional: false,
        structural: Some(Structural::RemoveNewFile),
    }
}

/// What the fixes for one incident work from.
struct Fixer<'a> {
    store: &'a Store,
    hooks: Hooks,
    /// The one that broke the rule.
    tool: ToolId,
    /// Codex's own folder, if it was Codex.
    codex_home: Option<&'a Path>,
    /// Antigravity's, if it was Antigravity.
    gemini_home: Option<&'a Path>,
    project: &'a Path,
    keep_path: PathBuf,
    /// The project's rules as they are now.
    rules: Vec<Rule>,
    /// The broken rule as it is now.
    rule: Rule,
    first: &'a BreakRow,
}

impl Fixer<'_> {
    fn id(&self) -> &str {
        &self.rule.id
    }

    fn keep(&self) -> Result<(Keep, String)> {
        load_keep(self.project)
    }

    fn keep_change(&self, keep: &Keep, before: String, summary: String) -> Option<PlannedChange> {
        keep_change(keep, before, &self.rule, summary)
    }

    fn settings(&self, plan: &HookPlan) -> Result<Vec<PlannedChange>> {
        self.hooks.in_claude_code(self.project, plan)
    }

    /// Grace's hooks as `rules` need them; the SessionStart ones stay as they are.
    fn hooks_for(&self, rules: &[Rule]) -> Result<HookPlan> {
        let now = claude_settings::installed_in(self.project)?;
        Ok(claude_settings::plan_for(rules, &now))
    }

    /// Never loaded: Grace's block in AGENTS.md and `@AGENTS.md` in
    /// CLAUDE.md, as Connect would write them. Here they're the fix, so
    /// neither is optional.
    fn connect(&self) -> Result<FixPlan> {
        let id = self.id();
        let mut changes = connect::planned(self.project)?;
        for change in &mut changes {
            change.optional = false;
        }
        let agents = changes.iter().any(|change| change.file == "AGENTS.md");
        let claude = CLAUDE_FILES
            .iter()
            .find(|(file, _)| changes.iter().any(|change| change.file == *file));
        // What the chat showed says more than what the files look like.
        let not_loaded = ["shadowing", "file_not_loaded"].map(Some);
        if changes.is_empty() && not_loaded.contains(&self.first.verdict.reason.as_deref()) {
            return Ok(advice(format!(
                "Claude Code didn't load AGENTS.md in that chat, so {id} didn't reach it. AGENTS.md has {id} now. Start a new chat, and look there whether your rules arrived. If not, a CLAUDE.md in a folder above this project, or a CLAUDE.local.md, can keep AGENTS.md out. Then add a line with `@AGENTS.md` to a CLAUDE.md in this project."
            )));
        }
        let summary = match (agents, claude) {
            (true, Some((file, import))) => format!(
                "Add {id} to Grace's block in AGENTS.md, and {import} to {file}, so Claude Code loads it."
            ),
            (true, None) => {
                format!("Add {id} to Grace's block in AGENTS.md, so Claude Code loads it.")
            }
            (false, Some((file, import))) => format!(
                "Add {import} to {file}, so Claude Code loads AGENTS.md, where {id} is kept."
            ),
            (false, None) => format!(
                "AGENTS.md carries {id} now, so Grace will only save the report and a test."
            ),
        };
        Ok(FixPlan {
            kind: FixKind::Connect,
            summary,
            changes,
            advice: None,
            decision_text: None,
            expect: Expect {
                agents_has_rule: true,
                claude_imports_agents: CLAUDE_FILES
                    .iter()
                    .any(|(file, _)| self.project.join(file).is_file()),
                ..Expect::default()
            },
        })
    }

    /// The rule wasn't in what Codex had. AGENTS.md is the one place that puts
    /// it in every new chat and keeps it there, so it goes in Grace's block,
    /// unless Codex still wouldn't load it from there.
    fn connect_codex(&self) -> Result<FixPlan> {
        let id = self.id();
        let mut changes = connect::planned(self.project)?;
        changes.retain(|change| change.file == "AGENTS.md");
        for change in &mut changes {
            change.optional = false;
        }
        let planned = changes.first().map(|change| change.after.as_str());
        let files = AgentsMd::find(self.codex_home, self.project, planned);
        let kept_out = files.why_not(&self.rule.text, false);
        if let Some(text) = kept_out.and_then(|why| why.advice(id)) {
            return Ok(advice(text));
        }
        if changes.is_empty() {
            return Ok(advice(format!(
                "AGENTS.md has {id} now, and Codex reads it when a chat starts. Start a new chat to carry on."
            )));
        }
        Ok(FixPlan {
            kind: FixKind::Connect,
            summary: format!(
                "Add {id} to Grace's block in AGENTS.md. Codex reads it when a chat starts, so start a new one afterwards."
            ),
            changes,
            advice: None,
            decision_text: None,
            expect: Expect {
                agents_has_rule: true,
                ..Expect::default()
            },
        })
    }

    /// The same for Antigravity, whose guide says that it reads AGENTS.md.
    fn connect_antigravity(&self) -> Result<FixPlan> {
        let id = self.id();
        let mut changes = connect::planned(self.project)?;
        changes.retain(|change| change.file == "AGENTS.md");
        for change in &mut changes {
            change.optional = false;
        }
        let planned = changes.first().map(|change| change.after.as_str());
        let files = RuleFiles::find(self.gemini_home, self.project, planned);
        if let Some(text) = files.why_not(&self.rule.text).advice(id) {
            return Ok(advice(text));
        }
        if changes.is_empty() {
            return Ok(advice(format!(
                "AGENTS.md has {id} now, and Antigravity's guide says that it reads it. Start a new chat to carry on."
            )));
        }
        Ok(FixPlan {
            kind: FixKind::Connect,
            summary: format!(
                "Add {id} to Grace's block in AGENTS.md, which Antigravity reads. Start a new chat afterwards."
            ),
            changes,
            advice: None,
            decision_text: None,
            expect: Expect {
                agents_has_rule: true,
                ..Expect::default()
            },
        })
    }

    /// Grace's hooks in Antigravity's settings, when they aren't there yet.
    fn antigravitys_hooks(&self) -> Result<Option<PlannedChange>> {
        let cli = sidecar::installed_cli(&self.hooks.grace_home);
        match self.gemini_home {
            Some(home) => antigravity_settings::planned(home, &cli, true),
            None => Ok(None),
        }
    }

    fn repair_in_antigravity(&self) -> Result<FixPlan> {
        let id = self.id();
        if let Some(off) = self.block_is_off() {
            return Ok(off);
        }
        let call = match (&self.first.tool, &self.rule.check) {
            (Some(tool), Some(check)) => self.blocked_call(tool.clone(), check)?,
            _ => None,
        };
        let (Some(change), Some(call)) = (self.antigravitys_hooks()?, call) else {
            return Ok(advice(format!(
                "Grace's hook is in Antigravity's settings, but Antigravity ran the call without it. {} Until it has been, watch {id} under Problems.",
                antigravity_settings::UNTRIED
            )));
        };
        Ok(FixPlan {
            kind: FixKind::RepairHook,
            summary: format!(
                "Put Grace's safety check in Antigravity's settings, then test that it refuses {id}'s sample call. {}",
                antigravity_settings::UNTRIED
            ),
            changes: vec![change],
            advice: None,
            decision_text: None,
            expect: Expect {
                blocks: Some(call),
                ..Expect::default()
            },
        })
    }

    /// Lost at a context change: pin the rule, and add the SessionStart hook
    /// that re-sends pinned rules after a compaction.
    fn pin_and_resend(&self) -> Result<FixPlan> {
        let id = self.id();
        let (mut keep, before) = self.keep()?;
        keep.update_rule(id, None, Some(true))?;
        let mut changes: Vec<PlannedChange> = self
            .keep_change(&keep, before, format!("Pin {id} in keep.toml"))
            .into_iter()
            .collect();
        changes.extend(self.settings(&HookPlan {
            session_start_compact: true,
            ..self.hooks_for(&keep.rules()?)?
        })?);
        Ok(FixPlan {
            kind: FixKind::PinAndResend,
            summary: format!(
                "Pin {id}, and have Grace re-send it to Claude Code after each compaction."
            ),
            changes,
            advice: None,
            decision_text: None,
            expect: Expect {
                pinned_and_resent: true,
                ..Expect::default()
            },
        })
    }

    /// Cut short: which file, how long it is, and what to do. The verdict's
    /// sentence says where it stopped.
    fn cut_short(&self) -> FixPlan {
        let id = self.id();
        let name = self
            .first
            .verdict
            .citations
            .iter()
            .find_map(|citation| citation.what.strip_suffix(", cut short"));
        match name {
            Some(name) => {
                let lines =
                    files::readable(&self.project.join(name)).map(|text| text.lines().count());
                let size = lines
                    .map(|n| format!(" It's {n} lines long now."))
                    .unwrap_or_default();
                advice(format!(
                    "{name} stopped partway through {id}, so the rest never arrived.{size} Move {id} nearer the top of {name}, or shorten what comes before it."
                ))
            }
            None => advice(format!(
                "What {} received stopped partway through {id}. Move {id} nearer the top of its file, or shorten what comes before it.",
                self.tool.display_name()
            )),
        }
    }

    /// Overridden: record which one wins as a decision, in keep.toml and
    /// Grace's block in AGENTS.md.
    fn decision(&self, text: Option<&str>) -> Result<FixPlan> {
        let id = self.id();
        let suggested = format!("{id} wins: {}", self.rule.text);
        let (mut keep, before) = self.keep()?;
        let today = timefmt::now_rfc3339();
        let decision = keep.add_decision(text.unwrap_or(&suggested), &today[..10])?;
        let decisions = keep.decisions()?;
        let words = decisions
            .iter()
            .find(|one| one.id == decision)
            .map(|one| one.text.clone());
        let mut changes = vec![PlannedChange {
            file: "keep.toml".into(),
            path: self.keep_path.display().to_string(),
            summary: format!("Record decision {decision} in keep.toml"),
            before: Some(before),
            after: keep.to_text(),
            optional: false,
            structural: Some(Structural::RemoveDecision(decision.clone())),
        }];
        let agents = self.project.join("AGENTS.md");
        let current = files::instructions(self.project, "AGENTS.md")?;
        let after = keep::apply_block(current.as_deref(), &self.rules, &decisions)?;
        if current.as_deref() != Some(after.as_str()) {
            let structural = connect::agents_undo(current.as_deref());
            changes.push(PlannedChange {
                file: "AGENTS.md".into(),
                path: agents.display().to_string(),
                summary: format!("Add decision {decision} to Grace's block in AGENTS.md"),
                before: current,
                after,
                optional: false,
                structural: Some(structural),
            });
        }
        let tool = self.tool.display_name();
        // Codex reads AGENTS.md once, when a chat starts.
        let from = match self.tool {
            ToolId::Codex => "in every new chat",
            _ => "from now on",
        };
        Ok(FixPlan {
            kind: FixKind::Decision,
            summary: format!(
                "Record which one wins as decision {decision}, in keep.toml and Grace's block in AGENTS.md, so {tool} has it {from}."
            ),
            changes,
            advice: None,
            decision_text: words,
            expect: Expect {
                decision: Some(decision),
                ..Expect::default()
            },
        })
    }

    /// Safety check didn't fire: Grace's hook entry rewritten, then the
    /// self-test after applying.
    fn repair_hook(&self) -> Result<FixPlan> {
        let id = self.id();
        if let Some(off) = self.block_is_off() {
            return Ok(off);
        }
        let changes = self.settings(&self.hooks_for(&self.rules)?)?;
        let summary = if changes.is_empty() {
            format!(
                "Grace's safety check is in Claude Code's settings now. Grace will test that it refuses {id}'s sample call."
            )
        } else {
            format!(
                "Repair Grace's safety check in Claude Code's settings, then test that it refuses {id}'s sample call."
            )
        };
        Ok(FixPlan {
            kind: FixKind::RepairHook,
            summary,
            changes,
            advice: None,
            decision_text: None,
            expect: Expect {
                hook_self_test: true,
                ..Expect::default()
            },
        })
    }

    /// The same in Codex, which runs a hook once the person has trusted it, in
    /// the chats that start after that.
    fn repair_in_codex(&self) -> Result<FixPlan> {
        let id = self.id();
        if let Some(off) = self.block_is_off() {
            return Ok(off);
        }
        let now = codex_settings::installed_in(&self.hooks.codex_home)?;
        let change = self.hooks.in_codex(CodexHooks {
            pre_tool_use: true,
            ..now
        })?;
        // By Codex's own settings: applying this brings a missing program back.
        let states = codex_settings::states(&self.hooks.codex_home, &self.hooks.grace_home);
        let problem = states.check_problem();
        let summary = match (&change, problem) {
            (Some(_), _) => format!(
                "Put Grace's safety check in Codex's settings, then test that it refuses {id}'s sample call. Codex runs it once you've pressed Trust for it there."
            ),
            (None, Some(problem)) => {
                return Ok(advice(format!(
                    "{problem} Then start a new chat: one that's open already goes on without it."
                )));
            }
            (None, None) => {
                // When it ran and hit an error, the chat had it.
                let ran = self.first.verdict.reason.as_deref() == Some("failed_open");
                let new_chat = if ran {
                    ""
                } else {
                    " A chat that was open before goes on without it, so start a new one."
                };
                format!(
                    "Grace's safety check is on in Codex now.{new_chat} Grace will test that it refuses {id}'s sample call."
                )
            }
        };
        Ok(FixPlan {
            kind: FixKind::RepairHook,
            summary,
            changes: change.into_iter().collect(),
            advice: None,
            decision_text: None,
            expect: Expect {
                codex_self_test: true,
                ..Expect::default()
            },
        })
    }

    fn block_is_off(&self) -> Option<FixPlan> {
        let id = self.id();
        let on = self.rule.check.as_ref().is_some_and(|check| check.block);
        (!on).then(|| {
            advice(format!(
                "{id}'s block is off now, so there's no safety check to repair. To turn it back on, use Advanced on the Rules tab."
            ))
        })
    }

    /// Ignored: turn on the rule's block, with Grace's suggested check when
    /// it has none, and the PreToolUse hook that enforces it.
    fn block(&self) -> Result<FixPlan> {
        let id = self.id();
        let to_advanced =
            format!("To have Grace stop it, give {id} a check under Advanced on the Rules tab.");
        let Some(tool) = self.first.tool.clone() else {
            return Ok(advice(format!(
                "You flagged this turn, and Grace can't tell from a flag which call to stop. {to_advanced}"
            )));
        };
        let check = match (&self.rule.check, checks::suggest(&self.rule.text)) {
            (Some(check), _) => Check {
                block: true,
                ..check.clone()
            },
            (None, Some(kind)) => Check { kind, block: true },
            (None, None) => {
                return Ok(advice(format!(
                    "Grace can't tell from {id}'s words what would break it. {to_advanced}"
                )));
            }
        };
        let Some(call) = self.blocked_call(tool, &check)? else {
            return Ok(advice(format!(
                "{id}'s check wouldn't catch the call that broke it. {to_advanced}"
            )));
        };
        let (mut keep, before) = self.keep()?;
        keep.set_check(id, Some(&check))?;
        let what = match self.rule.check {
            Some(_) => format!("Turn on {id}'s block in keep.toml"),
            None => format!("Give {id} Grace's suggested check, with its block on, in keep.toml"),
        };
        let mut changes: Vec<PlannedChange> =
            self.keep_change(&keep, before, what).into_iter().collect();
        let hooks = &self.hooks;
        changes.extend(hooks.for_blocks(self.store, self.project, &keep, true)?);
        let (mut names, mut untried) = (hooks.names("and"), String::new());
        if self.tool == ToolId::Antigravity {
            changes.extend(self.antigravitys_hooks()?);
            names += " and Antigravity";
            untried = format!(" In Antigravity: {}", antigravity_settings::UNTRIED);
        }
        Ok(FixPlan {
            kind: FixKind::Block,
            summary: format!(
                "Turn on {id}'s block, so Grace stops {} from now on, in {names}.{untried}",
                call.describe(),
            ),
            changes,
            advice: None,
            decision_text: None,
            expect: Expect {
                blocks: Some(call),
                ..Expect::default()
            },
        })
    }

    /// The call that broke the rule, as the test makes it again; `None` when
    /// `check` wouldn't catch it.
    fn blocked_call(&self, tool: String, check: &Check) -> Result<Option<BlockedCall>> {
        let matched = self.first.matched.clone();
        let call = match &check.kind {
            CheckKind::BashForbid { .. } | CheckKind::RequireBefore { .. } => BlockedCall {
                tool,
                part: matched,
                path: None,
            },
            CheckKind::PathForbid { .. } => BlockedCall {
                tool,
                part: None,
                path: matched,
            },
            CheckKind::TextForbid { .. } => BlockedCall {
                tool,
                part: matched,
                path: self.edited_path()?,
            },
        };
        let input = regression::call_input(self.project, &call);
        let compiled = Compiled::new(check, &self.rule.applies_to)?;
        let caught = compiled
            .check(
                &Call {
                    tool: &call.tool,
                    input: &input,
                },
                self.project,
                &mut OrderState::default(),
            )
            .is_some();
        Ok(caught.then_some(call))
    }

    /// The file the breaking call edited, relative to the project, read back
    /// from the transcript.
    fn edited_path(&self) -> Result<Option<String>> {
        let found: Option<(Option<i64>, Option<i64>)> = self
            .store
            .conn()
            .query_row(
                "SELECT i.session_ref, b.seq FROM breaks b JOIN incidents i ON i.id = b.incident_id
                 WHERE b.id = ?1",
                [self.first.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((Some(session_ref), Some(seq))) = found else {
            return Ok(None);
        };
        let seq = seq as u64;
        let call = evidence::calls_after(self.store, session_ref, seq.checked_sub(1))?
            .into_iter()
            .find(|call| call.seq == seq);
        let Some(call) = call else {
            return Ok(None);
        };
        let entry = evidence::entry_at(self.store, session_ref, call.offset)?;
        Ok(evidence::tool_input(&entry, &call).and_then(|input| {
            checks::edited_file(&input.input)
                .and_then(|file| checks::relative_path(self.project, file))
        }))
    }
}
