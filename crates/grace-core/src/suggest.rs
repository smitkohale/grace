//! Which AI suits a job (spec §8.6). Works without an AI (R10): it matches
//! the job's words with what each AI is good at. Every suggestion has two
//! parts that stay apart: the catalog's facts, and how the tool that runs the
//! AI did in the person's own projects.

use crate::ToolId;
use crate::catalog::{self, Entry, GoodAt};
use crate::computer::Computer;
use crate::store::Store;
use crate::timefmt::format_rfc3339_ms;
use anyhow::Result;
use rusqlite::params;
use serde::Serialize;
use std::collections::HashSet;

/// How many suggestions there are at most. More would be a list to study.
const MOST: usize = 5;
/// How far back "From your projects" looks.
pub const DAYS: i64 = 90;
/// Under this many sessions, there's not enough to say.
pub const ENOUGH: u64 = 5;
/// What counts as long, in tokens: more than most AIs can read at once.
const LONG: u64 = 400_000;

/// The beginnings of the words that ask for something, in the order in which
/// the reasons are shown.
const WORDS: &[(GoodAt, &[&str])] = &[
    (
        GoodAt::Coding,
        &[
            "code",
            "coding",
            "program",
            "bug",
            "debug",
            "refactor",
            "function",
            "script",
            "app",
            "apps",
            "website",
            "test",
            "tests",
            "api",
            "database",
            "sql",
            "rust",
            "python",
            "javascript",
            "typescript",
            "react",
            "css",
            "html",
            "deploy",
            "compil",
            "migrat",
            "frontend",
            "backend",
            "software",
            "build",
            "repo",
        ],
    ),
    (
        GoodAt::HardProblems,
        &[
            "hard",
            "hardest",
            "difficult",
            "complex",
            "complicated",
            "tricky",
            "math",
            "maths",
            "mathematic",
            "proof",
            "prove",
            "science",
            "scientific",
            "research",
            "architect",
            "algorithm",
            "reason",
            "analy",
            "design",
        ],
    ),
    (
        GoodAt::LongJobs,
        &[
            "agent",
            "autonomous",
            "overnight",
            "large",
            "whole",
            "entire",
            "big",
            "steps",
            "project",
            "hours",
            "migrat",
            "rewrite",
        ],
    ),
    (
        GoodAt::Writing,
        &[
            "write",
            "writing",
            "letter",
            "essay",
            "blog",
            "article",
            "story",
            "email",
            "emails",
            "report",
            "edit",
            "proofread",
            "translat",
            "copy",
            "text",
            "documentation",
            "docs",
            "newsletter",
            "post",
        ],
    ),
    (
        GoodAt::QuickJobs,
        &[
            "quick", "quickly", "fast", "small", "simple", "short", "sort", "classif", "label",
            "extract", "tag", "rename", "summar", "typo", "many", "bulk",
        ],
    ),
    (
        GoodAt::Images,
        &[
            "image",
            "picture",
            "photo",
            "screenshot",
            "diagram",
            "chart",
            "scan",
            "video",
            "drawing",
        ],
    ),
];
/// Words that end up in many jobs, so they count only as a whole.
const WHOLE: &[&str] = &[
    "app", "apps", "test", "tests", "api", "text", "tag", "post", "scan", "big", "copy", "sort",
    "docs", "edit", "code", "bug", "hard", "fast", "many", "repo", "css",
];
const LONG_TEXT: &[&str] = &["book", "pdf", "transcript", "pages", "contract", "long"];
const PRIVATE: &[&str] = &[
    "private",
    "privately",
    "secret",
    "confidential",
    "offline",
    "sensitive",
];

/// What the job asks for, as far as its words say.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Job {
    pub good_at: Vec<GoodAt>,
    /// It holds a lot of text to read.
    pub long_text: bool,
    /// It shouldn't leave this computer.
    pub private: bool,
}

impl Job {
    pub fn read(text: &str) -> Job {
        let text = text.to_lowercase();
        let words: Vec<&str> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        let has = |starts: &[&str]| {
            words.iter().any(|word| {
                starts.iter().any(|start| match WHOLE.contains(start) {
                    true => word == start,
                    false => word.starts_with(start),
                })
            })
        };
        let mut good_at: Vec<GoodAt> = WORDS
            .iter()
            .filter(|(_, starts)| has(starts))
            .map(|(good_at, _)| *good_at)
            .collect();
        // "Write a function" is about code.
        if good_at.contains(&GoodAt::Coding) {
            good_at.retain(|one| *one != GoodAt::Writing);
        }
        if good_at.is_empty() {
            good_at.push(GoodAt::Everyday);
        }
        Job {
            good_at,
            long_text: has(LONG_TEXT),
            private: has(PRIVATE),
        }
    }
}

/// So many out of a total.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Of {
    pub count: u64,
    pub total: u64,
}

/// How a tool did for this person in the last 90 days. M9's Scoreboard
/// replaces this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Record {
    pub tool: ToolId,
    pub name: &'static str,
    pub sessions: u64,
    /// Whether there are enough sessions to say anything.
    pub enough: bool,
    /// Rules that arrived, out of those checked.
    pub arrived: Of,
    /// Sessions with a broken rule, out of all sessions.
    pub broke: Of,
    /// Hand-offs that lost a rule, out of those that were looked at.
    pub lost: Of,
}

pub fn record(store: &Store, tool: ToolId, now_ms: i64) -> Result<Record> {
    let since = format_rfc3339_ms(now_ms - DAYS * 86_400_000);
    let of = |sql: &str| -> Result<Of> {
        Ok(store
            .conn()
            .query_row(sql, params![tool.as_str(), since], |row| {
                Ok(Of {
                    count: row.get::<_, i64>(0)? as u64,
                    total: row.get::<_, i64>(1)? as u64,
                })
            })?)
    };
    // A rule with no record of whether it arrived says nothing either way.
    let arrived = of("SELECT COALESCE(SUM(d.status = 'reached'), 0), COUNT(*)
         FROM rule_deliveries d JOIN latest_sessions s ON s.id = d.session_ref
         WHERE s.tool = ?1 AND s.last_active_at >= ?2 AND d.status != 'not_on_record'")?;
    let broke = of("SELECT COALESCE(SUM(EXISTS (
             SELECT 1 FROM incidents i WHERE i.session_id = s.session_id AND i.tool = s.tool)), 0),
           COUNT(*)
         FROM latest_sessions s WHERE s.tool = ?1 AND s.last_active_at >= ?2 AND s.turns > 0")?;
    let lost = of("SELECT COALESCE(SUM(lost != '[]'), 0), COUNT(*)
         FROM handoffs WHERE to_tool = ?1 AND created_at >= ?2 AND checked_size IS NOT NULL")?;
    Ok(Record {
        tool,
        name: tool.display_name(),
        sessions: broke.total,
        enough: broke.total >= ENOUGH,
        arrived,
        broke,
        lost,
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestion {
    /// The facts, from the catalog.
    pub facts: &'static Entry,
    /// They were read more than 60 days ago.
    pub old: bool,
    /// What it takes to run it here, and whether that's Grace's estimate.
    pub needs_gb: Option<f64>,
    pub estimated: bool,
    /// What the job asks for that it's good at.
    pub matches: Vec<GoodAt>,
    pub reads_long_text: bool,
    /// How it did in the person's own projects. `None` when no tool that
    /// Grace reads runs it.
    pub yours: Option<Record>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Suggestions {
    pub job: Job,
    pub computer: Computer,
    /// The best match first. Among equals, one that the person's own tools
    /// run, and then the cheaper one.
    pub picks: Vec<Suggestion>,
    /// How many that run on your own computer are too big for this one.
    pub too_big: usize,
}

pub struct Wanted<'a> {
    pub job: &'a str,
    pub free: bool,
    pub local: bool,
}

pub fn suggest(
    store: &Store,
    wanted: &Wanted,
    computer: &Computer,
    now_ms: i64,
) -> Result<Suggestions> {
    let job = Job::read(wanted.job);
    let local = wanted.local || job.private;
    let mut too_big = 0;
    let mut ranked: Vec<(usize, bool, f64, &'static Entry)> = Vec::new();
    let tools: HashSet<ToolId> = catalog::entries()
        .iter()
        .filter_map(|entry| entry.tool)
        .collect();
    let records = tools.into_iter().map(|tool| record(store, tool, now_ms));
    let records = records.collect::<Result<Vec<Record>>>()?;
    let yours = |entry: &Entry| {
        records
            .iter()
            .find(|record| Some(record.tool) == entry.tool)
    };
    for entry in catalog::entries() {
        if (wanted.free && entry.free.is_none()) || (local && entry.ollama.is_none()) {
            continue;
        }
        if entry.needs_gb().is_some_and(|needs| !computer.fits(needs)) {
            too_big += 1;
            continue;
        }
        let matched = matches(&job, entry).len() + usize::from(reads_long(&job, entry));
        // An answer is about a quarter as long as what was read for it.
        let price = entry.input.unwrap_or(0.0) + entry.output.unwrap_or(0.0) / 4.0;
        let in_use = yours(entry).is_some_and(|yours| yours.sessions > 0);
        ranked.push((matched, in_use, price, entry));
    }
    // Something that suits it, or else whatever is left of what was asked for.
    if ranked.iter().any(|(matched, ..)| *matched > 0) {
        ranked.retain(|(matched, ..)| *matched > 0);
    }
    ranked.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)).then(a.2.total_cmp(&b.2)));
    let picks = ranked.into_iter().take(MOST);
    let picks = picks.map(|(.., entry)| Suggestion {
        old: entry.old(now_ms),
        needs_gb: entry.needs_gb(),
        estimated: entry.estimated(),
        matches: matches(&job, entry),
        reads_long_text: reads_long(&job, entry),
        yours: yours(entry).cloned(),
        facts: entry,
    });
    Ok(Suggestions {
        picks: picks.collect(),
        job,
        computer: computer.clone(),
        too_big,
    })
}

fn matches(job: &Job, entry: &Entry) -> Vec<GoodAt> {
    let wanted = job.good_at.iter().copied();
    wanted.filter(|one| entry.good_at.contains(one)).collect()
}

/// On your own computer, a long text takes far more memory than the model.
fn reads_long(job: &Job, entry: &Entry) -> bool {
    job.long_text && entry.ollama.is_none() && entry.context >= LONG
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timefmt::parse_rfc3339_ms;

    fn now() -> i64 {
        parse_rfc3339_ms("2027-01-02T12:00:00Z").unwrap()
    }

    fn laptop() -> Computer {
        Computer {
            memory_gb: Some(7.7),
            ..Computer::default()
        }
    }

    fn asked(store: &Store, job: &str, free: bool, local: bool) -> Suggestions {
        suggest(store, &Wanted { job, free, local }, &laptop(), now()).unwrap()
    }

    fn ids(suggestions: &Suggestions) -> Vec<&str> {
        let picks = suggestions.picks.iter();
        picks.map(|pick| pick.facts.id.as_str()).collect()
    }

    #[test]
    fn reads_what_a_job_asks_for() {
        let good_at = |job: &str| Job::read(job).good_at;
        assert_eq!(good_at("Fix a bug in my shop's website"), [GoodAt::Coding]);
        assert_eq!(good_at("Write a letter to my landlord"), [GoodAt::Writing]);
        assert_eq!(good_at("write a function that adds tax"), [GoodAt::Coding]);
        assert_eq!(good_at("Plan a birthday"), [GoodAt::Everyday]);
        assert_eq!(good_at(""), [GoodAt::Everyday]);
        // "Apple", "contest" and "editor" aren't an app, a test and an edit.
        assert_eq!(good_at("An apple pie contest editor"), [GoodAt::Everyday]);
        assert!(Job::read("Summarise a 300-page PDF").long_text);
        assert!(Job::read("Sort my private notes").private);
    }

    #[test]
    fn puts_the_best_match_first_and_the_cheaper_one_among_equals() {
        let store = Store::open_in_memory().unwrap();
        let hard = asked(
            &store,
            "Refactor a complex app, step by step, with agents",
            false,
            false,
        );
        assert_eq!(ids(&hard)[0], "gemini-4-carbon", "{:?}", ids(&hard));
        assert_eq!(hard.picks[0].matches.len(), 3);
        assert!(hard.picks.len() <= 5);
        let small = asked(&store, "Fix a bug", false, false);
        let price = |at: usize| small.picks[at].facts.input.unwrap_or(0.0);
        assert!((1..small.picks.len()).all(|at| price(at - 1) <= price(at)));
        assert!(
            small
                .picks
                .iter()
                .all(|pick| pick.matches == [GoodAt::Coding])
        );
    }

    #[test]
    fn keeps_to_free_ones_and_to_ones_that_fit_here() {
        let store = Store::open_in_memory().unwrap();
        let free = asked(&store, "Fix a bug", true, false);
        assert!(!free.picks.is_empty());
        assert!(free.picks.iter().all(|pick| pick.facts.free.is_some()));
        let local = asked(&store, "Fix a bug", false, true);
        assert_eq!(ids(&local), ["granite4.2:3b"]);
        // Gemma 4 12B, gpt-oss 20B and Qwen 4 are too big for 8 GB.
        assert_eq!(local.too_big, 3);
        assert_eq!(
            asked(&store, "Sort my private notes", false, false)
                .picks
                .len(),
            1
        );
        // Nothing here is good at writing, so it's what runs here at all.
        assert_eq!(asked(&store, "Write a poem", false, true).picks.len(), 2);
        let unknown = Computer::default();
        let wanted = Wanted {
            job: "",
            free: false,
            local: true,
        };
        let none = suggest(&store, &wanted, &unknown, now()).unwrap();
        assert_eq!((none.picks.len(), none.too_big), (0, 5));
    }

    /// A session of `tool`, that day, with rules checked in it.
    fn session(store: &Store, tool: &str, id: i64, day: &str, statuses: &[&str]) {
        let at = format!("{day}T10:00:00Z");
        store
            .conn()
            .execute(
                "INSERT INTO sessions (id, tool, session_id, source_file, last_active_at, turns)
         VALUES (?1, ?2, 's' || ?1, 'f' || ?1, ?3, 2)",
                (id, tool, &at),
            )
            .unwrap();
        for (at, status) in statuses.iter().enumerate() {
            store.conn().execute(
            "INSERT INTO rule_deliveries (session_ref, boundary_idx, rule_id, status, line_no, checked_at)
             VALUES (?1, 0, 'R' || ?2, ?3, 1, '')",
            (id, at as i64, status),
        ).unwrap();
        }
    }

    #[test]
    fn shows_how_each_tool_did_with_totals() {
        let store = Store::open_in_memory().unwrap();
        for id in 1..=5 {
            session(
                &store,
                "claude_code",
                id,
                "2026-12-20",
                &["reached", "lost", "not_on_record"],
            );
        }
        session(&store, "claude_code", 6, "2026-09-01", &["lost"]); // Too long ago.
        session(&store, "codex", 7, "2026-12-20", &["reached"]);
        store.conn().execute_batch(
        "INSERT INTO incidents (project_path, session_ref, session_id, source_file, rule_id, rule_text, opened_at, tool)
         VALUES ('/p', 1, 's1', 'f1', 'R1', '', '', 'claude_code'), ('/p', 1, 's1', 'f1', 'R2', '', '', 'claude_code');
         INSERT INTO handoffs (mark, project_path, from_tool, from_session_id, to_tool, created_at, note, rules, decisions, checked_size, lost)
         VALUES ('a', '/p', 'codex', 's7', 'claude_code', '2026-12-21', '', '[]', '[]', 10, '[{}]'),
                ('b', '/p', 'codex', 's7', 'claude_code', '2026-12-21', '', '[]', '[]', 10, '[]'),
                ('c', '/p', 'codex', 's7', 'claude_code', '2026-12-21', '', '[]', '[]', NULL, '[]');",
    ).unwrap();
        let claude = record(&store, ToolId::ClaudeCode, now()).unwrap();
        assert!(claude.enough);
        assert_eq!(
            claude.arrived,
            Of {
                count: 5,
                total: 10
            }
        );
        assert_eq!(claude.broke, Of { count: 1, total: 5 });
        assert_eq!(claude.lost, Of { count: 1, total: 2 });
        let codex = record(&store, ToolId::Codex, now()).unwrap();
        assert_eq!((codex.sessions, codex.enough), (1, false));
        // The tools in use come before others that suit the job as well. How
        // they did changes nothing: these two broke and lost rules.
        let bug = asked(&store, "Fix a bug", false, false);
        assert_eq!(ids(&bug)[..2], ["gpt-6.2-sol", "claude-opus-5-6"]);
        assert_eq!(bug.picks[1].yours.as_ref(), Some(&claude));
        assert_eq!(bug.picks[2].yours, None);
        let hard = asked(&store, "Fix a complex bug", false, false);
        assert_eq!(ids(&hard)[0], "gemini-4-carbon");
    }
}
