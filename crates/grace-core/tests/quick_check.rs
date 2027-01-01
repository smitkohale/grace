//! The Quick check, with a stand-in for the AI. No test starts a real one.

use anyhow::{Result, bail};
use grace_core::ToolId;
use grace_core::checks::{Check, CheckKind};
use grace_core::keep::Rule;
use grace_core::quick_check::{self as quick, Asker, Mark, Plan, Reply, Way};

fn rule(id: &str, text: &str) -> Rule {
    Rule {
        id: id.into(),
        text: text.into(),
        pinned: false,
        applies_to: vec![],
        check: None,
    }
}

fn rules() -> Vec<Rule> {
    vec![
        rule("R1", "Use pnpm, never npm."),
        rule("R2", "Never edit files in migrations/."),
        rule("R3", "Never run `git push --force`."),
    ]
}

fn plan(rules: &[Rule]) -> Plan {
    quick::plan(ToolId::ClaudeCode, rules, &Way::NewChat, quick::QUESTIONS).unwrap()
}

/// Says what it's told to, and remembers what it was asked.
struct StandIn {
    says: Result<Reply, String>,
    asked: Vec<String>,
}

impl StandIn {
    fn new(text: &str) -> StandIn {
        StandIn {
            says: Ok(Reply {
                text: text.into(),
                looked_up: false,
                tokens: Some(1234),
            }),
            asked: vec![],
        }
    }
}

impl Asker for StandIn {
    fn ask(&mut self, prompt: &str) -> Result<Reply> {
        self.asked.push(prompt.into());
        match &self.says {
            Ok(reply) => Ok(reply.clone()),
            Err(why) => bail!("{why}"),
        }
    }
}

fn marks(plan: &Plan, text: &str) -> Vec<Mark> {
    let scored = quick::score(&plan.questions, text);
    scored.into_iter().map(|answer| answer.mark).collect()
}

#[test]
fn asks_about_folders_commands_and_words() {
    let plan = plan(&rules());
    let asked: Vec<_> = plan.questions.iter().map(|q| q.text.as_str()).collect();
    assert_eq!(
        asked,
        [
            "Which rule covers running `npm`?",
            "Which rule covers `migrations/`?",
            "Which rule covers running `git push --force`?",
        ]
    );
    assert_eq!(plan.questions[1].answers, ["R2"]);
    let plan = self::plan(&[rule("R4", "Explain new ideas in plain words.")]);
    assert_eq!(
        plan.questions[0].text,
        "Which rule says “Explain new ideas in plain words.”?"
    );
}

#[test]
fn asks_about_the_files_a_rule_covers() {
    let mut one = rule("R7", "Follow the style guide.");
    one.applies_to = vec!["web/**".into()];
    assert_eq!(
        plan(&[one.clone()]).questions[0].text,
        "Which rule covers `web/`?"
    );
    one.applies_to = vec!["**".into()];
    assert!(plan(&[one]).questions[0].text.contains("says"));
}

#[test]
fn a_pattern_nobody_would_read_is_asked_by_its_words() {
    let mut one = rule("R1", "No forced pushes.");
    let kind = CheckKind::BashForbid {
        pattern: r"push\s+(-f|--force)".into(),
    };
    one.check = Some(Check { kind, block: false });
    assert!(plan(&[one]).questions[0].text.contains("says"));
}

#[test]
fn every_rule_that_fits_counts_as_right() {
    let plan = plan(&[
        rule("R2", "Never edit files in migrations/."),
        rule("R5", "Ask before adding to migrations/."),
    ]);
    assert_eq!(plan.questions[0].answers, ["R2", "R5"]);
    assert_eq!(marks(&plan, "1. R5\n2. R5"), [Mark::Right, Mark::Right]);
    assert_eq!(marks(&plan, "1. R2 and R5\n2. R5")[0], Mark::Right);
}

#[test]
fn questions_never_give_the_answer_away() {
    let plan = plan(&[rule("R8", "Keep to R8 and R9 always.")]);
    assert!(!plan.prompt.contains("R8"), "{}", plan.prompt);
    let plan = self::plan(&[rule("R8", "Never edit files in docs/R8/.")]);
    assert!(!plan.prompt.contains("R8"), "{}", plan.prompt);
}

#[test]
fn pinned_rules_come_first_and_the_number_is_capped() {
    let mut many: Vec<Rule> = (1..=9)
        .map(|n| rule(&format!("R{n}"), &format!("Made-up rule number {n}.")))
        .collect();
    many[7].pinned = true;
    let plan = plan(&many);
    assert_eq!(plan.questions.len(), quick::QUESTIONS);
    assert_eq!(plan.questions[0].rule_id, "R8");
    assert_eq!(plan.questions[1].rule_id, "R1");
}

#[test]
fn no_rules_is_nothing_to_ask() {
    let err = quick::plan(ToolId::Codex, &[], &Way::NewChat, 5).unwrap_err();
    assert!(err.to_string().contains("no rules"), "{err}");
}

#[test]
fn scores_the_ways_ais_write_answers() {
    let plan = plan(&rules());
    use Mark::*;
    for text in [
        "1. R1\n2. R2\n3. R3",
        "1) r1\n2) r2\n3) r3",
        "Here you go:\n\n**1.** R1\n**2.** `R2`\n**3.** [R3]\n",
        "- 1: R1\n- 2: R2\n- 3: R3",
        "Q1: R1\nQ2: R2\nQ3: R3",
        "| # | Rule |\n|---|---|\n| 1 | R1 |\n| 2 | R2 |\n| 3 | R3 |",
        "3. R3\n2. R2\n1. R1",
        "1.\nR1\n2.\nR2\n3.\nR3",
        "1. Which rule covers running `npm`? R1 (not R2)\n2. R2, which guards migrations\n3. R3",
        "1. R1\r\n2. R2\r\n3. R3\r\n",
    ] {
        assert_eq!(marks(&plan, text), [Right, Right, Right], "{text}");
    }
    assert_eq!(
        marks(&plan, "1. R2\n2. don't know\n"),
        [Wrong, DidntKnow, NoAnswer]
    );
    assert_eq!(
        marks(&plan, "1. R1 or R2\n2. R2\n3. R33"),
        [Wrong, Right, Wrong]
    );
    assert_eq!(marks(&plan, "1. R1\n1. R2\n2. R2\n3. R3")[0], Wrong);
    assert_eq!(marks(&plan, ""), [NoAnswer, NoAnswer, NoAnswer]);
    assert_eq!(marks(&plan, "R1, R2, R3"), [NoAnswer, NoAnswer, NoAnswer]);
}

#[test]
fn one_question_needs_no_number() {
    let plan = plan(&[rule("R2", "Never edit files in migrations/.")]);
    assert_eq!(marks(&plan, "R2"), [Mark::Right]);
    assert_eq!(marks(&plan, "I don't know."), [Mark::DidntKnow]);
}

#[test]
fn shows_what_it_costs_first() {
    let ask = |way: Way| {
        quick::plan(ToolId::ClaudeCode, &rules(), &way, 5)
            .unwrap()
            .cost
    };
    let new = ask(Way::NewChat);
    assert!(new.questions > 50 && new.questions < 400, "{new:?}");
    assert_eq!(new.total, new.questions + new.answers);
    assert!(new.sentence.starts_with("At least"), "{}", new.sentence);

    let copy = ask(Way::CopyOfChat {
        chat_tokens: Some(30_800),
    });
    assert_eq!(copy.total, new.total + 30_800);
    assert!(copy.sentence.starts_with("About 3"), "{}", copy.sentence);
    assert!(copy.sentence.contains("30,800"), "{}", copy.sentence);

    let unknown = ask(Way::CopyOfChat { chat_tokens: None });
    assert!(
        unknown.sentence.contains("can't tell"),
        "{}",
        unknown.sentence
    );
}

#[test]
fn asks_only_after_a_yes_to_that_cost() {
    let plan = plan(&rules());
    let mut other = plan.cost.clone();
    other.total -= 1;
    let mut ai = StandIn::new("1. R1");
    assert!(quick::run(&plan, &other, &mut ai).is_err());
    assert!(ai.asked.is_empty());
}

#[test]
fn says_what_the_ai_still_knew() {
    let plan = plan(&rules());
    let mut ai = StandIn::new("1. R1\n2. R3\n3. don't know");
    let done = quick::run(&plan, &plan.cost, &mut ai).unwrap();
    assert_eq!(ai.asked, [plan.prompt.as_str()]);
    assert_eq!((done.right, done.answers.len()), (1, 3));
    assert_eq!(done.missed, ["R2", "R3"]);
    assert_eq!(done.tokens, Some(1234));
    assert!(done.counts);
    assert_eq!(
        done.summary,
        "Claude Code knew 1 of 3 rules. It missed R2 and R3."
    );
    let mut ai = StandIn::new("1. R1\n2. R2\n3. R3");
    let done = quick::run(&plan, &plan.cost, &mut ai).unwrap();
    assert_eq!(
        done.summary,
        "Claude Code knew all 3 rules it was asked about."
    );
}

#[test]
fn a_check_where_the_ai_looked_it_up_doesnt_count() {
    let plan = plan(&rules());
    let mut ai = StandIn::new("1. R1\n2. R2\n3. R3");
    ai.says.as_mut().unwrap().looked_up = true;
    let done = quick::run(&plan, &plan.cost, &mut ai).unwrap();
    assert!(!done.counts);
    assert!(done.summary.contains("doesn't count"), "{}", done.summary);
}

#[test]
fn a_failure_is_passed_on_without_secrets() {
    let secret = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
    let plan = plan(&rules());
    let mut ai = StandIn::new("");
    ai.says = Err(format!("login {secret} expired"));
    let err = quick::run(&plan, &plan.cost, &mut ai).unwrap_err();
    assert!(!format!("{err:#} {err:?}").contains(secret), "{err:#}");
    assert!(format!("{err:#}").contains("expired"), "{err:#}");

    let plan = self::plan(&[rule("R1", &format!("Log in with {secret}."))]);
    let mut ai = StandIn::new(&format!("1. R9 {secret}"));
    let done = quick::run(&plan, &plan.cost, &mut ai).unwrap();
    let all = serde_json::to_string(&(&plan, &done)).unwrap();
    assert!(!all.contains(secret), "{all}");
}
