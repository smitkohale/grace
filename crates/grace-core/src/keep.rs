//! Project rules and decisions (spec §8.1, "Keep"). They live in
//! `<project>/.grace/keep.toml`, which people normally change in the app. Anyone
//! editing it by hand keeps their comments and layout (toml_edit). Grace writes
//! the rules into a managed block in AGENTS.md, so every agent that reads
//! AGENTS.md gets them.

use crate::checks::{Check, CheckKind, Compiled};
use crate::files;
use anyhow::{Context, Result, anyhow, bail};
use regex::Regex;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use toml_edit::{ArrayOfTables, DocumentMut, InlineTable, Item, Table, value};

/// Opens Grace's block in AGENTS.md. Matching uses only `<!-- grace:begin`, so
/// a reworded note after it still counts.
pub const BLOCK_BEGIN: &str =
    "<!-- grace:begin (managed by Grace; edit rules in the Grace app or .grace/keep.toml) -->";
pub const BLOCK_END: &str = "<!-- grace:end -->";
pub(crate) const BEGIN_PREFIX: &str = "<!-- grace:begin";
const HEADER: &str =
    "# Project rules and decisions for Grace. Change them in the Grace app, or here.\n";

static RULE_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^R[0-9]+$").unwrap());
static DECISION_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^D[0-9]+$").unwrap());
static LIST_ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:[-*+]|[0-9]+[.)])\s+(.+?)\s*$").unwrap());
static ID_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\[(R[0-9]+)\]\s*(.*)$").unwrap());
static TASK_BOX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[[ xX]\](\s|$)").unwrap());

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Rule {
    pub id: String,
    pub text: String,
    /// Re-sent after compaction (from M2); a lost pinned rule notifies.
    pub pinned: bool,
    /// Path globs the rule covers; empty means the whole project.
    pub applies_to: Vec<String>,
    /// What counts as breaking the rule, when Grace can tell without AI (M2).
    pub check: Option<Check>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Decision {
    pub id: String,
    pub date: Option<String>,
    pub text: String,
}

/// About how much of a rule's own words names it.
const NAME_CHARS: usize = 40;

/// A rule by its own words, then its number (DESIGN §4): “Use pnpm, never npm”
/// (R1). The app's `en.ts` cuts long ones the same way.
pub fn rule_name(id: &str, text: &str) -> String {
    let text = text.trim();
    let text = text.strip_suffix('.').unwrap_or(text);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= NAME_CHARS {
        return format!("“{text}” ({id})");
    }
    // At the last whole word, unless there's hardly one.
    let space = chars[..=NAME_CHARS].iter().rposition(|c| *c == ' ');
    let end = space.filter(|at| *at > NAME_CHARS / 2);
    let start: String = chars[..end.unwrap_or(NAME_CHARS)].iter().collect();
    let start = start.trim_end_matches(|c: char| c.is_whitespace() || ",;:".contains(c));
    format!("“{start}…” ({id})")
}

/// A rule found in an existing instruction file, before the user confirms it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImportedRule {
    /// The file's own ID, such as `R7` from `- [R7] …`.
    pub id: Option<String>,
    pub text: String,
}

/// One project's `.grace/keep.toml`.
pub struct Keep {
    path: PathBuf,
    doc: DocumentMut,
    is_new: bool,
}

impl Keep {
    pub fn path_for(project: &Path) -> PathBuf {
        project.join(".grace").join("keep.toml")
    }

    /// The project's rules file, or `None` when it has none yet.
    pub fn load(project: &Path) -> Result<Option<Keep>> {
        let path = Self::path_for(project);
        let text = files::text(&path)?;
        text.map(|text| Self::parse(&path, &text)).transpose()
    }

    /// A rules file from its text, as read from `path`.
    pub fn parse(path: &Path, text: &str) -> Result<Keep> {
        let doc = text
            .parse::<DocumentMut>()
            .with_context(|| format!("{} isn't valid TOML", path.display()))?;
        Ok(Keep {
            path: path.to_path_buf(),
            doc,
            is_new: false,
        })
    }

    /// A new, unsaved rules file for a project.
    pub fn create(project: &Path, name: &str) -> Keep {
        let mut doc = DocumentMut::new();
        doc["version"] = value(1);
        doc["project"] = value(name);
        Keep {
            path: Self::path_for(project),
            doc,
            is_new: true,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn project(&self) -> Option<String> {
        self.doc
            .get("project")
            .and_then(Item::as_str)
            .map(String::from)
    }

    /// The rules, checked: every rule needs an `R<n>` ID of its own and some words.
    pub fn rules(&self) -> Result<Vec<Rule>> {
        let mut seen = HashSet::new();
        let mut rules = Vec::new();
        for table in self.tables("rules")? {
            let id = self.checked_id(table, &RULE_ID, "rule", "R1, R2", &mut seen)?;
            let text = self.checked_text(table, &id)?;
            let pinned = table.get("pinned").and_then(Item::as_bool).unwrap_or(false);
            let applies_to: Vec<String> = table
                .get("applies_to")
                .and_then(Item::as_array)
                .map(|globs| {
                    globs
                        .iter()
                        .filter_map(|glob| glob.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let check = match table.get("check") {
                None => None,
                Some(item) => Some(parse_check(item, &id, &applies_to)?),
            };
            rules.push(Rule {
                id,
                text,
                pinned,
                applies_to,
                check,
            });
        }
        Ok(rules)
    }

    pub fn decisions(&self) -> Result<Vec<Decision>> {
        let mut seen = HashSet::new();
        let mut decisions = Vec::new();
        for table in self.tables("decisions")? {
            let id = self.checked_id(table, &DECISION_ID, "decision", "D1, D2", &mut seen)?;
            let text = self.checked_text(table, &id)?;
            let date = table.get("date").and_then(|item| {
                item.as_datetime()
                    .map(ToString::to_string)
                    .or_else(|| item.as_str().map(String::from))
            });
            decisions.push(Decision { id, date, text });
        }
        Ok(decisions)
    }

    /// Adds a rule with the next free ID and returns that ID.
    pub fn add_rule(&mut self, text: &str, pinned: bool) -> Result<String> {
        let text = normalize(text, "rule")?;
        let ids: Vec<String> = self.rules()?.into_iter().map(|rule| rule.id).collect();
        let id = next_id("R", &ids);
        self.push_rule(&id, &text, pinned)?;
        Ok(id)
    }

    /// Adds a rule keeping the ID it already had (when importing).
    pub fn add_rule_with_id(&mut self, id: &str, text: &str, pinned: bool) -> Result<()> {
        if !RULE_ID.is_match(id) {
            bail!("{id:?} isn't a rule ID. Rule IDs look like R1, R2 and so on.");
        }
        let text = normalize(text, "rule")?;
        if self.rules()?.iter().any(|rule| rule.id == id) {
            bail!(
                "{id} is already used in {}. Pick another ID.",
                self.path.display()
            );
        }
        self.push_rule(id, &text, pinned)
    }

    /// Changes a rule's words or pin, keeping its ID. Returns the rule as saved.
    pub fn update_rule(
        &mut self,
        id: &str,
        text: Option<&str>,
        pinned: Option<bool>,
    ) -> Result<Rule> {
        let text = text.map(|text| normalize(text, "rule")).transpose()?;
        let path = self.path.display().to_string();
        let table = self
            .array("rules")?
            .iter_mut()
            .find(|table| table.get("id").and_then(Item::as_str) == Some(id))
            .with_context(|| format!("There's no rule {id} in {path}."))?;
        if let Some(text) = text {
            table["text"] = value(text);
        }
        match pinned {
            Some(true) => table["pinned"] = value(true),
            Some(false) => {
                table.remove("pinned");
            }
            None => {}
        }
        self.rules()?
            .into_iter()
            .find(|rule| rule.id == id)
            .with_context(|| format!("There's no rule {id} in {path}."))
    }

    /// Sets a rule's check, or removes it with `None`. A check Grace can't use
    /// is refused before anything changes. Returns the rule as saved.
    pub fn set_check(&mut self, id: &str, check: Option<&Check>) -> Result<Rule> {
        if let Some(check) = check {
            Compiled::new(check, &[])
                .map_err(|err| anyhow!("{id}'s check has a pattern Grace can't read: {err}"))?;
        }
        let path = self.path.display().to_string();
        let table = self
            .array("rules")?
            .iter_mut()
            .find(|table| table.get("id").and_then(Item::as_str) == Some(id))
            .with_context(|| format!("There's no rule {id} in {path}."))?;
        match check {
            Some(check) => table["check"] = value(check_table(check)),
            None => {
                table.remove("check");
            }
        }
        self.rules()?
            .into_iter()
            .find(|rule| rule.id == id)
            .with_context(|| format!("There's no rule {id} in {path}."))
    }

    /// Records a decision (date as `YYYY-MM-DD`) and returns its new ID.
    pub fn add_decision(&mut self, text: &str, date: &str) -> Result<String> {
        let text = normalize(text, "decision")?;
        let date: toml_edit::Datetime = date
            .parse()
            .with_context(|| format!("{date:?} isn't a date like 2026-11-30"))?;
        let ids: Vec<String> = self
            .decisions()?
            .into_iter()
            .map(|decision| decision.id)
            .collect();
        let id = next_id("D", &ids);
        let mut table = Table::new();
        table["id"] = value(&id);
        table["date"] = value(date);
        table["text"] = value(text);
        self.array("decisions")?.push(table);
        Ok(id)
    }

    /// Removes a decision. Returns `false` when there's none with that ID.
    pub fn remove_decision(&mut self, id: &str) -> Result<bool> {
        if self.doc.get("decisions").is_none() {
            return Ok(false);
        }
        let decisions = self.array("decisions")?;
        let found = decisions
            .iter()
            .position(|table| table.get("id").and_then(Item::as_str) == Some(id));
        if let Some(index) = found {
            decisions.remove(index);
        }
        Ok(found.is_some())
    }

    /// The file's text, as `save` writes it.
    pub fn to_text(&self) -> String {
        let mut text = self.doc.to_string();
        if self.is_new {
            text.insert_str(0, HEADER);
        }
        text
    }

    /// Writes the file, creating `.grace/` if needed.
    pub fn save(&self) -> Result<()> {
        let dir = self.path.parent().context("the rules file has no folder")?;
        std::fs::create_dir_all(dir)
            .with_context(|| format!("couldn't create {}", dir.display()))?;
        files::save(&self.path, self.to_text().as_bytes())
            .with_context(|| format!("couldn't save {}", self.path.display()))
    }

    fn tables(&self, key: &str) -> Result<Vec<&Table>> {
        match self.doc.get(key) {
            None => Ok(Vec::new()),
            Some(item) => match item.as_array_of_tables() {
                Some(array) => Ok(array.iter().collect()),
                None => bail!(
                    "`{key}` in {} must be a list of [[{key}]] tables",
                    self.path.display()
                ),
            },
        }
    }

    fn array(&mut self, key: &str) -> Result<&mut ArrayOfTables> {
        let path = self.path.display().to_string();
        self.doc
            .entry(key)
            .or_insert(Item::ArrayOfTables(ArrayOfTables::new()))
            .as_array_of_tables_mut()
            .with_context(|| format!("`{key}` in {path} must be a list of [[{key}]] tables"))
    }

    fn push_rule(&mut self, id: &str, text: &str, pinned: bool) -> Result<()> {
        let mut table = Table::new();
        table["id"] = value(id);
        table["text"] = value(text);
        if pinned {
            table["pinned"] = value(true);
        }
        self.array("rules")?.push(table);
        Ok(())
    }

    fn checked_id(
        &self,
        table: &Table,
        pattern: &Regex,
        what: &str,
        example: &str,
        seen: &mut HashSet<String>,
    ) -> Result<String> {
        let path = self.path.display();
        let Some(id) = table.get("id").and_then(Item::as_str) else {
            bail!("A {what} in {path} has no ID. Give it one, like {example}.");
        };
        if !pattern.is_match(id) {
            bail!("{id:?} in {path} isn't a {what} ID. They look like {example} and so on.");
        }
        if !seen.insert(id.to_string()) {
            bail!("{id} appears twice in {path}. Give one of them a new ID.");
        }
        Ok(id.to_string())
    }

    fn checked_text(&self, table: &Table, id: &str) -> Result<String> {
        match table.get("text").and_then(Item::as_str).map(str::trim) {
            Some(text) if !text.is_empty() => normalize(text, "rule or decision")
                .with_context(|| format!("Change the words of {id} in {}", self.path.display())),
            _ => bail!("{id} in {} has no text.", self.path.display()),
        }
    }
}

const CHECK_TYPES: &str = "Use bash_forbid, path_forbid, text_forbid or require_before.";

/// A rule's `check = { … }`, explained in plain words when Grace can't use it.
fn parse_check(item: &Item, id: &str, applies_to: &[String]) -> Result<Check> {
    let Some(table) = item.as_table_like() else {
        bail!(
            "{id}'s check must be a table, like check = {{ type = \"bash_forbid\", pattern = 'npm install' }}."
        );
    };
    let field = |name: &str, example: &str| -> Result<String> {
        match table.get(name).and_then(Item::as_str) {
            Some(text) => Ok(text.to_string()),
            None => bail!("{id}'s check needs `{name}` as text, like {name} = {example}."),
        }
    };
    let kind = match table.get("type").and_then(Item::as_str) {
        Some("bash_forbid") => CheckKind::BashForbid {
            pattern: field("pattern", "'npm install'")?,
        },
        Some("path_forbid") => CheckKind::PathForbid {
            glob: field("glob", "\"migrations/**\"")?,
        },
        Some("text_forbid") => CheckKind::TextForbid {
            pattern: field("pattern", r"'console\.log'")?,
        },
        Some("require_before") => CheckKind::RequireBefore {
            first: field("first", "'pnpm test'")?,
            then: field("then", "'git commit'")?,
        },
        Some(other) => {
            bail!("{id}'s check has a type Grace doesn't know: {other:?}. {CHECK_TYPES}")
        }
        None => bail!("{id}'s check has no type. {CHECK_TYPES}"),
    };
    let block = match table.get("block") {
        None => false,
        Some(item) => item
            .as_bool()
            .with_context(|| format!("{id}'s check has a `block` that isn't true or false."))?,
    };
    let check = Check { kind, block };
    Compiled::new(&check, applies_to)
        .map_err(|err| anyhow!("{id}'s check has a pattern Grace can't read: {err}"))?;
    Ok(check)
}

/// `{ type = "…", <its fields>, block = true }`, with `block` only when on.
fn check_table(check: &Check) -> InlineTable {
    let mut table = InlineTable::new();
    table.insert("type", check.kind.type_name().into());
    match &check.kind {
        CheckKind::BashForbid { pattern } | CheckKind::TextForbid { pattern } => {
            table.insert("pattern", pattern.as_str().into());
        }
        CheckKind::PathForbid { glob } => {
            table.insert("glob", glob.as_str().into());
        }
        CheckKind::RequireBefore { first, then } => {
            table.insert("first", first.as_str().into());
            table.insert("then", then.as_str().into());
        }
    }
    if check.block {
        table.insert("block", true.into());
    }
    table
}

/// One line of plain words, without Grace's markers in it.
fn normalize(text: &str, what: &str) -> Result<String> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        bail!("A {what} needs some words.");
    }
    if text.contains(BEGIN_PREFIX) || text.contains(BLOCK_END) {
        bail!("A {what} can't contain Grace's block markers.");
    }
    Ok(text)
}

fn next_id(prefix: &str, ids: &[String]) -> String {
    let highest = ids
        .iter()
        .filter_map(|id| id.strip_prefix(prefix)?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{prefix}{}", highest + 1)
}

/// Rules written as list items in an instruction file. When some items carry
/// IDs (`[R1]`), only those are returned: the other bullets are usually notes.
pub fn import_rules(markdown: &str) -> Vec<ImportedRule> {
    let mut items: Vec<ImportedRule> = Vec::new();
    let (mut in_fence, mut in_block) = (false, false);
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        if trimmed.starts_with(BEGIN_PREFIX) {
            in_block = true;
            continue;
        }
        if in_block {
            in_block = !trimmed.starts_with(BLOCK_END);
            continue;
        }
        let Some(item) = LIST_ITEM.captures(line) else {
            continue;
        };
        let text = item[1].trim();
        if TASK_BOX.is_match(text) {
            continue;
        }
        let (id, text) = match ID_PREFIX.captures(text) {
            Some(found) => (Some(found[1].to_string()), found[2].trim().to_string()),
            None => (None, text.to_string()),
        };
        if text.is_empty() || items.iter().any(|known| known.text == text) {
            continue;
        }
        items.push(ImportedRule { id, text });
    }
    if items.iter().any(|item| item.id.is_some()) {
        items.retain(|item| item.id.is_some());
    }
    items
}

/// Rules already written in a project's AGENTS.md, then CLAUDE.md, ready for
/// the person to confirm. Duplicates are dropped; an ID already taken by an
/// earlier rule is cleared, so it gets the next free one when saved.
pub fn suggested_rules(project: &Path) -> Vec<ImportedRule> {
    let mut found: Vec<ImportedRule> = Vec::new();
    for file in ["AGENTS.md", "CLAUDE.md"] {
        // Connecting the project says why it can't read one.
        let Ok(Some(text)) = files::instructions(project, file) else {
            continue;
        };
        for mut rule in import_rules(&text) {
            if found.iter().any(|known| known.text == rule.text) {
                continue;
            }
            if rule
                .id
                .as_ref()
                .is_some_and(|id| found.iter().any(|known| known.id.as_ref() == Some(id)))
            {
                rule.id = None;
            }
            found.push(rule);
        }
    }
    found
}

/// A new rules file holding the confirmed rules. Rules keep a valid, unused ID
/// and get the next free one otherwise.
pub fn create_with(
    project: &Path,
    name: &str,
    rules: &[(Option<String>, String, bool)],
) -> Result<Keep> {
    let mut keep = Keep::create(project, name);
    for (id, text, pinned) in rules {
        let taken = keep
            .rules()?
            .iter()
            .any(|rule| Some(&rule.id) == id.as_ref());
        match id {
            Some(id) if RULE_ID.is_match(id) && !taken => {
                keep.add_rule_with_id(id, text, *pinned)?
            }
            _ => {
                keep.add_rule(text, *pinned)?;
            }
        }
    }
    Ok(keep)
}

/// CLAUDE.md with an `@AGENTS.md` import added at the end, so Claude Code also
/// loads AGENTS.md (it skips AGENTS.md when a CLAUDE.md applies). `None` when
/// the file already imports it.
pub fn with_agents_import(claude_md: &str) -> Option<String> {
    if claude_md.contains("@AGENTS.md") {
        return None;
    }
    Some(append_line(claude_md, "@AGENTS.md"))
}

/// `text` with `line` added at the end after a blank line, in the file's own
/// line endings. Undo's `RemoveLine` takes both out again.
pub(crate) fn append_line(text: &str, line: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = text.to_string();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push_str(newline);
        }
        out.push_str(newline);
    }
    out.push_str(line);
    out.push_str(newline);
    out
}

/// Grace's block, with `\n` line endings. Decisions get their own section,
/// only when there are some, so a block without them reads as it did in M1.
pub fn render_block(rules: &[Rule], decisions: &[Decision]) -> String {
    let mut lines = vec![BLOCK_BEGIN.to_string(), "## Project rules".to_string()];
    lines.extend(
        rules
            .iter()
            .map(|rule| format!("- [{}] {}", rule.id, rule.text)),
    );
    if !decisions.is_empty() {
        lines.push("## Decisions".to_string());
        lines.extend(
            decisions
                .iter()
                .map(|decision| format!("- [{}] {}", decision.id, decision.text)),
        );
    }
    lines.push(BLOCK_END.to_string());
    lines.join("\n")
}

/// AGENTS.md without Grace's block, or `None` when it has none. Text outside
/// the markers stays, less the blank line Grace adds before a block it
/// appends.
pub fn without_block(text: &str) -> Option<String> {
    let start = text.find(BEGIN_PREFIX)?;
    let end = start + text[start..].find(BLOCK_END)? + BLOCK_END.len();
    let mut before = &text[..start];
    let mut after = &text[end..];
    for ending in ["\r\n", "\n"] {
        if let Some(rest) = after.strip_prefix(ending) {
            after = rest;
            break;
        }
    }
    for blank in ["\r\n\r\n", "\n\n"] {
        if before.ends_with(blank) {
            before = &before[..before.len() - blank.len() / 2];
            break;
        }
    }
    Some(format!("{before}{after}"))
}

/// AGENTS.md with Grace's block set to these rules and decisions. Text outside
/// the markers is kept byte for byte, and so are the file's line endings.
pub fn apply_block(
    existing: Option<&str>,
    rules: &[Rule],
    decisions: &[Decision],
) -> Result<String> {
    let Some(text) = existing else {
        return Ok(format!("{}\n", render_block(rules, decisions)));
    };
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let block = render_block(rules, decisions).replace('\n', newline);
    match (text.find(BEGIN_PREFIX), text.find(BLOCK_END)) {
        (Some(start), Some(end)) if end > start => {
            let end = end + BLOCK_END.len();
            Ok(format!("{}{block}{}", &text[..start], &text[end..]))
        }
        (None, None) => {
            let mut out = text.to_string();
            if !out.is_empty() {
                if !out.ends_with('\n') {
                    out.push_str(newline);
                }
                out.push_str(newline);
            }
            out.push_str(&block);
            out.push_str(newline);
            Ok(out)
        }
        (Some(_), _) => bail!(
            "AGENTS.md has Grace's start marker but no end marker ({BLOCK_END}) after it. Fix or remove the marker, then try again."
        ),
        (None, Some(_)) => bail!(
            "AGENTS.md has Grace's end marker ({BLOCK_END}) but no start marker. Fix or remove it, then try again."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The same examples as the app's, in `ui/src/strings/en.test.ts`.
    #[test]
    fn a_rule_goes_by_its_own_words() {
        let long = "x".repeat(60);
        let cut = format!("“{}…” (R1)", "x".repeat(40));
        for (text, name) in [
            ("Use pnpm, never npm.", "“Use pnpm, never npm” (R1)"),
            (
                "Never touch the migrations folder without asking me first",
                "“Never touch the migrations folder…” (R1)",
            ),
            (
                "Answer in Dutch, in short and plain words, always",
                "“Answer in Dutch, in short and plain…” (R1)",
            ),
            (&long, &cut),
        ] {
            assert_eq!(rule_name("R1", text), name);
        }
    }

    fn rule(id: &str, text: &str) -> Rule {
        Rule {
            id: id.into(),
            text: text.into(),
            pinned: false,
            applies_to: vec![],
            check: None,
        }
    }

    fn rule_r(id: &str, text: &str) -> Rule {
        rule(id, text)
    }

    fn project() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn taking_the_block_out_restores_the_text_around_it() {
        let rules = [rule("R1", "Use pnpm, never npm.")];
        let block = |text: Option<&str>| apply_block(text, &rules, &[]).unwrap();
        assert_eq!(
            without_block(&block(Some("# Agents\n"))).as_deref(),
            Some("# Agents\n")
        );
        assert_eq!(
            without_block(&block(Some("# Agents\r\n"))).as_deref(),
            Some("# Agents\r\n")
        );
        // A file Grace created holds nothing else.
        assert_eq!(without_block(&block(None)).as_deref(), Some(""));
        // What someone wrote after the block stays.
        let added = format!(
            "{}\n## Testing\nRun pnpm test first.\n",
            block(Some("# Agents\n"))
        );
        assert_eq!(
            without_block(&added).as_deref(),
            Some("# Agents\n\n## Testing\nRun pnpm test first.\n")
        );
        assert_eq!(without_block("# Agents\n"), None);
    }

    #[test]
    fn a_project_without_rules_has_no_file() {
        let dir = project();
        assert!(Keep::load(dir.path()).unwrap().is_none());
    }

    #[test]
    fn new_rules_get_the_next_free_ids_and_survive_a_save() {
        let dir = project();
        let mut keep = Keep::create(dir.path(), "Maple & Moss");
        assert_eq!(keep.add_rule("Use pnpm, never npm.", true).unwrap(), "R1");
        assert_eq!(
            keep.add_rule("  Never edit files in\nmigrations/.  ", false)
                .unwrap(),
            "R2"
        );
        assert_eq!(
            keep.add_decision("Use PostgreSQL, not MySQL.", "2026-11-26")
                .unwrap(),
            "D1"
        );
        keep.save().unwrap();

        let text = std::fs::read_to_string(Keep::path_for(dir.path())).unwrap();
        insta::assert_snapshot!(text);

        let keep = Keep::load(dir.path()).unwrap().unwrap();
        assert_eq!(keep.project().as_deref(), Some("Maple & Moss"));
        assert_eq!(
            keep.rules().unwrap(),
            vec![
                Rule {
                    pinned: true,
                    ..rule("R1", "Use pnpm, never npm.")
                },
                rule("R2", "Never edit files in migrations/."),
            ]
        );
        assert_eq!(
            keep.decisions().unwrap(),
            vec![Decision {
                id: "D1".into(),
                date: Some("2026-11-26".into()),
                text: "Use PostgreSQL, not MySQL.".into(),
            }]
        );
    }

    #[test]
    fn hand_edits_comments_and_unknown_keys_survive() {
        let dir = project();
        let path = Keep::path_for(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = "# Our rules. Ask before changing.\nversion = 1\nproject = \"app\"\n\n[[rules]]\nid = \"R3\"   # the important one\ntext = \"Use pnpm.\"\napplies_to = [\"src/**\"]\ncheck = { type = \"bash_forbid\", pattern = 'npm install' }\n";
        std::fs::write(&path, original).unwrap();

        let mut keep = Keep::load(dir.path()).unwrap().unwrap();
        assert_eq!(
            keep.rules().unwrap()[0].applies_to,
            vec!["src/**".to_string()]
        );
        assert_eq!(keep.add_rule("Write tests first.", false).unwrap(), "R4");
        keep.save().unwrap();

        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(
            saved.starts_with(original),
            "the existing text changed:\n{saved}"
        );
        assert!(saved.contains("Write tests first."));
    }

    fn write_keep(dir: &tempfile::TempDir, text: &str) -> PathBuf {
        let path = Keep::path_for(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn checks_load_and_round_trip_unchanged() {
        let dir = project();
        let original = "version = 1\nproject = \"app\"\n\n[[rules]]\nid = \"R1\"\ntext = \"Use pnpm, never npm.\"\ncheck = { type = \"bash_forbid\", pattern = '\\bnpm install\\b', block = true }\n";
        let path = write_keep(&dir, original);
        let keep = Keep::load(dir.path()).unwrap().unwrap();
        assert_eq!(
            keep.rules().unwrap()[0].check,
            Some(Check {
                kind: CheckKind::BashForbid {
                    pattern: r"\bnpm install\b".into()
                },
                block: true
            })
        );
        keep.save().unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn set_check_writes_an_inline_table_and_keeps_comments() {
        let dir = project();
        let path = write_keep(
            &dir,
            "# Our rules.\nversion = 1\n\n[[rules]]\nid = \"R3\"   # the important one\ntext = \"Never edit files in migrations/.\"\n",
        );
        let check = Check {
            kind: CheckKind::PathForbid {
                glob: "migrations/**".into(),
            },
            block: true,
        };
        let mut keep = Keep::load(dir.path()).unwrap().unwrap();
        assert_eq!(
            keep.set_check("R3", Some(&check)).unwrap().check,
            Some(check.clone())
        );
        keep.save().unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with("# Our rules.\n"), "{saved}");
        assert!(
            saved.contains("id = \"R3\"   # the important one"),
            "{saved}"
        );
        assert!(
            saved.contains(
                "check = { type = \"path_forbid\", glob = \"migrations/**\", block = true }"
            ),
            "{saved}"
        );

        let mut keep = Keep::load(dir.path()).unwrap().unwrap();
        assert_eq!(keep.rules().unwrap()[0].check, Some(check));
        assert_eq!(keep.set_check("R3", None).unwrap().check, None);
        keep.save().unwrap();
        let removed = std::fs::read_to_string(&path).unwrap();
        assert!(!removed.contains("check"), "{removed}");
        assert!(removed.contains("# the important one"), "{removed}");
        assert!(keep.set_check("R9", None).is_err());
    }

    #[test]
    fn set_check_refuses_a_bad_pattern_and_changes_nothing() {
        let dir = project();
        let mut keep = Keep::create(dir.path(), "app");
        keep.add_rule("Use pnpm.", false).unwrap();
        let bad = Check {
            kind: CheckKind::BashForbid {
                pattern: "(npm".into(),
            },
            block: false,
        };
        let err = keep.set_check("R1", Some(&bad)).unwrap_err().to_string();
        assert!(
            err.starts_with("R1's check has a pattern Grace can't read: ") && err.contains("(npm"),
            "{err}"
        );
        assert_eq!(keep.rules().unwrap()[0].check, None);
    }

    #[test]
    fn broken_checks_are_explained_in_plain_words() {
        let dir = project();
        let error = |check: &str| {
            write_keep(
                &dir,
                &format!("[[rules]]\nid = \"R1\"\ntext = \"A\"\ncheck = {check}\n"),
            );
            Keep::load(dir.path())
                .unwrap()
                .unwrap()
                .rules()
                .unwrap_err()
                .to_string()
        };
        let bad = error("{ type = \"bash_forbid\", pattern = '(npm' }");
        assert!(
            bad.starts_with("R1's check has a pattern Grace can't read: ") && bad.contains("(npm"),
            "{bad}"
        );
        let unknown = error("{ type = \"nope\", pattern = 'x' }");
        assert!(
            unknown.contains("\"nope\"") && unknown.contains("bash_forbid"),
            "{unknown}"
        );
        let missing = error("{ type = \"path_forbid\" }");
        assert!(missing.contains("glob"), "{missing}");
        let untyped = error("\"npm\"");
        assert!(untyped.contains("R1's check"), "{untyped}");
    }

    #[test]
    fn broken_rules_are_explained_in_plain_words() {
        let dir = project();
        let path = Keep::path_for(dir.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "[[rules]]\nid = \"R1\"\ntext = \"A\"\n[[rules]]\nid = \"R1\"\ntext = \"B\"\n",
        )
        .unwrap();
        let err = Keep::load(dir.path())
            .unwrap()
            .unwrap()
            .rules()
            .unwrap_err();
        assert!(err.to_string().contains("R1 appears twice"), "{err}");

        std::fs::write(&path, "[[rules]]\nid = \"rule one\"\ntext = \"A\"\n").unwrap();
        let err = Keep::load(dir.path())
            .unwrap()
            .unwrap()
            .rules()
            .unwrap_err();
        assert!(err.to_string().contains("\"rule one\""), "{err}");

        let mut keep = Keep::create(dir.path(), "app");
        assert!(keep.add_rule("   ", false).is_err());
        assert!(keep.add_rule(BLOCK_END, false).is_err());
        keep.add_rule_with_id("R7", "Keep it.", false).unwrap();
        assert!(keep.add_rule_with_id("R7", "Again.", false).is_err());
        assert_eq!(keep.add_rule("Next.", false).unwrap(), "R8");
    }

    #[test]
    fn imports_rules_with_ids_when_the_file_has_them() {
        let markdown = "# AGENTS.md\n\n- Spec: `docs/GRACE_SPEC.md`\n\n## Rules\n\n- [R1] Read `docs/STATUS.md` first.\n- [R2] Build only the current milestone.\n  More words on the next line are ignored.\n\n```text\n- [R9] not a rule, just an example\n```\n";
        assert_eq!(
            import_rules(markdown),
            vec![
                ImportedRule {
                    id: Some("R1".into()),
                    text: "Read `docs/STATUS.md` first.".into()
                },
                ImportedRule {
                    id: Some("R2".into()),
                    text: "Build only the current milestone.".into()
                },
            ]
        );
    }

    #[test]
    fn imports_every_list_item_when_none_has_an_id() {
        let markdown = "Notes\r\n\r\n* Use pnpm, never npm.\r\n1. Never edit migrations/.\r\n- [ ] a task, not a rule\r\n- Use pnpm, never npm.\r\n";
        assert_eq!(
            import_rules(markdown),
            vec![
                ImportedRule {
                    id: None,
                    text: "Use pnpm, never npm.".into()
                },
                ImportedRule {
                    id: None,
                    text: "Never edit migrations/.".into()
                },
            ]
        );
    }

    #[test]
    fn import_skips_graces_own_block() {
        let markdown = format!(
            "- [R1] Mine.\n{BLOCK_BEGIN}\n## Project rules\n- [R2] From Grace.\n{BLOCK_END}\n"
        );
        assert_eq!(
            import_rules(&markdown),
            vec![ImportedRule {
                id: Some("R1".into()),
                text: "Mine.".into()
            }]
        );
    }

    #[test]
    fn edits_a_rule_in_place() {
        let dir = project();
        let mut keep = Keep::create(dir.path(), "app");
        keep.add_rule("Use pnpm.", false).unwrap();
        keep.add_rule("Write tests.", false).unwrap();
        let rule = keep
            .update_rule("R1", Some("Use pnpm, never npm."), Some(true))
            .unwrap();
        assert_eq!(
            rule,
            Rule {
                pinned: true,
                ..rule_r("R1", "Use pnpm, never npm.")
            }
        );
        let rule = keep.update_rule("R1", None, Some(false)).unwrap();
        assert!(!rule.pinned);
        assert_eq!(keep.rules().unwrap()[1].text, "Write tests.");
        assert!(keep.update_rule("R9", Some("x"), None).is_err());
        assert!(keep.update_rule("R1", Some("  "), None).is_err());
    }

    #[test]
    fn adds_the_agents_import_to_claude_md_once() {
        let plain = with_agents_import("# Notes\n- Small commits.").unwrap();
        assert_eq!(plain, "# Notes\n- Small commits.\n\n@AGENTS.md\n");
        let windows = with_agents_import("Notes\r\n").unwrap();
        assert_eq!(windows, "Notes\r\n\r\n@AGENTS.md\r\n");
        assert_eq!(with_agents_import("See @AGENTS.md for rules.\n"), None);
    }

    #[test]
    fn renders_the_block() {
        let block = render_block(
            &[
                rule("R1", "Use pnpm, never npm."),
                rule("R2", "Never edit migrations/."),
            ],
            &[],
        );
        assert_eq!(
            block,
            format!(
                "{BLOCK_BEGIN}\n## Project rules\n- [R1] Use pnpm, never npm.\n- [R2] Never edit migrations/.\n{BLOCK_END}"
            )
        );
    }

    #[test]
    fn decisions_render_only_when_present() {
        let rules = [rule("R1", "Use pnpm, never npm.")];
        assert_eq!(
            render_block(&rules, &[]),
            format!("{BLOCK_BEGIN}\n## Project rules\n- [R1] Use pnpm, never npm.\n{BLOCK_END}")
        );
        let decisions = [Decision {
            id: "D1".into(),
            date: Some("2026-12-03".into()),
            text: "R1 wins: Use pnpm, never npm.".into(),
        }];
        assert_eq!(
            render_block(&rules, &decisions),
            format!(
                "{BLOCK_BEGIN}\n## Project rules\n- [R1] Use pnpm, never npm.\n## Decisions\n- [D1] R1 wins: Use pnpm, never npm.\n{BLOCK_END}"
            )
        );
        let file = apply_block(Some("Intro\r\n"), &rules, &decisions).unwrap();
        assert!(
            file.contains("## Decisions\r\n- [D1] R1 wins: Use pnpm, never npm.\r\n"),
            "{file}"
        );
    }

    #[test]
    fn to_text_is_what_save_writes() {
        let dir = project();
        let mut keep = Keep::create(dir.path(), "Maple & Moss");
        keep.add_rule("Use pnpm, never npm.", false).unwrap();
        let text = keep.to_text();
        assert!(text.starts_with(HEADER), "{text}");
        keep.save().unwrap();
        assert_eq!(
            std::fs::read_to_string(Keep::path_for(dir.path())).unwrap(),
            text
        );
        let loaded = Keep::load(dir.path()).unwrap().unwrap();
        assert_eq!(loaded.to_text(), text, "a loaded file keeps its own text");
    }

    #[test]
    fn adds_the_block_to_a_new_or_existing_file_and_is_idempotent() {
        let rules = [rule("R1", "Use pnpm.")];
        let created = apply_block(None, &rules, &[]).unwrap();
        assert_eq!(created, format!("{}\n", render_block(&rules, &[])));

        let existing = "# My agents\n\nBe nice.";
        let once = apply_block(Some(existing), &rules, &[]).unwrap();
        assert!(once.starts_with("# My agents\n\nBe nice.\n\n"), "{once}");
        assert_eq!(apply_block(Some(&once), &rules, &[]).unwrap(), once);
    }

    #[test]
    fn replaces_only_what_is_between_the_markers() {
        let before = "Intro  \r\n";
        let after = "\r\nOutro with trailing spaces   \r\n";
        let file =
            format!("{before}<!-- grace:begin old note -->\r\n- [R1] Old.\r\n{BLOCK_END}{after}");
        let updated = apply_block(Some(&file), &[rule("R1", "New.")], &[]).unwrap();
        assert_eq!(
            updated,
            format!(
                "{before}{BLOCK_BEGIN}\r\n## Project rules\r\n- [R1] New.\r\n{BLOCK_END}{after}"
            )
        );
    }

    #[test]
    fn refuses_to_guess_when_a_marker_is_missing() {
        let file = format!("Intro\n{BLOCK_BEGIN}\n- [R1] Old.\n");
        let err = apply_block(Some(&file), &[rule("R1", "New.")], &[]).unwrap_err();
        assert!(err.to_string().contains(BLOCK_END), "{err}");
    }
}
