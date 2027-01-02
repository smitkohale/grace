//! Find the moment (spec §8.9), connected: from a problem Grace found to the
//! turn where the AI was going to break the rule. The search is in [`bisect`].
//!
//! [`prepare`] says what a search would send, to whom and for how much, and
//! sends nothing. [`search`] sends, after a yes to exactly that: the token
//! stands for every request a search can choose from, where they go, and the
//! most it may cost. What an answer said isn't kept, only whether it broke the
//! rule.

use crate::bisect::{
    self, Cache, Estimate, Halted, Moment, Point, Points, Prices, Replayer, Reply, Request, Run,
    Settings, Subject,
};
use crate::config::Config;
use crate::fingerprint;
use crate::keep::Rule;
use crate::keys::{Key, Keys};
use crate::providers::{self, Kind, Provider, Trouble};
use crate::store::Store;
use crate::{Redactor, catalog, chat, incidents, timefmt};
use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// For another search than the one the person said yes to.
pub const CHANGED: &str = "Something changed after Grace showed what she'd send, so she sent nothing. Take another look first.";

/// What to look into. All of it can be left out.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Wanted {
    /// Which of the problem's breaks: the first one a check found, if nobody
    /// says.
    pub break_id: Option<i64>,
    /// The most it may cost, in millionths of a US dollar.
    pub cap: Option<u64>,
}

/// A request that a search can send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    /// From 1, in the chat's order, for [`Ready::shown`].
    pub number: usize,
    #[serde(flatten)]
    pub point: Point,
    /// About how long it is.
    pub bytes: u64,
    pub messages: usize,
}

impl std::ops::Deref for Step {
    type Target = Point;

    fn deref(&self) -> &Point {
        &self.point
    }
}

/// Where the requests go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct To {
    pub name: String,
    pub address: String,
}

/// A search that waits for a yes. Costs are in millionths of a US dollar.
#[derive(Serialize)]
pub struct Ready {
    pub incident_id: i64,
    pub break_id: i64,
    pub rule_id: String,
    /// How many requests it can choose from, and how many aren't whole on
    /// record.
    pub points: usize,
    pub missing: usize,
    /// The one it sends first, and the one just before the break. The longest
    /// is nearly always the last.
    pub first: Step,
    pub last: Step,
    /// The models that are asked: the same ones as in the chat.
    pub models: Vec<String>,
    /// `None` without an AI that can be asked.
    pub to: Option<To>,
    pub estimate: Estimate,
    pub cap: u64,
    /// How many parts of all it can send look like a secret, each counted
    /// once. They're sent as they are: the newest models refuse an edited chat.
    pub secrets: usize,
    /// What else to know before saying yes.
    pub notes: Vec<String>,
    /// What's missing before it can start, and how to get it.
    pub needs: Option<String>,
    /// Stands for exactly this search. Handing it to [`search`] is the yes.
    pub token: Option<String>,
    #[serde(skip)]
    plan: Plan,
}

struct Plan {
    session_ref: i64,
    project: PathBuf,
    rule: Rule,
    break_line: u64,
    points: Points,
    settings: Settings,
    provider: Option<Provider>,
}

/// One request as a person can read it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Shown {
    pub step: Step,
    pub to: String,
    /// The `anthropic-beta` header.
    pub betas: String,
    /// What's sent, spread over lines, with what looks like a secret hidden.
    /// What's hidden here is sent.
    pub body: String,
    pub hidden: usize,
}

// Before asking.

/// What looking for the moment of a problem would send and cost. Sends
/// nothing.
pub fn prepare(store: &Store, config: &Config, incident: i64, wanted: Wanted) -> Result<Ready> {
    let detail = incidents::detail(store, incident)?;
    let detail = detail.context("Grace has no such problem any more.")?;
    let session_ref = detail
        .session_ref
        .context("Grace doesn't have this chat any more, so there's nothing to replay.")?;
    let row = &detail.row;
    let one = match wanted.break_id {
        Some(id) => detail.breaks.iter().find(|one| one.id == id),
        None => {
            let by_check = detail.breaks.iter().find(|one| one.found_by == "check");
            by_check.or(detail.breaks.first())
        }
    };
    let one = one.context("This problem has no such break.")?;
    let rule = incidents::rule_with_check(store, row, one.ts.as_deref())?.ok_or_else(|| {
        anyhow!(
            "{} has no check, so Grace can't tell when a replay breaks it. Add one on the Rules tab.",
            row.rule_id
        )
    })?;
    let project = PathBuf::from(&row.project_path);
    let points = bisect::points(&Subject {
        store,
        session_ref,
        project: &project,
        rule: &rule,
        break_line: one.line_no,
    })?;
    let Some(first) = points.first() else {
        let gone = points.missing().last().map(|gone| gone.why.clone());
        let why = match gone {
            None => bisect::keeps_none(store, session_ref)?,
            gone => gone,
        };
        let why = why.map(|why| format!(" {why}")).unwrap_or_default();
        bail!("Grace can't replay this chat.{why}");
    };
    let models: Vec<String> = points.models().into_iter().map(String::from).collect();
    let prices: BTreeMap<String, Prices> = models
        .iter()
        .filter_map(|model| Some((model.clone(), catalog::prices(model)?)))
        .collect();
    let mut settings = Settings::new(prices, 0);
    let estimate = bisect::estimate(&points, &settings)?;
    settings.cap = match wanted.cap {
        Some(0) => bail!("The limit has to be more than nothing."),
        Some(cap) => cap,
        None => usual_cap(&estimate),
    };
    let mut notes = vec![
        "If your key is from another account than the one you had the chat with, some models answer without their earlier thinking. They can then act a little differently.".to_string(),
    ];
    if settings.cap < estimate.one_answer {
        notes.push(format!(
            "One answer can cost up to {}, so with a limit of {} Grace may stop before she finds it.",
            dollars(estimate.one_answer),
            dollars(settings.cap)
        ));
    }
    let redactor = Redactor::default();
    let mut secrets = 0;
    points.each_part(|mut part| secrets += hide(&mut part, "", &redactor))?;
    let provider = provider(config).cloned();
    let needs = provider.is_none().then(|| {
        "Grace asks the same model again, so she needs an API key from Anthropic. A Claude plan isn't one. Add it on Connections, under “Who writes my answers”. It works for this too.".to_string()
    });
    let to = provider.as_ref().map(|provider| To {
        name: provider.name(),
        address: providers::replay_address(provider),
    });
    let token = to.as_ref().map(|to| {
        let all = json!([
            "moment-1",
            one.id,
            session_ref,
            rule,
            points.fingerprint(),
            to,
            (settings.cap, settings.runs, settings.second_looks),
            (settings.max_output_tokens, &estimate),
        ]);
        fingerprint::sha256(all.to_string().as_bytes())
    });
    Ok(Ready {
        incident_id: incident,
        break_id: one.id,
        rule_id: rule.id.clone(),
        points: points.ready().len(),
        missing: points.missing().len(),
        first: step(&points, first),
        last: step(&points, points.ready().len() - 1),
        models,
        to,
        estimate,
        cap: settings.cap,
        secrets,
        notes,
        needs,
        token,
        plan: Plan {
            session_ref,
            project,
            rule,
            break_line: one.line_no,
            points,
            settings,
            provider,
        },
    })
}

/// Twice what's likely, with room for the dearest answer on top. The search
/// holds the limit against the most an answer can cost, so with less it would
/// often stop early. It's never more than all of it can cost.
fn usual_cap(estimate: &Estimate) -> u64 {
    let room = estimate.likely.saturating_mul(2);
    room.saturating_add(estimate.one_answer).min(estimate.most)
}

/// The AI that can be asked again: Anthropic, whichever one writes Grace's own
/// answers.
fn provider(config: &Config) -> Option<&Provider> {
    let fits = |provider: &&Provider| provider.kind == Kind::Anthropic;
    let all = || config.providers.values();
    config.provider().filter(fits).or_else(|| all().find(fits))
}

fn step(points: &Points, index: usize) -> Step {
    Step {
        number: index + 1,
        point: points.ready()[index].clone(),
        bytes: points.bytes(index),
        messages: points.message_count(index),
    }
}

/// Such as "$1.20", rounded up, so that it's never less than it is.
pub fn dollars(millionths: u64) -> String {
    let cents = millionths.div_ceil(10_000);
    format!("${}.{:02}", cents / 100, cents % 100)
}

impl Ready {
    /// One of the requests, in full. `number` is from 1.
    pub fn shown(&self, number: usize) -> Result<Shown> {
        let plan = &self.plan;
        let index = number.checked_sub(1).filter(|index| *index < self.points);
        let index = index.context("There's no such request.")?;
        let provider = plan.provider.as_ref();
        let provider = provider.with_context(|| self.needs.clone().unwrap_or_default())?;
        let request = plan.points.request(index)?;
        let replay = providers::replay(provider, &plan.settings.whole(request))?;
        let mut body: Value = serde_json::from_str(&replay.body)?;
        let hidden = hide(&mut body, "", &Redactor::default());
        Ok(Shown {
            step: step(&plan.points, index),
            to: replay.to,
            betas: replay.betas,
            body: serde_json::to_string_pretty(&body)?,
            hidden,
        })
    }
}

/// Hides what looks like a secret, and counts it. `name` is the field it's in,
/// which can tell a password. Signatures of thinking and pictures look like a
/// secret, but aren't.
fn hide(value: &mut Value, name: &str, redactor: &Redactor) -> usize {
    match value {
        Value::String(text) => {
            let (clean, hidden) = hide_text(text, redactor);
            let named = named_secret(name, text, redactor).filter(|_| hidden == 0);
            let hidden = hidden + usize::from(named.is_some());
            *text = named.unwrap_or(clean);
            hidden
        }
        Value::Number(number) => {
            let Some(named) = named_secret(name, &number.to_string(), redactor) else {
                return 0;
            };
            *value = named.into();
            1
        }
        Value::Array(items) => items
            .iter_mut()
            .map(|item| hide(item, name, redactor))
            .sum(),
        Value::Object(fields) => {
            let not_secret = match fields.get("type").and_then(Value::as_str) {
                Some("thinking") => "signature",
                Some("base64" | "redacted_thinking") => "data",
                _ => "",
            };
            let mut hidden = 0;
            let mut shown = serde_json::Map::new();
            for (name, mut field) in std::mem::take(fields) {
                if name != not_secret {
                    hidden += hide(&mut field, &name, redactor);
                }
                let (mut clean, in_name) = hide_text(&name, redactor);
                hidden += in_name;
                // Two names can look the same once they're hidden.
                while shown.contains_key(&clean) {
                    clean.push('_');
                }
                shown.insert(clean, field);
            }
            *fields = shown;
            hidden
        }
        _ => 0,
    }
}

fn hide_text(text: &str, redactor: &Redactor) -> (String, usize) {
    let clean = redactor.redact(text).into_owned();
    let marks = |text: &str| text.matches("[redacted:").count();
    let hidden = marks(&clean).saturating_sub(marks(text));
    (clean, hidden)
}

/// What to show in place of a value whose field's name says it's a secret, such
/// as `password`. The redactor judges the two together, as in `name=value`.
fn named_secret(name: &str, text: &str, redactor: &Redactor) -> Option<String> {
    if name.is_empty() || text.starts_with("[redacted:") {
        return None;
    }
    let first = text.split_whitespace().next()?;
    // What would end the value early there is part of it here.
    let first = first.replace(['"', '\'', ',', ';', '\\'], "x");
    let pair = redactor.redact(&format!("{name}={first}")).into_owned();
    let hidden = pair.strip_prefix(name)?.strip_prefix('=')?;
    hidden.starts_with("[redacted:").then(|| hidden.to_string())
}

// Asking.

/// How far a search is, and the way to stop it.
#[derive(Default)]
pub struct Watch {
    stop: AtomicBool,
    answers: AtomicU32,
    spent: AtomicU64,
    /// Called after every answer.
    tell: Option<Box<dyn Fn() + Send + Sync>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// How many answers came so far, and what they cost.
    pub answers: u32,
    pub spent: u64,
    pub stopping: bool,
}

impl Watch {
    /// One that calls `tell` after every answer.
    pub fn telling(tell: impl Fn() + Send + Sync + 'static) -> Watch {
        Watch {
            tell: Some(Box::new(tell)),
            ..Watch::default()
        }
    }

    fn count(&self, cost: u64) {
        self.answers.fetch_add(1, Ordering::Relaxed);
        self.spent.fetch_add(cost, Ordering::Relaxed);
        if let Some(tell) = &self.tell {
            tell();
        }
    }

    /// Ends the search at the next piece of an answer. Everything paid for is
    /// kept.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> Progress {
        Progress {
            answers: self.answers.load(Ordering::Relaxed),
            spent: self.spent.load(Ordering::Relaxed),
            stopping: self.stopped(),
        }
    }
}

/// Asks the recorded model through the person's own key.
struct Again<'a> {
    provider: &'a Provider,
    key: Option<Key>,
    settings: &'a Settings,
    watch: &'a Watch,
}

impl Replayer for Again<'_> {
    fn next_action(&mut self, request: &Request) -> Result<Reply> {
        let replay = providers::replay(self.provider, request)?;
        let stopped = || self.watch.stopped();
        let reply = providers::send_replay(&replay, self.key.as_ref(), &stopped);
        let model = request.params["model"].as_str().unwrap_or_default();
        let reply = reply.map_err(|trouble| match trouble {
            Trouble::Stopped => anyhow!(Halted),
            Trouble::TooLong => anyhow!("The request is longer than {model} takes."),
            other => anyhow!(other.sentence(&Provider {
                model: model.to_string(),
                ..self.provider.clone()
            })),
        })?;
        let cost = self.settings.cost(request, reply.usage);
        self.watch.count(cost);
        Ok(reply)
    }
}

/// The answers that were paid for, in the database.
struct Kept<'a>(&'a Store);

impl Cache for Kept<'_> {
    fn get(&self, key: &str) -> Vec<Run> {
        let sql = "SELECT runs FROM moment_runs WHERE key = ?1";
        let runs = self.0.conn().query_row(sql, [key], |row| row.get(0));
        let runs: String = runs.unwrap_or_default();
        serde_json::from_str(&runs).unwrap_or_default()
    }

    fn put(&mut self, key: &str, runs: &[Run]) {
        let kept = serde_json::to_string(runs).map(|runs| {
            self.0.conn().execute(
                "INSERT INTO moment_runs (key, runs, kept_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (key) DO UPDATE SET runs = ?2, kept_at = ?3",
                params![key, runs, timefmt::now_rfc3339()],
            )
        });
        // The search goes on. At worst the same is asked again another time.
        if let Ok(Err(err)) = kept {
            eprintln!("Couldn't keep an answer for Find the moment: {err}");
        }
    }
}

/// The problems a search is running for, by database and number.
static SEARCHING: Mutex<BTreeSet<(String, i64)>> = Mutex::new(BTreeSet::new());

struct Turn((String, i64));

impl Turn {
    /// `None` while another search runs for it, so pressing twice costs once.
    fn take(store: &Store, incident: i64) -> Option<Turn> {
        let database = store.conn().path().unwrap_or_default();
        let one = (database.to_string(), incident);
        let fresh = Turn::all().insert(one.clone());
        fresh.then(|| Turn(one))
    }

    fn all() -> MutexGuard<'static, BTreeSet<(String, i64)>> {
        SEARCHING.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        Turn::all().remove(&self.0);
    }
}

/// Looks for the moment, and keeps what it found. `agreed` is the token of the
/// search the person said yes to; for any other, nothing is sent.
pub fn search(
    store: &Store,
    keys: &dyn Keys,
    ready: &Ready,
    agreed: &str,
    watch: &Watch,
) -> Result<Moment> {
    let plan = &ready.plan;
    let (Some(token), Some(provider)) = (&ready.token, &plan.provider) else {
        bail!(ready.needs.clone().unwrap_or_default());
    };
    if agreed != token {
        bail!(CHANGED);
    }
    let key = chat::keys_for(keys, provider).map_err(|(why, _)| anyhow!(why))?;
    let Some(_turn) = Turn::take(store, ready.incident_id) else {
        bail!("Grace is already looking for this moment. Wait for that, or stop it.");
    };
    let subject = Subject {
        store,
        session_ref: plan.session_ref,
        project: &plan.project,
        rule: &plan.rule,
        break_line: plan.break_line,
    };
    let mut again = Again {
        provider,
        key,
        settings: &plan.settings,
        watch,
    };
    let (points, settings) = (&plan.points, &plan.settings);
    let found = bisect::find(&subject, points, settings, &mut again, &mut Kept(store))?;
    let saved = store.conn().execute(
        "INSERT INTO moments (incident_id, break_id, found_at, result) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (incident_id) DO UPDATE SET break_id = ?2, found_at = ?3, result = ?4",
        params![
            ready.incident_id,
            ready.break_id,
            timefmt::now_rfc3339(),
            serde_json::to_string(&found)?,
        ],
    );
    // It was paid for, so it's shown either way.
    if let Err(err) = saved {
        eprintln!("Couldn't keep what Find the moment found: {err}");
    }
    Ok(found)
}

/// What the last search for a problem found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Last {
    pub break_id: i64,
    pub found_at: String,
    /// A [`Moment`], as it was.
    pub result: Value,
}

pub fn last(store: &Store, incident: i64) -> Result<Option<Last>> {
    let sql = "SELECT break_id, found_at, result FROM moments WHERE incident_id = ?1";
    let row = store.conn().query_row(sql, [incident], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
    });
    let Some((break_id, found_at, result)) = row.optional()? else {
        return Ok(None);
    };
    Ok(Some(Last {
        break_id,
        found_at,
        result: serde_json::from_str(&result)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::{Redactor, Value, dollars, hide};
    use serde_json::json;

    #[test]
    fn money_is_never_rounded_down() {
        for (millionths, said) in [
            (0, "$0.00"),
            (1, "$0.01"),
            (10_000, "$0.01"),
            (1_200_001, "$1.21"),
            (12_000_000, "$12.00"),
        ] {
            assert_eq!(dollars(millionths), said);
        }
    }

    fn hidden(mut value: Value) -> (Value, usize) {
        let count = hide(&mut value, "", &Redactor::default());
        (value, count)
    }

    #[test]
    fn a_secret_is_hidden_wherever_it_is() {
        let key = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
        for input in [
            json!({ "data": key }),
            json!({ "signature": key }),
            json!({ key: "x" }),
            json!({ "password": "Hunter2Tulip99xQ" }),
            json!({ "password": "two, \"words\" here" }),
            json!({ "db_password": 12345678 }),
            json!({ "passwords": ["Hunter2Tulip99xQ"] }),
        ] {
            let call = json!({ "type": "tool_use", "input": input });
            let (shown, count) = hidden(call);
            let text = shown.to_string();
            assert_eq!(count, 1, "{text}");
            assert!(text.contains("[redacted:"), "{text}");
            for secret in [key, "Hunter2", "words\\", "1234"] {
                assert!(!text.contains(secret), "{text}");
            }
        }
    }

    #[test]
    fn what_only_looks_like_a_secret_stays() {
        let body = json!({
            "max_tokens": 32000,
            "messages": [{ "role": "user", "content": [
                { "type": "thinking", "thinking": "", "signature": "sk-ant-aaaaaaaaaaaaaaaaaaaaaaaaaaaa" },
                { "type": "image", "source": { "type": "base64", "data": "AKIAAAAAAAAAAAAAAAAA" } },
                { "type": "text", "text": "The password field is required" },
            ] }],
            "tools": [{ "input_schema": { "properties": { "password": { "type": "string" } } } }],
        });
        assert_eq!(hidden(body.clone()), (body, 0));
    }
}
