//! Context packs (spec §8.7): a brief to paste into ChatGPT, Claude, Gemini or
//! any other chat. Rules only, no AI (R10).
//!
//! A pack fits its budget. What doesn't fit is left out whole, the least
//! important first, and the pack says so. A rule is never shortened, and one
//! that's left out is named.

use crate::keep::Keep;
use crate::resume::{self, Card, estimate_tokens};
use crate::store::{ProjectRow, Store};
use crate::{Redactor, TaskStatus, handoff, listed, one_line, profile, timefmt};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// The most of the current task a pack has.
const TASK_CHARS: usize = 500;
/// How the hand-off's note starts the line with the last prompt.
const ASKED: &str = "Last asked: ";

/// Where a pack will be pasted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    ChatGpt,
    Claude,
    Gemini,
    Generic,
}

impl Target {
    pub const ALL: [Target; 4] = [
        Target::ChatGpt,
        Target::Claude,
        Target::Gemini,
        Target::Generic,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Target::ChatGpt => "chatgpt",
            Target::Claude => "claude",
            Target::Gemini => "gemini",
            Target::Generic => "generic",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Target::ChatGpt => "ChatGPT",
            Target::Claude => "Claude",
            Target::Gemini => "Gemini",
            Target::Generic => "another chat",
        }
    }

    pub fn parse(name: &str) -> Option<Target> {
        Target::ALL
            .into_iter()
            .find(|target| target.as_str() == name)
    }

    /// The most tokens a pack for it takes, unless the person says otherwise.
    /// These are Grace's own choices, well under what each chat can hold. Any
    /// other chat can be a small model with a window of 4,096.
    pub fn budget(self) -> usize {
        match self {
            Target::ChatGpt => 2_000,
            Target::Claude | Target::Gemini => 4_000,
            Target::Generic => 1_000,
        }
    }
}

/// What to pack, and for whom.
#[derive(Debug, Clone)]
pub struct Ask {
    pub target: Target,
    /// The target's own when there's none.
    pub budget: Option<usize>,
    /// What the person lets Grace say about them.
    pub profile: Option<String>,
}

/// A rule or decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    pub id: String,
    pub text: String,
}

/// What didn't fit, redacted as the pack is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    pub rules: Vec<Entry>,
    pub decisions: Vec<Entry>,
    /// Lines of the profile.
    pub profile: Vec<String>,
    /// Lines on where the person left off.
    pub left_off: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pack {
    pub target: Target,
    /// Ready to paste.
    pub text: String,
    /// A safe guess (`resume::estimate_tokens`), never over the budget.
    pub tokens: usize,
    pub budget: usize,
    pub left_out: LeftOut,
}

/// A pack's sections, in the order they are on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Profile,
    Rules,
    Decisions,
    LeftOff,
}

impl Section {
    const ALL: [Section; 4] = [
        Section::Profile,
        Section::Rules,
        Section::Decisions,
        Section::LeftOff,
    ];

    fn heading(self) -> &'static str {
        match self {
            Section::Profile => "About me",
            Section::Rules => "Rules to follow",
            Section::Decisions => "Decisions already made",
            Section::LeftOff => "Where I left off",
        }
    }
}

/// How much a part matters, most first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Importance {
    Rule,
    LastSession,
    Decision,
    OtherWork,
    Profile,
    Files,
}

/// One line of a pack, in it whole or not at all.
struct Part {
    section: Section,
    importance: Importance,
    /// Which goes in first among equals.
    rank: usize,
    line: String,
    /// The rule or decision it is.
    entry: Option<Entry>,
    included: bool,
}

/// A pack for a project, with the profile the person approved.
pub fn for_project(
    store: &Store,
    project: &ProjectRow,
    target: Target,
    budget: Option<usize>,
    now_ms: i64,
) -> Result<Pack> {
    let ask = Ask {
        target,
        budget,
        profile: profile::get(store)?.map(|profile| profile.text),
    };
    build(store, project, &ask, now_ms)
}

/// A pack for a project. Without a session yet, it has what there is.
pub fn build(store: &Store, project: &ProjectRow, ask: &Ask, now_ms: i64) -> Result<Pack> {
    let folder = Path::new(&project.path);
    if !folder.is_dir() {
        bail!(
            "{}'s folder isn't at {} any more, so Grace can't read its rules.",
            project.name,
            project.path
        );
    }
    let redactor = Redactor::default();
    let card = resume::card(store, project.id)?;
    let (task, last_asked) = current_task(card.as_ref(), &redactor);

    let mut parts = Vec::new();
    // All at once, since a secret can take more than one line.
    let profile = redactor.redact(ask.profile.as_deref().unwrap_or_default());
    let lines = profile.lines().map(str::trim_end);
    for (rank, line) in lines.filter(|line| !line.is_empty()).enumerate() {
        parts.push(Part::new(
            Section::Profile,
            Importance::Profile,
            rank,
            line.into(),
        ));
    }
    if let Some(keep) = Keep::load(folder)? {
        kept(&keep, &redactor, &mut parts)?;
    }
    if let Some(card) = &card {
        left_off(card, now_ms, last_asked, &mut parts);
    }

    let draft = Draft {
        intro: format!(
            "Please help me with my project {}. This is what you need to know. Grace, an app on my computer, put it together on {}.",
            redactor.summary(&project.name, 60),
            utc_minute(now_ms)
        ),
        parts,
        task,
    };
    draft.fit(ask.target, ask.budget.unwrap_or(ask.target.budget()))
}

/// The project's rules and decisions.
fn kept(keep: &Keep, redactor: &Redactor, parts: &mut Vec<Part>) -> Result<()> {
    let clean = |text: &str| one_line(&redactor.redact(text));
    let rules = keep.rules()?;
    let count = rules.len();
    for (index, rule) in rules.into_iter().enumerate() {
        let entry = Entry {
            text: clean(&rule.text),
            id: rule.id,
        };
        let line = format!("- [{}] {}", entry.id, entry.text);
        let rank = if rule.pinned { index } else { count + index };
        let part = Part::new(Section::Rules, Importance::Rule, rank, line);
        parts.push(part.with(entry));
    }
    let decisions = keep.decisions()?;
    let count = decisions.len();
    for (index, decision) in decisions.into_iter().enumerate() {
        let entry = Entry {
            text: clean(&decision.text),
            id: decision.id,
        };
        let date = decision.date.map(|date| format!(" ({})", clean(&date)));
        let line = format!(
            "- [{}] {}{}",
            entry.id,
            entry.text,
            date.unwrap_or_default()
        );
        // The newest is the last one in the file.
        let rank = count - index;
        let part = Part::new(Section::Decisions, Importance::Decision, rank, line);
        parts.push(part.with(entry));
    }
    Ok(())
}

/// The hand-off's note, less what belongs to a hand-off: its request, which is
/// the first line, the next step, which is the current task here, and the mark.
fn left_off(card: &Card, now_ms: i64, task_is_last_asked: bool, parts: &mut Vec<Part>) {
    let note = resume::handoff_note(card, now_ms, "");
    for (rank, line) in note.lines().enumerate().skip(1) {
        let asked = line.starts_with(ASKED);
        if line.starts_with("Next step: ")
            || line.starts_with(handoff::MARK)
            || (asked && task_is_last_asked)
        {
            continue;
        }
        let importance = if line.starts_with("Files changed: ") {
            Importance::Files
        } else if line.starts_with("My own to-dos: ") || line.starts_with("Open problems") {
            Importance::OtherWork
        } else {
            Importance::LastSession
        };
        parts.push(Part::new(Section::LeftOff, importance, rank, line.into()));
    }
}

/// What the person is working on, and whether that's what they last asked: the
/// task in progress, the next one, their own first to-do, or the last prompt.
fn current_task(card: Option<&Card>, redactor: &Redactor) -> (String, bool) {
    let unknown = || ("I'll tell you in my next message.".to_string(), false);
    let Some(card) = card else {
        return unknown();
    };
    let tasks = &card.open_tasks;
    let task = tasks
        .iter()
        .find(|task| task.status == TaskStatus::InProgress)
        .or(tasks.first())
        .map(|task| &task.text)
        .or(card.your_tasks.first().map(|task| &task.text));
    match (task, &card.last_asked) {
        (Some(task), _) => (redactor.summary(task, TASK_CHARS), false),
        (None, Some(asked)) => {
            let text = redactor.summary(&asked.text, TASK_CHARS);
            let tool = card.last_session.tool;
            let text = match tool.is_web() {
                true => format!("From a {} chat I saved: “{text}”", tool.display_name()),
                false => text,
            };
            (text, true)
        }
        (None, None) => unknown(),
    }
}

impl Part {
    fn new(section: Section, importance: Importance, rank: usize, line: String) -> Part {
        Part {
            section,
            importance,
            rank,
            line,
            entry: None,
            included: false,
        }
    }

    fn with(mut self, entry: Entry) -> Part {
        self.entry = Some(entry);
        self
    }
}

/// A pack being put together.
struct Draft {
    intro: String,
    /// In the order they are on the page.
    parts: Vec<Part>,
    task: String,
}

impl Draft {
    fn fit(mut self, target: Target, budget: usize) -> Result<Pack> {
        self.include_all(true);
        let all = estimate_tokens(&self.text());
        if all > budget {
            self.include_all(false);
            let least = estimate_tokens(&self.text());
            if least > budget {
                bail!(
                    "A pack for this project needs room for at least {} tokens, and {budget} isn't enough.",
                    least.min(all)
                );
            }
            self.fill(budget);
        }
        let text = self.text();
        Ok(Pack {
            target,
            tokens: estimate_tokens(&text),
            text,
            budget,
            left_out: self.left_out(),
        })
    }

    fn include_all(&mut self, included: bool) {
        for part in &mut self.parts {
            part.included = included;
        }
    }

    /// Takes in the most important parts that fit. Once one doesn't, nothing
    /// less important goes in its place.
    fn fill(&mut self, budget: usize) {
        let mut order: Vec<usize> = (0..self.parts.len()).collect();
        order.sort_by_key(|&index| (self.parts[index].importance, self.parts[index].rank));
        let mut full_at = None;
        for index in order {
            let importance = self.parts[index].importance;
            if full_at.is_some_and(|full_at| full_at < importance) {
                break;
            }
            self.parts[index].included = true;
            if estimate_tokens(&self.text()) > budget {
                self.parts[index].included = false;
                full_at = Some(importance);
            }
        }
    }

    fn text(&self) -> String {
        let mut text = self.intro.clone();
        for section in Section::ALL {
            let mut lines = self
                .parts
                .iter()
                .filter(|part| part.section == section && part.included)
                .peekable();
            if lines.peek().is_some() {
                text += &format!("\n\n## {}", section.heading());
            }
            for part in lines {
                text.push('\n');
                text += &part.line;
            }
        }
        if let Some(left_out) = self.what_is_missing() {
            text += &format!("\n\n{left_out}");
        }
        text + "\n\n## Current task\n" + &self.task
    }

    fn missing(&self, section: Section) -> impl Iterator<Item = &Part> {
        self.parts
            .iter()
            .filter(move |part| part.section == section && !part.included)
    }

    /// One sentence on what didn't fit, for the AI that reads the pack.
    fn what_is_missing(&self) -> Option<String> {
        let mut missing = Vec::new();
        let rules = self.missing(Section::Rules);
        let rules: Vec<&str> = rules
            .filter_map(|part| part.entry.as_ref())
            .map(|rule| rule.id.as_str())
            .collect();
        match rules.as_slice() {
            [] => {}
            [one] => missing.push(format!("rule {one}")),
            more => missing.push(format!("rules {}", more.join(", "))),
        }
        match self.missing(Section::Decisions).count() {
            0 => {}
            1 => missing.push("1 decision".into()),
            count => missing.push(format!("{count} decisions")),
        }
        for (section, what) in [
            (Section::Profile, "my profile"),
            (Section::LeftOff, "where I left off"),
        ] {
            let some_is_there = self
                .parts
                .iter()
                .any(|part| part.section == section && part.included);
            match self.missing(section).next() {
                Some(_) if some_is_there => missing.push(format!("part of {what}")),
                Some(_) => missing.push(what.into()),
                None => {}
            }
        }
        if missing.is_empty() {
            return None;
        }
        let missing: Vec<&str> = missing.iter().map(String::as_str).collect();
        Some(format!(
            "There wasn't room for {}. Ask me for what you need.",
            listed(&missing)
        ))
    }

    fn left_out(&self) -> LeftOut {
        let entries = |section| {
            let missing = self.missing(section);
            missing.filter_map(|part| part.entry.clone()).collect()
        };
        let lines = |section| {
            let missing = self.missing(section);
            missing.map(|part| part.line.clone()).collect()
        };
        LeftOut {
            rules: entries(Section::Rules),
            decisions: entries(Section::Decisions),
            profile: lines(Section::Profile),
            left_off: lines(Section::LeftOff),
        }
    }
}

/// "2026-12-17 10:09 UTC".
fn utc_minute(ms: i64) -> String {
    let stamp = timefmt::format_rfc3339_ms(ms);
    format!("{} {} UTC", &stamp[..10], &stamp[11..16])
}
