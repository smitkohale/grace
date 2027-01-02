//! The tests Grace saves with each fix, in `.grace/tests/`, and `grace test`,
//! which checks each one against the project as it is now (design §7). A test
//! names the rule, the verdict and the fix, and what has to stay true so the
//! problem can't come back silently.

use crate::ToolId;
use crate::claude_settings;
use crate::files;
use crate::fixes::FixPlan;
use crate::hook::{self, SelfTestResult};
use crate::hooks::Hooks;
use crate::incidents::IncidentDetail;
use crate::keep::{self, BEGIN_PREFIX, BLOCK_END, Keep, Rule};
use crate::report;
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Value, json};
use std::cell::OnceCell;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, InlineTable, Item, Table, value};

/// The test format this Grace writes, and the newest it reads.
const VERSION: i64 = 1;
/// Grace's own tests are far smaller. A project can bring any file.
pub(crate) const MAX_BYTES: u64 = 64 * 1024;
const HEADER: &str = "# A test Grace saved with a fix. `grace test` checks that it still holds.\n";

/// What a test checks. A fix fills in what it makes true.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Expect {
    /// Grace's hook still refuses the call that broke the rule.
    pub blocks: Option<BlockedCall>,
    /// The rule is still pinned, and the re-send hook is still in Claude
    /// Code's settings.
    pub pinned_and_resent: bool,
    /// CLAUDE.md still imports AGENTS.md.
    pub claude_imports_agents: bool,
    /// Grace's block in AGENTS.md still has the rule, as keep.toml words it.
    pub agents_has_rule: bool,
    /// The decision that says which rule wins, by its ID, is still recorded.
    pub decision: Option<String>,
    /// The hook self-test still shows the rule's block refusing its sample.
    pub hook_self_test: bool,
    /// The same with the hook in Codex, which has to trust it too.
    pub codex_self_test: bool,
}

/// The part of a call that broke a rule: enough to make the call again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BlockedCall {
    /// Such as `Bash` or `Edit`.
    pub tool: String,
    /// A command's matching part, or the text written into the file.
    pub part: Option<String>,
    /// The edited file, relative to the project.
    pub path: Option<String>,
}

impl Expect {
    pub fn is_empty(&self) -> bool {
        *self == Expect::default()
    }

    /// What the test checks, one plain clause each, for the report.
    pub fn describe(&self, rule_id: &str) -> Vec<String> {
        let mut clauses = Vec::new();
        if let Some(call) = &self.blocks {
            clauses.push(format!("{rule_id} still blocks {}", call.describe()));
        }
        if self.pinned_and_resent {
            clauses.push(format!(
                "{rule_id} is still pinned, and Grace's re-send hook is still in Claude Code's settings"
            ));
        }
        if self.agents_has_rule {
            clauses.push(format!("Grace's block in AGENTS.md still has {rule_id}"));
        }
        if self.claude_imports_agents {
            clauses.push("CLAUDE.md still imports AGENTS.md".into());
        }
        if let Some(id) = &self.decision {
            clauses.push(format!("decision {id} is still in keep.toml"));
        }
        if self.hook_self_test {
            clauses.push(format!(
                "Grace's safety check still refuses {rule_id}'s sample call"
            ));
        }
        if self.codex_self_test {
            clauses.push(format!(
                "Grace's safety check still refuses {rule_id}'s sample call in Codex"
            ));
        }
        clauses
    }
}

impl BlockedCall {
    /// Such as "`npm install` in Bash" or "edits to migrations/001.sql".
    pub fn describe(&self) -> String {
        match (&self.part, &self.path) {
            (Some(part), Some(path)) => format!("writing `{part}` into {path}"),
            (None, Some(path)) => format!("edits to {path}"),
            (Some(part), None) => format!("`{part}` in {}", self.tool),
            (None, None) => format!("{} calls", self.tool),
        }
    }
}

/// One test's result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// The test's file name in `.grace/tests/`.
    pub file: String,
    /// Empty when the test can't be read.
    pub rule_id: String,
    pub passed: bool,
    /// What still holds, or what no longer does, in plain words.
    pub message: String,
}

pub(crate) fn tests_dir(project: &Path) -> PathBuf {
    project.join(".grace").join("tests")
}

/// `.grace/tests/<YYYY-MM-DD>-<rule>.toml`, named like the incident's report.
pub fn test_path(project: &Path, incident: &IncidentDetail) -> PathBuf {
    tests_dir(project).join(format!("{}.toml", report::file_stem(project, incident)))
}

/// The test file for a fix: the rule, the verdict, the fix, where it broke,
/// and what `fix.expect` says must stay true.
pub fn render_test(incident: &IncidentDetail, fix: &FixPlan) -> String {
    let row = &incident.row;
    let first = incident.breaks.first();
    let mut doc = DocumentMut::new();
    doc["version"] = value(VERSION);
    doc["rule"] = value(&row.rule_id);
    doc["rule_text"] = value(&row.rule_text);
    let verdict = first.map_or(row.verdict, |one| one.verdict.kind);
    doc["verdict"] = value(verdict.as_str());
    doc["fix"] = value(fix.kind.as_str());
    doc["session"] = value(&incident.session_id);
    if let Some(one) = first {
        doc["line"] = value(i64::try_from(one.line_no).unwrap_or(i64::MAX));
        if let Some(turn) = one.turn {
            doc["turn"] = value(i64::from(turn));
        }
    }
    let expect = &fix.expect;
    let mut table = Table::new();
    if let Some(call) = &expect.blocks {
        let mut blocks = InlineTable::new();
        blocks.insert("tool", call.tool.as_str().into());
        if let Some(part) = &call.part {
            blocks.insert("part", part.as_str().into());
        }
        if let Some(path) = &call.path {
            blocks.insert("path", path.as_str().into());
        }
        table["blocks"] = value(blocks);
    }
    for (key, on) in [
        ("pinned_and_resent", expect.pinned_and_resent),
        ("claude_imports_agents", expect.claude_imports_agents),
        ("agents_has_rule", expect.agents_has_rule),
    ] {
        if on {
            table[key] = value(true);
        }
    }
    if let Some(id) = &expect.decision {
        table["decision"] = value(id);
    }
    for (key, on) in [
        ("hook_self_test", expect.hook_self_test),
        ("codex_self_test", expect.codex_self_test),
    ] {
        if on {
            table[key] = value(true);
        }
    }
    doc["expect"] = Item::Table(table);
    format!("{HEADER}{doc}")
}

/// Checks every test in the project's `.grace/tests/`, in file name order,
/// against the project and the AIs' settings as they are now. A test that
/// can't be read fails, saying why; no tests folder means no tests.
pub fn run(project: &Path, hooks: &Hooks) -> Result<Vec<Outcome>> {
    let dir = tests_dir(project);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).with_context(|| format!("couldn't read {}", dir.display())),
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml") && path.is_file())
        .collect();
    files.sort();
    let mut tester = Tester::new(project, hooks);
    Ok(files.iter().map(|path| tester.run(path)).collect())
}

/// Runs a project's tests. The self-tests start Grace's program, so they run
/// once for all of them.
pub(crate) struct Tester<'a> {
    project: &'a Path,
    hooks: &'a Hooks,
    claude_code: SelfTests,
    codex: SelfTests,
}

type SelfTests = OnceCell<std::result::Result<Vec<SelfTestResult>, String>>;

/// A saved test, as read back.
struct Test {
    rule_id: String,
    expect: Expect,
}

impl<'a> Tester<'a> {
    pub(crate) fn new(project: &'a Path, hooks: &'a Hooks) -> Tester<'a> {
        Tester {
            project,
            hooks,
            claude_code: OnceCell::new(),
            codex: OnceCell::new(),
        }
    }

    pub(crate) fn run(&mut self, path: &Path) -> Outcome {
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let test = match read(self.project, path) {
            Ok(test) => test,
            Err(message) => {
                return Outcome {
                    file,
                    rule_id: String::new(),
                    passed: false,
                    message,
                };
            }
        };
        let failed = self.failures(&test);
        let message = if failed.is_empty() {
            sentence(&test.expect.describe(&test.rule_id))
        } else {
            failed.join(" ")
        };
        Outcome {
            file,
            passed: failed.is_empty(),
            rule_id: test.rule_id,
            message,
        }
    }

    /// Why `ai`'s safety check didn't refuse the rule's sample, if so.
    fn let_through(&self, id: &str, ai: ToolId) -> Option<String> {
        let tested = match ai {
            ToolId::Codex => &self.codex,
            _ => &self.claude_code,
        };
        let_through(
            id,
            tested.get_or_init(|| {
                let tested = self.hooks.self_test(ai, self.project);
                tested.map_err(|err| format!("{err:#}"))
            }),
        )
    }
}

/// Reads a test that's in the project itself, and no larger than one of
/// Grace's could be. A project can come from anyone.
fn read(project: &Path, path: &Path) -> std::result::Result<Test, String> {
    let couldnt = |err: anyhow::Error| format!("Grace couldn't read this test: {err:#}");
    let size = fs::metadata(path).map_err(|err| couldnt(err.into()))?.len();
    let inside = path.strip_prefix(project).unwrap_or(path).to_string_lossy();
    // Says so when it leads outside, or to a login.
    files::inside(project, &inside).map_err(couldnt)?;
    if size > MAX_BYTES {
        return Err("This test is too large to be one of Grace's.".into());
    }
    parse(&files::text(path).map_err(couldnt)?.unwrap_or_default())
}

/// Reads a test; errors are plain sentences.
fn parse(text: &str) -> std::result::Result<Test, String> {
    let doc: DocumentMut = text.parse().map_err(|err: toml_edit::TomlError| {
        let first = err.to_string();
        let first = first.lines().next().unwrap_or_default().to_string();
        format!("This test isn't valid TOML ({first}).")
    })?;
    match doc.get("version").and_then(Item::as_integer) {
        Some(version) if version > VERSION => {
            return Err("A newer Grace saved this test. Update Grace to run it.".into());
        }
        Some(version) if version >= 1 => {}
        _ => return Err("This test doesn't say which version it is.".into()),
    }
    let rule_id = doc
        .get("rule")
        .and_then(Item::as_str)
        .filter(|id| !id.is_empty())
        .ok_or("This test doesn't say which rule it's for.")?
        .to_string();
    let table = doc
        .get("expect")
        .and_then(Item::as_table_like)
        .ok_or("This test doesn't say what to check.")?;
    let mut expect = Expect::default();
    for (key, item) in table.iter() {
        match key {
            "blocks" => {
                let call = item
                    .as_table_like()
                    .ok_or("This test's `blocks` should be a table.")?;
                let text = |name: &str| call.get(name).and_then(Item::as_str).map(String::from);
                expect.blocks = Some(BlockedCall {
                    tool: text("tool").ok_or("This test's `blocks` doesn't say which tool.")?,
                    part: text("part"),
                    path: text("path"),
                });
            }
            "pinned_and_resent" => expect.pinned_and_resent = item.as_bool() == Some(true),
            "claude_imports_agents" => expect.claude_imports_agents = item.as_bool() == Some(true),
            "agents_has_rule" => expect.agents_has_rule = item.as_bool() == Some(true),
            "decision" => expect.decision = item.as_str().map(String::from),
            "hook_self_test" => expect.hook_self_test = item.as_bool() == Some(true),
            "codex_self_test" => expect.codex_self_test = item.as_bool() == Some(true),
            other => {
                return Err(format!(
                    "This test checks `{other}`, which this Grace doesn't know. Update Grace to run it."
                ));
            }
        }
    }
    if expect.is_empty() {
        return Err("This test doesn't say what to check.".into());
    }
    Ok(Test { rule_id, expect })
}

impl Tester<'_> {
    /// What no longer holds, a sentence each; empty when the test passes.
    fn failures(&self, test: &Test) -> Vec<String> {
        let (project, hooks) = (self.project, self.hooks);
        let id = test.rule_id.as_str();
        let expect = &test.expect;
        let keep = match Keep::load(project) {
            Ok(Some(keep)) => keep,
            Ok(None) => return vec![format!("{id}'s project has no .grace/keep.toml any more.")],
            Err(err) => {
                return vec![format!(
                    "keep.toml can't be read, so {id} can't be checked: {err:#}"
                )];
            }
        };
        let rule = match keep.rules() {
            Ok(rules) => rules.into_iter().find(|rule| rule.id == id),
            Err(err) => {
                return vec![format!(
                    "keep.toml can't be read, so {id} can't be checked: {err:#}"
                )];
            }
        };
        let mut failed = Vec::new();
        let needs_rule = expect.blocks.is_some()
            || expect.pinned_and_resent
            || expect.agents_has_rule
            || expect.hook_self_test
            || expect.codex_self_test;
        if needs_rule && rule.is_none() {
            failed.push(format!("{id} isn't in keep.toml any more."));
        }
        if let (Some(call), Some(_)) = (&expect.blocks, &rule) {
            match hook::refusing_rules(project, &call.tool, &call_input(project, call)) {
                Ok(refusing) if refusing.iter().any(|rule| rule == id) => {}
                Ok(_) => failed.push(format!("{id} no longer blocks {}.", call.describe())),
                Err(err) => failed.push(format!("{id}'s block can't be checked: {err:#}")),
            }
        }
        if let (true, Some(rule)) = (expect.pinned_and_resent, &rule) {
            if !rule.pinned {
                failed.push(format!("{id} isn't pinned any more."));
            }
            if !resend_installed(project) {
                failed.push(format!(
                "Grace's re-send hook for {id} isn't on in Claude Code for this project any more."
            ));
            }
        }
        if let (true, Some(rule)) = (expect.agents_has_rule, &rule)
            && !agents_has(project, rule)
        {
            failed.push(format!(
                "Grace's block in AGENTS.md doesn't have {id}, as keep.toml words it, any more."
            ));
        }
        if expect.claude_imports_agents && !claude_imports_agents(project) {
            failed.push(format!(
                "CLAUDE.md doesn't import AGENTS.md, where {id} is kept, any more."
            ));
        }
        if let Some(decision) = &expect.decision {
            match keep.decisions() {
                Ok(decisions) if decisions.iter().any(|one| &one.id == decision) => {}
                Ok(_) => failed.push(format!(
                    "Decision {decision}, which says {id} wins, isn't in keep.toml any more."
                )),
                Err(err) => failed.push(format!("keep.toml's decisions can't be read: {err:#}")),
            }
        }
        if let (true, Some(_)) = (expect.hook_self_test, &rule) {
            failed.extend(self.let_through(id, ToolId::ClaudeCode));
        }
        if let (true, Some(_)) = (expect.codex_self_test, &rule) {
            failed.extend(match hooks.states_in_codex().check_problem() {
                Some(problem) => Some(format!("{id}'s block doesn't stop Codex. {problem}")),
                None => self.let_through(id, ToolId::Codex),
            });
        }
        failed
    }
}

/// What the self-test says when the rule's block didn't refuse its sample.
fn let_through(
    id: &str,
    tested: &std::result::Result<Vec<SelfTestResult>, String>,
) -> Option<String> {
    let results = match tested {
        Ok(results) => results,
        Err(err) => return Some(format!("{id}'s safety check can't be tested: {err}")),
    };
    match results.iter().find(|result| result.rule_id == id) {
        Some(result) if result.refused => None,
        Some(result) => Some(format!(
            "Grace's safety check let {id}'s sample call through: {}",
            result.message
        )),
        None => Some(format!(
            "{id}'s block is off, so Grace's safety check doesn't test it."
        )),
    }
}

/// The call's input in the words of Claude Code's tools, with the file in
/// `project`.
pub(crate) fn call_input(project: &Path, call: &BlockedCall) -> Value {
    let file = call
        .path
        .as_deref()
        .map(|path| project.join(path).display().to_string());
    let part = call.part.as_deref().unwrap_or_default();
    match call.tool.as_str() {
        "Bash" | "PowerShell" => json!({ "command": part }),
        "Write" => json!({ "file_path": file, "content": part }),
        "MultiEdit" => {
            json!({ "file_path": file, "edits": [{ "old_string": "", "new_string": part }] })
        }
        "NotebookEdit" => json!({ "notebook_path": file, "new_source": part }),
        _ => json!({ "file_path": file, "old_string": "", "new_string": part }),
    }
}

fn read_text(path: &Path) -> Option<String> {
    files::readable(path)
}

fn resend_installed(project: &Path) -> bool {
    claude_settings::running_in(project).is_ok_and(|hooks| hooks.session_start_compact)
}

/// Whether Grace's block in AGENTS.md has the rule's line, as keep.toml words
/// it now.
fn agents_has(project: &Path, rule: &Rule) -> bool {
    let Some(text) = read_text(&project.join("AGENTS.md")) else {
        return false;
    };
    let (Some(start), Some(end)) = (text.find(BEGIN_PREFIX), text.find(BLOCK_END)) else {
        return false;
    };
    let line = format!("- [{}] {}", rule.id, rule.text);
    end > start
        && text[start..end]
            .lines()
            .any(|one| one.trim_end_matches('\r') == line)
}

fn claude_imports_agents(project: &Path) -> bool {
    keep::claude_is_agents(project)
        || keep::CLAUDE_FILES.iter().any(|(file, import)| {
            read_text(&project.join(file))
                .is_some_and(|text| keep::with_import(&text, import).is_none())
        })
}

/// Clauses as one sentence: "R1 still blocks `npm install` in Bash."
fn sentence(clauses: &[String]) -> String {
    let joined = clauses.join("; ");
    let mut chars = joined.chars();
    match chars.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}
