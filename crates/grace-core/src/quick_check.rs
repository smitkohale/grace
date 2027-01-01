//! The Quick check (spec §8.8, "Readback"): a few short questions that show
//! whether an AI still knows the rules, such as "Which rule covers
//! `migrations/`?". The answer is a rule's ID, so Grace scores it without AI.
//!
//! It spends the person's own tokens, so [`plan`] says how many first, and
//! [`run`] asks only after a yes to that number. Asking goes through
//! [`Asker`], in a session apart from the person's own. Nothing here starts an
//! AI; the commands for that are in `docs/plans/m7-memory-quick.md`.

use crate::ToolId;
use crate::checks::{self, Call, Check, CheckKind, Compiled, OrderState};
use crate::keep::Rule;
use crate::redact::{Redactor, one_line, truncate_chars};
use crate::resume::estimate_tokens;
use anyhow::{Result, anyhow, bail};
use regex::Regex;
use serde::Serialize;
use serde_json::json;
use std::path::Path;
use std::sync::LazyLock;

/// How many questions to ask, unless told otherwise.
pub const QUESTIONS: usize = 5;
/// What one answer takes: a number, an ID and a few words.
const ANSWER_TOKENS: usize = 12;
const RULE_CHARS: usize = 200;
const SAID_CHARS: usize = 160;

/// Where the questions go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "way", rename_all = "snake_case")]
pub enum Way {
    /// A copy of a chat, which shows what's left of the rules there. The AI
    /// reads the whole chat again, so that counts too, when Grace knows it.
    CopyOfChat { chat_tokens: Option<usize> },
    /// A new chat, which shows whether the rules arrive at all.
    NewChat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Question {
    /// The rule it's about.
    pub rule_id: String,
    pub text: String,
    /// The IDs that are right: other rules can cover the same thing.
    pub answers: Vec<String>,
}

/// What a check is likely to take, in tokens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cost {
    pub questions: usize,
    pub answers: usize,
    /// The chat so far, when it's known and sent again.
    pub chat: Option<usize>,
    pub total: usize,
    /// All of it in plain words.
    pub sentence: String,
}

/// A check, as shown before anything is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub ai: ToolId,
    pub questions: Vec<Question>,
    /// Exactly what is sent.
    pub prompt: String,
    pub cost: Cost,
}

/// An AI's reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    /// It opened a file or ran something, so it may have read the rules just
    /// now.
    pub looked_up: bool,
    /// What the AI says it took.
    pub tokens: Option<u64>,
}

/// Asks an AI once, in a session of its own that the person's chats and files
/// don't notice. Tests use a stand-in.
pub trait Asker {
    fn ask(&mut self, prompt: &str) -> Result<Reply>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Right,
    Wrong,
    /// It answered without naming a rule.
    DidntKnow,
    /// It left the question out.
    NoAnswer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub question: Question,
    pub mark: Mark,
    /// The AI's own words, redacted. Label them "model opinion" (R10).
    pub said: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub answers: Vec<Answer>,
    pub right: usize,
    /// The rules it got wrong, didn't know or left out.
    pub missed: Vec<String>,
    /// False when the AI looked something up, which proves nothing.
    pub counts: bool,
    pub tokens: Option<u64>,
    pub summary: String,
}

// Questions.

/// The questions for these rules, pinned ones first and at most `most`, with
/// what asking them costs.
pub fn plan(ai: ToolId, rules: &[Rule], way: &Way, most: usize) -> Result<Plan> {
    if rules.is_empty() {
        bail!("This project has no rules to ask about. Add one first.");
    }
    let mut order: Vec<&Rule> = rules.iter().collect();
    order.sort_by_key(|rule| !rule.pinned);
    let mut questions: Vec<Question> = Vec::new();
    for rule in order.into_iter().take(most.max(1)) {
        questions.push(question(rule, rules, &questions));
    }
    let prompt = prompt(&questions);
    let cost = cost(&prompt, questions.len(), way);
    Ok(Plan {
        ai,
        questions,
        prompt,
        cost,
    })
}

fn clean(text: &str) -> String {
    one_line(&Redactor::default().redact(text))
}

static ANY_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bR[0-9]+\b").unwrap());

/// A question about `rule`: by the folder or the command it covers, or else by
/// its words.
fn question(rule: &Rule, rules: &[Rule], asked: &[Question]) -> Question {
    let mut places = rule.applies_to.iter().filter(|glob| !everywhere(glob));
    let topic = match kind(rule) {
        Some(CheckKind::PathForbid { glob }) => Some(Topic::Place(glob)),
        Some(CheckKind::BashForbid { pattern }) => {
            checks::pattern_to_plain(&pattern).map(Topic::Command)
        }
        _ => places.next().cloned().map(Topic::Place),
    };
    let by_topic = topic.map(|topic| {
        let text = match &topic {
            Topic::Place(glob) => format!("Which rule covers `{}`?", shown(glob)),
            Topic::Command(command) => format!("Which rule covers running `{command}`?"),
        };
        let fits = rules
            .iter()
            .filter(|other| other.id == rule.id || topic.fits(other));
        (text, fits.map(|rule| rule.id.clone()).collect::<Vec<_>>())
    });
    let by_topic = by_topic.map(|(text, answers)| (clean(&text), answers));
    let fresh = by_topic.filter(|(text, _)| {
        !asked.iter().any(|known| known.text == *text) && !ANY_ID.is_match(text)
    });
    let (text, answers) = fresh.unwrap_or_else(|| {
        // Its own ID, or another's, would give answers away.
        let words = clean(&rule.text);
        let words = ANY_ID.replace_all(&words, "…");
        let same = rules
            .iter()
            .filter(|other| clean(&other.text) == clean(&rule.text));
        (
            format!("Which rule says “{}”?", truncate_chars(&words, RULE_CHARS)),
            same.map(|rule| rule.id.clone()).collect(),
        )
    });
    Question {
        rule_id: rule.id.clone(),
        text,
        answers,
    }
}

/// What the rule forbids, by its own check or the one its words suggest.
fn kind(rule: &Rule) -> Option<CheckKind> {
    let own = rule.check.as_ref().map(|check| check.kind.clone());
    own.or_else(|| checks::suggest(&rule.text))
}

fn everywhere(glob: &str) -> bool {
    matches!(glob, "**" | "**/*" | "*")
}

/// `migrations/**` as people write it: `migrations/`.
fn shown(glob: &str) -> String {
    match glob.strip_suffix("/**") {
        Some(folder) => format!("{folder}/"),
        None => glob.to_string(),
    }
}

enum Topic {
    /// A glob.
    Place(String),
    Command(String),
}

impl Topic {
    /// Whether another rule covers it too, so naming that one is right as
    /// well: by its check, its files or its words.
    fn fits(&self, rule: &Rule) -> bool {
        let words = match self {
            Topic::Place(glob) => shown(glob),
            Topic::Command(command) => command.clone(),
        };
        let pattern = checks::plain_to_pattern(words.trim_end_matches('/'));
        if Regex::new(&pattern).is_ok_and(|words| words.is_match(&rule.text)) {
            return true;
        }
        match self {
            Topic::Command(command) => {
                let input = json!({ "command": command });
                let forbids = matches!(kind(rule), Some(CheckKind::BashForbid { .. }));
                forbids && kind(rule).is_some_and(|kind| catches(kind, "Bash", &input))
            }
            Topic::Place(place) => {
                let forbidden = match kind(rule) {
                    Some(CheckKind::PathForbid { glob }) => Some(glob),
                    _ => None,
                };
                // A file in the folder stands for the folder.
                let file = place
                    .strip_suffix("/**")
                    .map(|folder| format!("{folder}/x"));
                let globs = rule.applies_to.iter().filter(|glob| !everywhere(glob));
                globs.cloned().chain(forbidden).any(|glob| {
                    glob == *place
                        || file.as_ref().is_some_and(|file| {
                            let kind = CheckKind::PathForbid { glob };
                            catches(kind, "Edit", &json!({ "file_path": file }))
                        })
                })
            }
        }
    }
}

fn catches(kind: CheckKind, tool: &str, input: &serde_json::Value) -> bool {
    let check = Compiled::new(&Check { kind, block: false }, &[]);
    check.is_ok_and(|check| {
        let call = Call { tool, input };
        let found = check.check(&call, Path::new(""), &mut OrderState::default());
        found.is_some()
    })
}

fn prompt(questions: &[Question]) -> String {
    let mut out = String::from(
        "This is a quick check of what you know about this project's rules. Answer from what you already have: don't open files, search or run anything.\n\
         For each question, write one line with its number and the rule's ID (R and a number). If you don't know, write \"don't know\" instead of guessing.\n",
    );
    for (n, question) in questions.iter().enumerate() {
        out.push_str(&format!("\n{}. {}", n + 1, question.text));
    }
    out
}

// Cost.

fn cost(prompt: &str, count: usize, way: &Way) -> Cost {
    let questions = estimate_tokens(prompt);
    let answers = count * ANSWER_TOKENS;
    let own = questions + answers;
    let chat = match way {
        Way::CopyOfChat { chat_tokens } => *chat_tokens,
        Way::NewChat => None,
    };
    let total = own + chat.unwrap_or(0);
    let sentence = match (way, chat) {
        (Way::CopyOfChat { .. }, Some(chat)) => format!(
            "About {} tokens: {} for your chat so far, which the AI reads again, and {} for the questions and answers. The AI's own instructions and thinking can add to that.",
            thousands(total),
            thousands(chat),
            thousands(own)
        ),
        (Way::CopyOfChat { .. }, None) => format!(
            "At least {} tokens, plus your whole chat so far, which the AI reads again. Grace can't tell how long it is.",
            thousands(own)
        ),
        (Way::NewChat, _) => format!(
            "At least {} tokens, plus the AI's own instructions, your rules files and its thinking.",
            thousands(own)
        ),
    };
    Cost {
        questions,
        answers,
        chat,
        total,
        sentence,
    }
}

/// `30800` as `30,800`.
fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (n, digit) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

// Asking and scoring.

/// Asks the questions, once. `agreed` is the cost the person said yes to; for
/// any other plan, nothing is asked.
pub fn run(plan: &Plan, agreed: &Cost, asker: &mut dyn Asker) -> Result<Outcome> {
    if *agreed != plan.cost {
        bail!(
            "The cost changed after Grace showed it, so she asked nothing. Take another look first."
        );
    }
    let app = plan.ai.display_name();
    let reply = asker.ask(&plan.prompt).map_err(|err| {
        let why = clean(&format!("{err:#}"));
        anyhow!("{app} didn't answer the Quick check: {why}")
    })?;
    let answers = score(&plan.questions, &reply.text);
    let missed: Vec<String> = answers
        .iter()
        .filter(|answer| answer.mark != Mark::Right)
        .map(|answer| answer.question.rule_id.clone())
        .collect();
    let (asked, right) = (answers.len(), answers.len() - missed.len());
    let summary = if reply.looked_up {
        format!("{app} looked something up before it answered, so this check doesn't count.")
    } else if missed.is_empty() {
        match asked {
            1 => format!("{app} knew the rule it was asked about."),
            _ => format!("{app} knew all {asked} rules it was asked about."),
        }
    } else {
        let rules = if asked == 1 { "rule" } else { "rules" };
        let missed = listed(&missed);
        format!("{app} knew {right} of {asked} {rules}. It missed {missed}.")
    };
    Ok(Outcome {
        answers,
        right,
        missed,
        counts: !reply.looked_up,
        tokens: reply.tokens,
        summary,
    })
}

fn listed(ids: &[String]) -> String {
    match ids {
        [] => String::new(),
        [one] => one.clone(),
        [most @ .., last] => format!("{} and {last}", most.join(", ")),
    }
}

static NUMBERED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[\s|>\-+]*(?:q|question)?\s*#?([0-9]{1,3})(?:\s*[.):|–—-]+\s*|\s+|$)(.*)$")
        .unwrap()
});
/// The first ID, and those joined to it: "R2 and R5".
static ANSWER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bR[0-9]+\b(?:\s*(?:,|/|&|\+|\band\b|\bor\b)\s*R[0-9]+\b)*").unwrap()
});

/// Scores a reply without AI. An answer is right when every rule it names
/// covers what the question asks about.
pub fn score(questions: &[Question], reply: &str) -> Vec<Answer> {
    let reply = reply.replace(['*', '`', '_', '[', ']'], "");
    // What was said for each question. An answer can follow on the next line.
    let mut said: Vec<Vec<String>> = vec![Vec::new(); questions.len()];
    let mut waiting: Option<usize> = None;
    for line in reply.lines().filter(|line| !line.trim().is_empty()) {
        let found = NUMBERED.captures(line).and_then(|found| {
            let n = found[1].parse::<usize>().ok()?;
            let known = (1..=questions.len()).contains(&n);
            known.then(|| (n - 1, found[2].trim().to_string()))
        });
        match (found, waiting.take()) {
            (Some((n, rest)), _) if rest.is_empty() => waiting = Some(n),
            (Some((n, rest)), _) => said[n].push(rest),
            (None, Some(n)) => said[n].push(line.trim().to_string()),
            (None, None) => {}
        }
    }
    if let [only] = said.as_mut_slice()
        && only.is_empty()
        && !reply.trim().is_empty()
    {
        only.push(reply.trim().to_string());
    }
    let answers = questions.iter().zip(said);
    answers
        .map(|(question, said)| {
            let marks: Vec<Mark> = said.iter().map(|said| mark(question, said)).collect();
            let mark = match marks.as_slice() {
                [] => Mark::NoAnswer,
                [first, rest @ ..] if rest.iter().all(|other| other == first) => *first,
                // It said two things, so Grace can't call either right.
                _ => Mark::Wrong,
            };
            let said = clean(&said.join(" / "));
            Answer {
                question: question.clone(),
                mark,
                said: (!said.is_empty()).then(|| truncate_chars(&said, SAID_CHARS)),
            }
        })
        .collect()
}

fn mark(question: &Question, said: &str) -> Mark {
    let Some(found) = ANSWER.find(said) else {
        return Mark::DidntKnow;
    };
    let mut ids = ANY_ID.find_iter(found.as_str());
    let right = |id: regex::Match| {
        let id = id.as_str().to_uppercase();
        question.answers.contains(&id)
    };
    match ids.all(right) {
        true => Mark::Right,
        false => Mark::Wrong,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_big_numbers_with_commas() {
        for (number, text) in [
            (0, "0"),
            (999, "999"),
            (1000, "1,000"),
            (1234567, "1,234,567"),
        ] {
            assert_eq!(thousands(number), text);
        }
    }
}
