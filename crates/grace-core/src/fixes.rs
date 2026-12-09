//! Fix it (spec §8.3, design §5): one fix for each verdict. A fix is shown in
//! full before anything is written (R12), then applied as one change group
//! with the incident's report and test, `keep.toml` included, so one undo
//! takes all of it back and reopens the problem (R4).

use crate::changes::{self, Change, Structural};
use crate::checks::{self, Call, Check, CheckKind, Compiled, OrderState};
use crate::claude_settings::{self, HookPlan};
use crate::connect::{self, PlannedChange};
use crate::evidence;
use crate::hook::SelfTestResult;
use crate::incidents::{self, BreakRow, IncidentDetail, IncidentState};
use crate::keep::{self, Keep, Rule};
use crate::regression::{self, BlockedCall, Expect};
use crate::report;
use crate::sidecar;
use crate::store::Store;
use crate::timefmt;
use crate::verdict::VerdictKind;
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FixKind {
    /// Grace's block in AGENTS.md, and `@AGENTS.md` in CLAUDE.md.
    Connect,
    /// Pin the rule, and re-send it after each compaction.
    PinAndResend,
    /// Record which rule wins.
    Decision,
    /// Put Grace's hook back in Claude Code's settings, then test it.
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

/// The fix for an incident, from its first break's verdict. `cli` is the CLI
/// that applying a hook fix copies into Grace's folder; without it, those
/// fixes need the copy that's already there.
pub fn plan(
    store: &Store,
    grace_home: &Path,
    cli: Option<&Path>,
    incident_id: i64,
) -> Result<FixPlan> {
    let detail = load(store, incident_id)?;
    let plan = build(store, grace_home, &detail, None)?;
    check_cli(&plan, grace_home, cli)?;
    Ok(plan)
}

/// Applies the fix as one change group: its files, the report and the test.
/// Optional changes are made only when `choice.files` names them. While the
/// group stands, the incident counts as fixed; undoing it reopens it.
pub fn apply(
    store: &mut Store,
    grace_home: &Path,
    cli: Option<&Path>,
    incident_id: i64,
    choice: &FixChoice,
) -> Result<AppliedFix> {
    let detail = load(store, incident_id)?;
    if detail.row.state == IncidentState::Fixed {
        bail!("This problem is already fixed. Undo that fix first to try another.");
    }
    let plan = build(store, grace_home, &detail, Some(choice))?;
    if plan.kind == FixKind::Advice {
        bail!(
            "There's nothing for Grace to change for this problem. You can save its report instead."
        );
    }
    check_cli(&plan, grace_home, cli)?;
    if plan.kind.uses_hook()
        && let Some(cli) = cli
    {
        sidecar::install(cli, grace_home)?;
    }
    let group = changes::begin_group(store, &plan.summary)?;
    let written = match write_all(store, grace_home, group, &plan) {
        Ok(written) => written,
        Err(err) => {
            // Take back what was written, so half a fix doesn't stay.
            let _ = changes::undo_group(store, grace_home, group);
            return Err(err);
        }
    };
    incidents::set_fix_group(store, incident_id, Some(group))?;
    let self_test = (plan.kind == FixKind::RepairHook).then(|| {
        let project = PathBuf::from(&detail.row.project_path);
        claude_settings::self_test(&project).unwrap_or_else(|err| {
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
pub fn save_report(store: &mut Store, grace_home: &Path, incident_id: i64) -> Result<Change> {
    let detail = load(store, incident_id)?;
    let plan = build(store, grace_home, &detail, None)?;
    if plan.kind != FixKind::Advice {
        bail!("Fix it saves this problem's report, with a test, when it applies the fix.");
    }
    let project = PathBuf::from(&detail.row.project_path);
    let path = report::report_path(&project, &detail);
    let text = report::render_report(&detail, &plan);
    let summary = format!("Saved a report on why {} broke", detail.row.rule_id);
    changes::write(
        store,
        grace_home,
        &changes::Write {
            path: &path,
            contents: &text,
            summary: &summary,
            group: None,
            structural: None,
        },
    )?
    .ok_or_else(|| anyhow!("{} already holds this report.", path.display()))
}

fn load(store: &Store, incident_id: i64) -> Result<IncidentDetail> {
    incidents::detail(store, incident_id)?
        .ok_or_else(|| anyhow!("There's no problem {incident_id}."))
}

/// A hook fix needs Grace's CLI on this computer, or one to copy there.
fn check_cli(plan: &FixPlan, grace_home: &Path, cli: Option<&Path>) -> Result<()> {
    if plan.kind.uses_hook() && cli.is_none() && !sidecar::installed_cli(grace_home).is_file() {
        bail!(
            "Grace's safety check program isn't on this computer yet, so this fix wouldn't work. Open the Grace app once, then try again."
        );
    }
    Ok(())
}

fn write_all(
    store: &mut Store,
    grace_home: &Path,
    group: i64,
    plan: &FixPlan,
) -> Result<Vec<Change>> {
    let mut written = Vec::new();
    for change in &plan.changes {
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
        )?;
        written.extend(done);
    }
    Ok(written)
}

/// The fix for the incident's first break, with the report and the test
/// added for anything but advice. With the person's `choice`, it leaves out
/// the optional changes they didn't pick, so the report lists what was made.
fn build(
    store: &Store,
    grace_home: &Path,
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
    let fix = Fixer {
        store,
        grace_home,
        project: &project,
        keep_path: keep.path().to_path_buf(),
        rules,
        rule,
        first,
    };
    let mut plan = match first.verdict.kind {
        VerdictKind::NeverLoaded => fix.connect()?,
        VerdictKind::LostAtContextChange => fix.pin_and_resend()?,
        VerdictKind::LostInHandoff => advice(format!(
            "{id} didn't make it into the session the work continued in. Until Grace carries rules across hand-offs, check that {id} is in the new session's first message."
        )),
        VerdictKind::CutShort => fix.cut_short(),
        VerdictKind::Overridden => fix.decision(decision_text)?,
        VerdictKind::SafetyCheckDidntFire
            if first.verdict.reason.as_deref() == Some("didnt_match") =>
        {
            advice(format!(
                "Grace's safety check ran, but {id}'s check didn't match this call. Widen the check under Advanced on the Rules tab, so it catches calls like this one."
            ))
        }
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
        structural: None,
    }
}

/// The file's text, `None` when it isn't there. Other errors stop the fix, so
/// a file Grace can't read is never replaced.
fn read_optional(path: &Path) -> Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).with_context(|| format!("couldn't read {}", path.display())),
    }
}

/// What the fixes for one incident work from.
struct Fixer<'a> {
    store: &'a Store,
    grace_home: &'a Path,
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

    /// keep.toml to change, and its text as it is now.
    fn keep(&self) -> Result<(Keep, String)> {
        let keep = Keep::load(self.project)?
            .ok_or_else(|| anyhow!("{} has no rules file any more", self.project.display()))?;
        let before = fs::read_to_string(&self.keep_path)
            .with_context(|| format!("couldn't read {}", self.keep_path.display()))?;
        Ok((keep, before))
    }

    /// keep.toml with the rule changed, undone by putting the rule's pin and
    /// check back as they are now. `None` when nothing would change.
    fn keep_change(&self, keep: &Keep, before: String, summary: String) -> Option<PlannedChange> {
        let after = keep.to_text();
        (after != before).then(|| PlannedChange {
            file: "keep.toml".into(),
            path: self.keep_path.display().to_string(),
            summary,
            before: Some(before),
            after,
            optional: false,
            structural: Some(Structural::RestoreRule {
                id: self.rule.id.clone(),
                pinned: self.rule.pinned,
                check: self.rule.check.clone(),
            }),
        })
    }

    /// Claude Code's settings with Grace's hooks as `plan`, run from the CLI
    /// in Grace's folder.
    fn settings(&self, plan: &HookPlan) -> Result<Vec<PlannedChange>> {
        claude_settings::planned(self.project, &sidecar::installed_cli(self.grace_home), plan)
    }

    /// Whether the re-send hook is in the settings now, so rewriting them
    /// keeps it.
    fn resend_installed(&self) -> Result<bool> {
        Ok(
            read_optional(&claude_settings::settings_path(self.project))?
                .is_some_and(|text| claude_settings::installed(&text).session_start_compact),
        )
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
        let claude = changes.iter().any(|change| change.file == "CLAUDE.md");
        let summary = match (agents, claude) {
            (true, true) => format!(
                "Add {id} to Grace's block in AGENTS.md, and @AGENTS.md to CLAUDE.md, so Claude Code loads it."
            ),
            (true, false) => {
                format!("Add {id} to Grace's block in AGENTS.md, so Claude Code loads it.")
            }
            (false, true) => format!(
                "Add @AGENTS.md to CLAUDE.md, so Claude Code loads AGENTS.md, where {id} is kept."
            ),
            (false, false) => format!(
                "AGENTS.md and CLAUDE.md carry {id} now, so Grace will only save the report and a test."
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
                claude_imports_agents: self.project.join("CLAUDE.md").is_file(),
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
        changes.extend(self.settings(&claude_settings::plan_for(&keep.rules()?, true))?);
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
                let lines = fs::read_to_string(self.project.join(name))
                    .ok()
                    .map(|text| text.lines().count());
                let size = lines
                    .map(|n| format!(" It's {n} lines long now."))
                    .unwrap_or_default();
                advice(format!(
                    "{name} stopped partway through {id}, so the rest never arrived.{size} Move {id} nearer the top of {name}, or shorten what comes before it."
                ))
            }
            None => advice(format!(
                "What Claude Code received stopped partway through {id}. Move {id} nearer the top of its file, or shorten what comes before it."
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
        let current = read_optional(&agents)?;
        let after = keep::apply_block(current.as_deref(), &self.rules, &decisions)?;
        if current.as_deref() != Some(after.as_str()) {
            changes.push(PlannedChange {
                file: "AGENTS.md".into(),
                path: agents.display().to_string(),
                summary: format!("Add decision {decision} to Grace's block in AGENTS.md"),
                before: current,
                after,
                optional: false,
                structural: None,
            });
        }
        Ok(FixPlan {
            kind: FixKind::Decision,
            summary: format!(
                "Record which one wins as decision {decision}, in keep.toml and Grace's block in AGENTS.md, so Claude Code has it from now on."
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
        if !self.rule.check.as_ref().is_some_and(|check| check.block) {
            return Ok(advice(format!(
                "{id}'s block is off now, so there's no safety check to repair. To turn it back on, use Advanced on the Rules tab."
            )));
        }
        let changes = self.settings(&claude_settings::plan_for(
            &self.rules,
            self.resend_installed()?,
        ))?;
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
        changes.extend(self.settings(&claude_settings::plan_for(
            &keep.rules()?,
            self.resend_installed()?,
        ))?);
        Ok(FixPlan {
            kind: FixKind::Block,
            summary: format!(
                "Turn on {id}'s block, so Grace stops {} before Claude Code runs it.",
                call.describe()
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
        Ok(
            evidence::tool_input(&entry, &call.tool_use_id).and_then(|input| {
                checks::edited_file(&input.input)
                    .and_then(|file| checks::relative_path(self.project, file))
            }),
        )
    }
}
