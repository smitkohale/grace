//! What Grace does with what her Ollama proxy sees (spec §8.7): keeps each
//! chat as a session, says once a chat which rules the model doesn't get, and
//! asks the person before anything goes to a model on other computers.

use crate::config::{self, Config};
use crate::fingerprint::{fnv1a64, sha256};
use crate::ollama_proxy::{
    Fit, Leave, Message, RuleAtRisk, Seen, Sink, Size, Window, WindowSource,
};
use crate::saved_chats::{self, Chat, Role, Said};
use crate::store::Store;
use crate::{Redactor, ToolId, listed, one_line, pages, truncate_chars};
use anyhow::{Context, Result};
use rusqlite::params;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use toml_edit::DocumentMut;

/// How many of the latest chats a request can go on with.
const LATEST: u32 = 50;
/// How many prompts that stand alone share a session.
const SINGLES: usize = 200;
/// A held request asks a few times a second. After this long without asking,
/// the app has given up.
const STILL_WAITING: Duration = Duration::from_secs(2);
/// How often an app that keeps trying brings up the same model.
const ASK_AGAIN: Duration = Duration::from_secs(10 * 60);

// ----- settings -----

/// The proxy's part of config.toml.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub on: bool,
    /// The web pages that may use Ollama through Grace, such as
    /// `http://localhost:3000`.
    pub pages: Vec<String>,
    /// What the person said about each model that runs on other computers, by
    /// its name in small letters.
    pub cloud: BTreeMap<String, bool>,
}

impl Settings {
    pub(crate) fn read(doc: &DocumentMut) -> Settings {
        let mut settings = Settings::default();
        let Some(table) = doc
            .get("ollama_proxy")
            .and_then(|item| item.as_table_like())
        else {
            return settings;
        };
        settings.on = table.get("on").and_then(|item| item.as_bool()) == Some(true);
        if let Some(pages) = table.get("pages").and_then(|item| item.as_array()) {
            let pages = pages.iter().filter_map(|page| page.as_str());
            settings.pages = pages.map(String::from).collect();
        }
        if let Some(cloud) = table.get("cloud").and_then(|item| item.as_table_like()) {
            let answers = cloud.iter();
            let answers = answers.filter_map(|(model, item)| Some((key(model), item.as_bool()?)));
            settings.cloud = answers.collect();
        }
        settings
    }

    pub(crate) fn write(&self, doc: &mut DocumentMut) -> Result<()> {
        if *self == Settings::default() && !doc.contains_key("ollama_proxy") {
            return Ok(());
        }
        let table = doc
            .entry("ollama_proxy")
            .or_insert(toml_edit::table())
            .as_table_mut()
            .context("`ollama_proxy` in config.toml must be a table")?;
        config::set(table, "on", self.on);
        match self.pages.is_empty() {
            true => {
                table.remove("pages");
            }
            false => config::set(
                table,
                "pages",
                self.pages.iter().collect::<toml_edit::Array>(),
            ),
        }
        if self.cloud.is_empty() {
            table.remove("cloud");
            return Ok(());
        }
        let cloud = table
            .entry("cloud")
            .or_insert(toml_edit::table())
            .as_table_mut()
            .context("`ollama_proxy.cloud` in config.toml must be a table")?;
        cloud.retain(|model, _| self.cloud.contains_key(model));
        for (model, answer) in &self.cloud {
            config::set(cloud, model, *answer);
        }
        Ok(())
    }

    fn leave(&self, model: &str) -> Leave {
        match self.cloud.get(&key(model)) {
            Some(true) => Leave::Yes,
            Some(false) => Leave::No,
            None => Leave::Ask,
        }
    }
}

/// Ollama doesn't mind the case of a model's name.
fn key(model: &str) -> String {
    model.trim().to_lowercase()
}

/// Keeps what the person says about a model that runs on other computers.
/// `None` takes it back, and Grace asks again.
pub fn answer_about(grace_home: &Path, model: &str, answer: Option<bool>) -> Result<()> {
    let mut config = Config::load(grace_home)?;
    let cloud = &mut config.ollama_proxy.cloud;
    match answer {
        Some(answer) => cloud.insert(key(model), answer),
        None => cloud.remove(&key(model)),
    };
    config.save(grace_home)
}

// ----- keeping -----

/// One notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    /// Where Grace's window shows it.
    pub page: String,
    /// The model that waits for a yes, when that's what it's about.
    pub cloud_model: Option<String>,
}

/// Shows the person a notification.
pub type Tell = Arc<dyn Fn(Notice) + Send + Sync>;

struct Waiting {
    asked: Instant,
    told: Instant,
}

/// What the proxy hands everything it sees to.
pub struct Keeper {
    grace_home: PathBuf,
    tell: Tell,
    /// Two requests of one chat can come at once, and the second has to find
    /// the first.
    one_at_a_time: Mutex<()>,
    /// The cloud models that requests wait for.
    waiting: Mutex<BTreeMap<String, Waiting>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Keeper {
    pub fn new(grace_home: PathBuf, tell: Tell) -> Keeper {
        Keeper {
            grace_home,
            tell,
            one_at_a_time: Mutex::default(),
            waiting: Mutex::default(),
        }
    }

    /// The cloud models that a request is being held for right now.
    pub fn waiting(&self) -> Vec<String> {
        lock(&self.waiting)
            .iter()
            .filter(|(_, waiting)| waiting.asked.elapsed() < STILL_WAITING)
            .map(|(model, _)| model.clone())
            .collect()
    }

    /// The chat, and the rules cut in it that the person wasn't told about yet.
    fn keep(&self, seen: &Seen) -> Result<(i64, Vec<String>)> {
        let _turn = lock(&self.one_at_a_time);
        let mut store = Store::open(&self.grace_home.join("grace.db"))?;
        let chat = Going::with(&store, seen)?;
        let session_ref = chat.write(&mut store, &self.grace_home, seen)?;
        record(&store, session_ref, seen)?;
        Ok((session_ref, untold(&store, session_ref, seen)?))
    }
}

impl Sink for Keeper {
    fn request(&self, seen: Seen) {
        let (session_ref, cut) = match self.keep(&seen) {
            Ok(kept) => kept,
            Err(err) => return eprintln!("Grace couldn't keep a chat with Ollama: {err:#}"),
        };
        // Only what the person wasn't told yet in this chat.
        let mut new = seen;
        new.rules_at_risk.retain(|rule| cut.contains(&rule.id));
        if let Some(body) = new.warning() {
            let ids: Vec<&str> = cut.iter().map(String::as_str).collect();
            let verb = if ids.len() == 1 { "doesn't" } else { "don't" };
            let title = format!("{} {verb} reach {}", listed(&ids), new.model);
            (self.tell)(Notice {
                title,
                body,
                page: pages::session(session_ref),
                cloud_model: None,
            });
        }
    }

    fn may_leave(&self, model: &str) -> Leave {
        let config = Config::load(&self.grace_home);
        // Without her settings Grace doesn't know of a yes.
        let leave = config.map_or(Leave::Ask, |config| config.ollama_proxy.leave(model));
        let mut waiting = lock(&self.waiting);
        if leave != Leave::Ask {
            waiting.remove(&key(model));
            return leave;
        }
        let now = Instant::now();
        let known = waiting.get(&key(model)).map(|waiting| waiting.told);
        let told = known.filter(|told| told.elapsed() < ASK_AGAIN);
        let entry = Waiting {
            asked: now,
            told: told.unwrap_or(now),
        };
        waiting.insert(key(model), entry);
        drop(waiting);
        if told.is_none() {
            // The app chose the name, so it's shortened like any other words.
            let model = truncate_chars(&one_line(model), 60);
            (self.tell)(Notice {
                title: format!("An app wants to use {model}"),
                body: "It runs on Ollama's computers, so what you write would leave this computer. Open Grace to say yes or no.".into(),
                page: pages::CONNECTIONS.into(),
                cloud_model: Some(model),
            });
        }
        Leave::Ask
    }
}

/// The chat a request belongs to, with all its messages.
struct Going {
    /// The session it goes on with.
    known: Option<Known>,
    title: Option<String>,
    messages: Vec<Said>,
    fingerprints: Vec<String>,
}

struct Known {
    session_ref: i64,
    file: PathBuf,
    started_at: Option<String>,
    fingerprints: Vec<String>,
}

impl Going {
    fn with(store: &Store, seen: &Seen) -> Result<Going> {
        let (system, talk): (Vec<Said>, Vec<Said>) = seen
            .messages
            .iter()
            .map(said)
            .partition(|said| said.role == Role::System);
        // A program's prompt that stands alone, such as an editor's for each
        // few letters typed, would otherwise be a session of its own.
        let single = matches!(seen.path.as_str(), "/api/generate" | "/v1/completions")
            && matches!(talk.as_slice(), [only] if only.role == Role::User);
        let fingerprints: Vec<String> = match single {
            true => vec!["single".into(), seen.model.clone(), seen.at[..10].into()],
            false => talk.iter().map(fingerprint).collect(),
        };
        for known in latest(store)? {
            let stays = match single {
                true if known.fingerprints == fingerprints => None,
                true => continue,
                false => match goes_on(&known.fingerprints, &fingerprints) {
                    Some(stays) => Some(stays),
                    None => continue,
                },
            };
            if stays == Some(0) {
                // The request has the whole chat in it.
                return Ok(Going::new(Some(known), None, [system, talk], fingerprints));
            }
            let mut earlier = saved_chats::read(&known.file)?;
            earlier.retain(|said| said.role != Role::System);
            let Some(stays) = stays else {
                if earlier.len() >= SINGLES {
                    break;
                }
                earlier.extend(talk);
                let title = Some(single_title(seen));
                return Ok(Going::new(
                    Some(known),
                    title,
                    [system, earlier],
                    fingerprints,
                ));
            };
            earlier.truncate(stays);
            earlier.extend(talk);
            let mut all = known.fingerprints[..stays].to_vec();
            all.extend(fingerprints);
            return Ok(Going::new(Some(known), None, [system, earlier], all));
        }
        let title = single.then(|| single_title(seen));
        Ok(Going::new(None, title, [system, talk], fingerprints))
    }

    fn new(
        known: Option<Known>,
        title: Option<String>,
        messages: [Vec<Said>; 2],
        fingerprints: Vec<String>,
    ) -> Going {
        Going {
            known,
            title,
            messages: messages.concat(),
            fingerprints,
        }
    }

    fn write(&self, store: &mut Store, grace_home: &Path, seen: &Seen) -> Result<i64> {
        let name = new_name(&seen.at);
        let (file, started_at, mut models) = match &self.known {
            Some(known) => (
                known.file.clone(),
                known.started_at.clone(),
                models(store, known.session_ref)?,
            ),
            None => {
                let file = saved_chats::place(grace_home, &name);
                (file.context("a new chat has a good name")?, None, vec![])
            }
        };
        if !models.contains(&seen.model) {
            models.push(seen.model.clone());
        }
        // The first save names the session, and its file is its own.
        let session_id = file.file_stem().unwrap_or_default().to_string_lossy();
        let chat = Chat {
            tool: ToolId::Ollama,
            session_id: session_id.into_owned(),
            title: self.title.clone(),
            project_path: None,
            url: None,
            models,
            messages: &self.messages,
            fingerprints: &self.fingerprints,
            started_at: started_at.or_else(|| Some(seen.at.clone())),
            last_active_at: seen.at.clone(),
        };
        saved_chats::write(store, &file, &chat)
    }
}

fn single_title(seen: &Seen) -> String {
    format!("Single prompts to {}", seen.model)
}

/// The proxy redacts what it hands over. Once more costs little, and this is
/// what ends up on the disk.
fn said(message: &Message) -> Said {
    Said {
        role: match message.role.as_str() {
            "assistant" | "model" => Role::Assistant,
            "system" | "developer" => Role::System,
            "tool" | "function" => Role::Tool,
            _ => Role::User,
        },
        text: Redactor::default().redact(&message.text).into_owned(),
    }
}

fn fingerprint(said: &Said) -> String {
    fnv1a64(format!("{:?}\n{}", said.role, said.text).as_bytes())
}

/// Whether a request goes on with a chat, and then how many of the chat's
/// first messages it leaves out. It has the same messages and more, or says
/// the last one in other words. An app that makes room leaves out the oldest.
fn goes_on(known: &[String], new: &[String]) -> Option<usize> {
    let same = |known: &[String]| known.iter().zip(new).take_while(|(a, b)| a == b).count();
    (0..known.len()).find(|&left_out| {
        let known = &known[left_out..];
        let same = same(known);
        match left_out {
            0 => same == known.len() || (same >= 2 && same + 1 == known.len()),
            _ => same == known.len() && same >= 3,
        }
    })
}

/// A name for a new chat. Nobody has to keep it secret.
fn new_name(at: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.unwrap_or_default().as_nanos();
    let mut name = sha256(format!("{at} {now} {} {count}", std::process::id()).as_bytes());
    name.truncate(32);
    name
}

fn latest(store: &Store) -> Result<Vec<Known>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT s.id, s.source_file, s.started_at, c.messages
         FROM sessions s JOIN saved_chats c ON c.session_ref = s.id
         WHERE s.tool = 'ollama' ORDER BY s.last_active_at DESC, s.id DESC LIMIT ?1",
    )?;
    let rows = statement.query_map([LATEST], |row| {
        let fingerprints: String = row.get(3)?;
        Ok(Known {
            session_ref: row.get(0)?,
            file: PathBuf::from(row.get::<_, String>(1)?),
            started_at: row.get(2)?,
            fingerprints: serde_json::from_str(&fingerprints).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The models a chat was with, in the order they came.
fn models(store: &Store, session_ref: i64) -> Result<Vec<String>> {
    let mut statement = store.conn().prepare_cached(
        "SELECT model FROM proxy_requests WHERE session_ref = ?1 GROUP BY model ORDER BY MIN(id)",
    )?;
    let rows = statement.query_map([session_ref], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// ----- each request -----

/// One request to Ollama, and how much of it the model got.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request {
    pub at: String,
    pub path: String,
    pub model: String,
    pub size: Size,
    pub window: Option<Window>,
    pub largest: Option<usize>,
    pub fit: Fit,
    pub refuses: bool,
    pub rules_at_risk: Vec<RuleAtRisk>,
}

/// As the API has it: "too_long".
fn word(value: impl Serialize) -> Result<Option<String>> {
    Ok(serde_json::to_value(value)?.as_str().map(String::from))
}

fn record(store: &Store, session_ref: i64, seen: &Seen) -> Result<()> {
    store.conn().execute(
        "INSERT INTO proxy_requests (session_ref, at, path, model, size_low, size_high,
            window, window_source, largest, fit, refuses, rules_at_risk)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![
            session_ref,
            seen.at,
            seen.path,
            seen.model,
            seen.size.low as i64,
            seen.size.high as i64,
            seen.window.map(|window| window.tokens as i64),
            word(seen.window.map(|window| window.source))?,
            seen.largest.map(|tokens| tokens as i64),
            word(seen.fit)?,
            seen.refuses,
            serde_json::to_string(&seen.rules_at_risk)?,
        ],
    )?;
    Ok(())
}

/// The rules that are certain to be cut and that the person wasn't told about
/// in this chat. From here on they count as told.
fn untold(store: &Store, session_ref: i64, seen: &Seen) -> Result<Vec<String>> {
    let mut untold = Vec::new();
    for rule in seen.rules_at_risk.iter().filter(|rule| rule.certain) {
        let new = store.conn().execute(
            "INSERT OR IGNORE INTO proxy_told (session_ref, rule_id, told_at) VALUES (?1, ?2, ?3)",
            params![session_ref, rule.id, seen.at],
        )?;
        if new > 0 {
            untold.push(rule.id.clone());
        }
    }
    Ok(untold)
}

/// A session's requests, as they came. Empty for a session of another AI.
pub fn requests(store: &Store, session_ref: i64) -> Result<Vec<Request>> {
    fn read<T: DeserializeOwned>(word: String) -> Option<T> {
        serde_json::from_value(Value::String(word)).ok()
    }
    let mut statement = store.conn().prepare_cached(
        "SELECT at, path, model, size_low, size_high, window, window_source, largest, fit,
                refuses, rules_at_risk
         FROM proxy_requests WHERE session_ref = ?1 ORDER BY id",
    )?;
    let tokens = |number: i64| usize::try_from(number).unwrap_or(0);
    let rows = statement.query_map([session_ref], |row| {
        let window: Option<i64> = row.get(5)?;
        let source: Option<WindowSource> = row.get::<_, Option<String>>(6)?.and_then(read);
        let rules: String = row.get(10)?;
        Ok(Request {
            at: row.get(0)?,
            path: row.get(1)?,
            model: row.get(2)?,
            size: Size {
                low: tokens(row.get(3)?),
                high: tokens(row.get(4)?),
            },
            window: window.zip(source).map(|(number, source)| Window {
                tokens: tokens(number),
                source,
            }),
            largest: row.get::<_, Option<i64>>(7)?.map(tokens),
            fit: read(row.get(8)?).unwrap_or(Fit::Unknown),
            refuses: row.get(9)?,
            rules_at_risk: serde_json::from_str(&rules).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
