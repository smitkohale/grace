//! The Ollama proxy (spec §8.7). Apps talk to Grace's address instead of
//! Ollama's, and she passes everything on, unchanged and as it comes. Beside
//! that, she reads what each app asks a model, compares its size with the
//! model's real context window, and says when Ollama will cut rules, which it
//! does without telling anyone.
//!
//! Ollama's cloud models run on other computers. A request to one is held until
//! the person has said yes, and one that could go anywhere isn't sent at all.
//!
//! What Ollama cuts: in a chat that's too long, whole messages go first, the
//! oldest first, but never a system message or the last one. Only if those
//! alone are too long does it cut the prompt itself, from the front, and then it
//! keeps only half a window of it, which leaves room for the answer.

use crate::providers::ollama::is_cloud;
use crate::resume::estimate_tokens;
use crate::{Redactor, listed, panics, timefmt};
use anyhow::{Context, Result, bail};
use regex::Regex;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, LazyLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// The most tokens a picture is thought to take. Ollama itself counts 768.
const PICTURE_TOKENS: usize = 2_000;
/// The most tokens a chat template adds around one message.
const TEMPLATE_TOKENS: usize = 10;

/// A rule or decision as Grace writes it in AGENTS.md and in packs.
static MARKED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*(?:[-*+][ \t]+)?\[([RD][0-9]+)\][ \t]+(\S.*?)[ \t\r]*$").unwrap()
});

/// One message of a request, redacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Message {
    pub role: String,
    pub text: String,
}

/// How many tokens something takes. Each model counts in its own way, so
/// there's the fewest and the most it's likely to be.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Size {
    pub low: usize,
    pub high: usize,
}

/// What says how large the window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowSource {
    /// The app asked for it.
    Request,
    /// The model's own settings.
    Model,
    /// Ollama's settings.
    Server,
    /// What the model got when Ollama loaded it.
    Loaded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Window {
    pub tokens: usize,
    pub source: WindowSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    Fits,
    /// Too close to tell.
    MayNotFit,
    TooLong,
    /// Nothing says how large the window is.
    Unknown,
}

/// A rule or decision that Ollama cuts, redacted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleAtRisk {
    pub id: String,
    pub text: String,
    /// False when it's only cut if the prompt is as large as it may be.
    pub certain: bool,
}

/// What an app asked a model, and how much of it the model gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Seen {
    pub at: String,
    /// Such as `/api/chat`.
    pub path: String,
    pub model: String,
    /// What was sent, redacted. An app sends the whole chat each time.
    pub messages: Vec<Message>,
    pub size: Size,
    pub window: Option<Window>,
    /// The largest window the model was made for.
    pub largest: Option<usize>,
    pub fit: Fit,
    /// The app asked Ollama to refuse a prompt that's too long, not to cut it.
    pub refuses: bool,
    pub rules_at_risk: Vec<RuleAtRisk>,
}

impl Seen {
    /// What to tell the person, when Ollama is certain to cut rules.
    pub fn warning(&self) -> Option<String> {
        let window = self.window?.tokens;
        let cut = self.rules_at_risk.iter().filter(|rule| rule.certain);
        let cut: Vec<&str> = cut.map(|rule| rule.id.as_str()).collect();
        if cut.is_empty() {
            return None;
        }
        let too_long_for_any = self.largest.is_some_and(|most| self.size.low > most);
        Some(format!(
            "{} won't get {}. It holds {} tokens, and this chat has at least {}, so Ollama cuts the start. {}",
            self.model,
            listed(&cut),
            thousands(window),
            thousands(self.size.low),
            match too_long_for_any {
                true => "Start a new chat.",
                false => "Let the model read more at once: raise its “context length”.",
            }
        ))
    }
}

/// "4,096".
pub fn thousands(number: usize) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// What Ollama says about a model (`/api/show`).
#[derive(Debug, Default)]
struct ModelInfo {
    num_ctx: Option<usize>,
    serving: Option<usize>,
    largest: Option<usize>,
    /// Goes before each chat that has no system message of its own.
    system: String,
    /// Go before each chat.
    messages: Vec<Part>,
}

impl ModelInfo {
    fn read(show: &Value) -> ModelInfo {
        let parameters = show["parameters"].as_str().unwrap_or_default();
        let num_ctx = parameters.lines().find_map(|line| {
            let value = line.trim().strip_prefix("num_ctx")?;
            value.trim().parse().ok()
        });
        let largest = show["model_info"].as_object().and_then(|info| {
            let mut lengths = info.iter();
            lengths.find_map(|(key, value)| match key.ends_with(".context_length") {
                true => tokens(value),
                false => None,
            })
        });
        ModelInfo {
            num_ctx,
            serving: tokens(&show["serving_context_length"]),
            largest,
            system: show["system"].as_str().unwrap_or_default().into(),
            messages: parts(&show["messages"]),
        }
    }

    /// A window of this size, or the largest the model can have.
    fn window(&self, tokens: usize, source: WindowSource) -> Window {
        Window {
            tokens: self.largest.map_or(tokens, |largest| tokens.min(largest)),
            source,
        }
    }
}

/// A number of tokens. Ollama takes 0 for none.
fn tokens(value: &Value) -> Option<usize> {
    let number = value.as_u64().filter(|number| *number > 0)?;
    usize::try_from(number).ok()
}

/// One message as it was sent.
#[derive(Debug)]
struct Part {
    role: String,
    text: String,
    pictures: usize,
}

impl Part {
    fn new(role: &str, text: impl Into<String>) -> Part {
        Part {
            role: role.into(),
            text: text.into(),
            pictures: 0,
        }
    }

    fn size(&self) -> Size {
        let text = text_size(&self.text);
        Size {
            low: text.low,
            high: text.high + TEMPLATE_TOKENS + self.pictures * PICTURE_TOKENS,
        }
    }
}

/// A word is at least one token, and so are 3 characters of a script without
/// spaces between words.
fn text_size(text: &str) -> Size {
    let words = text.split_whitespace().count();
    let other = text.chars().filter(|c| !c.is_ascii()).count();
    Size {
        low: words.max(other / 3),
        high: estimate_tokens(text),
    }
}

/// What an app asks a model, from any of the addresses for that.
struct Prompt {
    path: String,
    model: String,
    parts: Vec<Part>,
    /// The tools the model can use, which Ollama puts into the prompt.
    tools: Size,
    num_ctx: Option<usize>,
    refuses: bool,
    /// The app wrote the whole prompt itself.
    raw: bool,
}

impl Prompt {
    /// Whether requests to this address ask a model something.
    fn is_one(path: &str) -> bool {
        matches!(
            path,
            "/api/chat"
                | "/api/generate"
                | "/v1/chat/completions"
                | "/v1/completions"
                | "/v1/responses"
                | "/v1/messages"
        )
    }

    fn read(path: &str, body: &Value) -> Option<Prompt> {
        if !Prompt::is_one(path) || !body.is_object() {
            return None;
        }
        let mut all = Vec::new();
        for system in ["system", "instructions"] {
            let text = content(&body[system]).text;
            if !text.is_empty() {
                all.push(Part::new("system", text));
            }
        }
        all.extend(parts(&body["messages"]));
        for key in ["prompt", "input"] {
            match &body[key] {
                Value::Array(items) if items.iter().any(Value::is_object) => {
                    all.extend(parts(&body[key]));
                }
                Value::Null => {}
                value => {
                    let mut part = Part::new("user", content(value).text);
                    part.pictures = body["images"].as_array().map_or(0, Vec::len);
                    all.push(part);
                }
            }
        }
        let mut tools = match &body["tools"] {
            Value::Array(tools) if !tools.is_empty() => text_size(&body["tools"].to_string()),
            _ => Size::default(),
        };
        // An earlier answer's tokens, which go in front.
        let earlier = body["context"].as_array().map_or(0, Vec::len);
        tools.low += earlier;
        tools.high += earlier;
        // Only Ollama's own addresses take options.
        let own = path.starts_with("/api/");
        Some(Prompt {
            path: path.into(),
            model: body["model"].as_str().unwrap_or_default().into(),
            parts: all,
            tools,
            num_ctx: tokens(&body["options"]["num_ctx"]).filter(|_| own),
            refuses: own && body["truncate"] == false,
            raw: own && body["raw"] == true,
        })
    }

    /// The window this request gets, if that's known before Ollama answers.
    fn window(&self, model: &ModelInfo) -> Option<Window> {
        let known = [
            (self.num_ctx, WindowSource::Request),
            (model.num_ctx, WindowSource::Model),
            (model.serving, WindowSource::Server),
        ];
        known
            .into_iter()
            .find_map(|(tokens, source)| Some(model.window(tokens?, source)))
    }

    fn seen(self, model: &ModelInfo, window: Option<Window>, redactor: &Redactor) -> Seen {
        // What the model's own settings put in front.
        let system = Part::new("system", model.system.as_str());
        let has_system = self.parts.first().is_some_and(|part| part.role == "system");
        let mut all: Vec<&Part> = Vec::new();
        if !self.raw {
            if !has_system && !model.system.is_empty() {
                all.push(&system);
            }
            all.extend(&model.messages);
        }
        all.extend(&self.parts);

        let sizes: Vec<Size> = all.iter().map(|part| part.size()).collect();
        let size = Size {
            low: self.tools.low + sizes.iter().map(|size| size.low).sum::<usize>(),
            high: self.tools.high + sizes.iter().map(|size| size.high).sum::<usize>(),
        };
        let fit = match window {
            None => Fit::Unknown,
            Some(window) if size.high <= window.tokens => Fit::Fits,
            Some(window) if size.low <= window.tokens => Fit::MayNotFit,
            Some(_) => Fit::TooLong,
        };
        let rules_at_risk = match window {
            Some(window) if !self.refuses => {
                let mut rules = at_risk(&all, &sizes, self.tools, window.tokens);
                for rule in &mut rules {
                    rule.text = redactor.redact(&rule.text).into_owned();
                }
                rules
            }
            _ => Vec::new(),
        };
        let messages = self.parts.iter().map(|part| Message {
            role: part.role.clone(),
            text: redactor.redact(&part.text).into_owned(),
        });
        Seen {
            at: timefmt::now_rfc3339(),
            messages: messages.collect(),
            path: self.path,
            model: redactor.redact(&self.model).into_owned(),
            size,
            window,
            largest: model.largest,
            fit,
            refuses: self.refuses,
            rules_at_risk,
        }
    }
}

/// What Ollama takes out of a prompt.
struct Cut {
    /// Dropped whole, unless they are system messages.
    dropped: Range<usize>,
    /// How many tokens go from the front of what stays.
    front: usize,
}

impl Cut {
    fn of(parts: &[&Part], sizes: &[usize], tools: usize, window: usize) -> Cut {
        let stays = |from: usize| -> usize {
            let kept = (0..parts.len()).filter(|&at| at >= from || parts[at].role == "system");
            tools + kept.map(|at| sizes[at]).sum::<usize>()
        };
        let last = parts.len().saturating_sub(1);
        let from = (0..last).find(|&from| stays(from) <= window);
        let from = from.unwrap_or(last);
        let stays = stays(from);
        // Ollama's `contextShiftPromptLimit`, as a real one showed: half the
        // window goes to the answer once the prompt itself is cut.
        let front = match stays > window {
            true => stays - window.div_ceil(2),
            false => 0,
        };
        Cut {
            dropped: 0..from,
            front,
        }
    }

    fn drops(&self, at: usize, part: &Part) -> bool {
        self.dropped.contains(&at) && part.role != "system"
    }
}

/// The rules in a prompt that the model doesn't get, if it has more tokens
/// than `window`. One that's in the prompt twice is only as much at risk as
/// its safest copy.
fn at_risk(parts: &[&Part], sizes: &[Size], tools: Size, window: usize) -> Vec<RuleAtRisk> {
    let low: Vec<usize> = sizes.iter().map(|size| size.low).collect();
    let high: Vec<usize> = sizes.iter().map(|size| size.high).collect();
    let fewest = Cut::of(parts, &low, tools.low, window);
    let most = Cut::of(parts, &high, tools.high, window);

    // How many copies there are, how many may go and how many surely do.
    let mut copies: BTreeMap<(usize, &str, &str), [usize; 3]> = BTreeMap::new();
    let mut order: Vec<(&str, &str)> = Vec::new();
    // Where a message starts: as late as it may be, and as early.
    let (mut late, mut early) = (tools.high, 0);
    for (at, part) in parts.iter().enumerate() {
        for found in MARKED.captures_iter(&part.text) {
            let (whole, id, text) = (found.get(0), found.get(1), found.get(2));
            let (Some(whole), Some(id), Some(text)) = (whole, id, text) else {
                continue;
            };
            let rule = (id.as_str(), text.as_str());
            let index = order.iter().position(|one| *one == rule);
            let index = index.unwrap_or_else(|| {
                order.push(rule);
                order.len() - 1
            });
            let before = text_size(&part.text[..whole.start()]);
            let surely = fewest.drops(at, part) || late + before.high < fewest.front;
            let maybe = surely || most.drops(at, part) || early + before.low < most.front;
            let counts = copies.entry((index, rule.0, rule.1)).or_default();
            counts[0] += 1;
            counts[1] += usize::from(maybe);
            counts[2] += usize::from(surely);
        }
        if !fewest.drops(at, part) {
            late += sizes[at].high;
        }
        if !most.drops(at, part) {
            early += sizes[at].low;
        }
    }
    copies
        .into_iter()
        .filter(|(_, [all, maybe, _])| all == maybe)
        .map(|((_, id, text), [all, _, surely])| RuleAtRisk {
            id: id.into(),
            text: text.into(),
            certain: all == surely,
        })
        .collect()
}

/// The messages in a list of them. What a tool was asked and said counts.
fn parts(messages: &Value) -> Vec<Part> {
    let Some(messages) = messages.as_array() else {
        return Vec::new();
    };
    let role = |message: &Value| match (message["role"].as_str(), message["type"].as_str()) {
        (Some(role), _) => role.to_string(),
        (None, Some(kind)) if kind.ends_with("_output") => "tool".into(),
        (None, Some(_)) => "assistant".into(),
        (None, None) => "user".into(),
    };
    messages
        .iter()
        .map(|message| {
            let content = content(message);
            Part {
                role: role(message),
                text: content.text,
                pictures: content.pictures,
            }
        })
        .collect()
}

#[derive(Default)]
struct Content {
    text: String,
    pictures: usize,
}

impl Content {
    fn add(&mut self, other: Content) {
        if !self.text.is_empty() && !other.text.is_empty() {
            self.text.push('\n');
        }
        self.text += &other.text;
        self.pictures += other.pictures;
    }
}

/// The words in a message or a piece of one, however the app wrote it.
fn content(value: &Value) -> Content {
    let mut all = Content::default();
    match value {
        Value::String(text) => all.text.clone_from(text),
        Value::Array(items) => items.iter().for_each(|item| all.add(content(item))),
        Value::Object(fields) => {
            let kind = value["type"].as_str().unwrap_or_default();
            if kind.contains("image") {
                all.pictures = 1;
                return all;
            }
            for key in ["thinking", "text", "content", "output"] {
                all.add(content(&value[key]));
            }
            all.pictures += value["images"].as_array().map_or(0, Vec::len);
            // What a tool is asked can have any shape.
            for key in ["tool_calls", "input", "arguments"] {
                match fields.get(key) {
                    None | Some(Value::Null) => {}
                    Some(Value::String(text)) => all.add(Content {
                        text: text.clone(),
                        pictures: 0,
                    }),
                    Some(asked) => all.add(Content {
                        text: asked.to_string(),
                        pictures: 0,
                    }),
                }
            }
        }
        _ => {}
    }
    all
}

// ----- the proxy itself -----

/// Where the proxy listens, and where Ollama does.
pub const LISTEN: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 11435);
pub const OLLAMA: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 11434);

/// The largest request and answer heads, as Go's own server has it for one.
const HEAD_BYTES: u64 = 64 * 1024;
/// The largest request to a model. Grace holds each one whole until she knows
/// where it goes.
const READ_BYTES: usize = 64 * 1024 * 1024;
/// The most of an answer about a model that Grace reads.
const SHOW_BYTES: u64 = 16 * 1024 * 1024;
/// How many connections there can be at once.
const CONNECTIONS: usize = 64;
/// How long an app may take to say something.
const APP_PAUSE: Duration = Duration::from_secs(60);
/// How long Ollama may take to say something about a model.
const SHOW_PAUSE: Duration = Duration::from_secs(15);
/// How often Grace looks whether the app is still there.
const LOOK_PAUSE: Duration = Duration::from_millis(250);

/// Requests that hold nothing for a model to read, so Ollama keeps them here
/// or only asks for a model by its name. `push` publishes a model, which is
/// what someone who asks for it wants. Everything else is checked first, so an
/// address that Grace doesn't know can't send a prompt elsewhere unseen.
const NOT_FOR_A_MODEL: [&str; 6] = [
    "/api/show",
    "/api/pull",
    "/api/push",
    "/api/create",
    "/api/copy",
    "/api/delete",
];

/// Headers about one connection, not about the request. Grace's connections
/// carry one request each.
const ABOUT_THE_CONNECTION: [&str; 6] = [
    "connection",
    "keep-alive",
    "proxy-connection",
    "upgrade",
    "http2-settings",
    "expect",
];

pub struct Options {
    pub listen: SocketAddr,
    pub ollama: SocketAddr,
    /// The web pages that may use it, such as `http://localhost:3000`. Apps
    /// and scripts aren't pages and need no permission.
    pub allowed_origins: Vec<String>,
    pub redactor: Redactor,
    /// How long a request to a cloud model waits for the person's answer.
    pub patience: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            listen: LISTEN,
            ollama: OLLAMA,
            allowed_origins: Vec::new(),
            redactor: Redactor::default(),
            patience: Duration::from_secs(120),
        }
    }
}

/// Who keeps what the proxy sees. It's called on a thread of its own, so it
/// can take its time, and for several requests at once.
pub trait Sink: Send + Sync + 'static {
    /// An app asked a model something.
    fn request(&self, seen: Seen);

    /// Whether requests to this model, which runs on other computers, may go
    /// there. While the answer is [`Leave::Ask`], the request is held and this
    /// is called again a few times a second.
    fn may_leave(&self, model: &str) -> Leave;
}

/// What the person says about a model that runs on other computers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Leave {
    Yes,
    No,
    /// They haven't said yet.
    Ask,
}

struct Shared {
    options: Options,
    sink: Arc<dyn Sink>,
    connections: AtomicUsize,
    stopping: AtomicBool,
}

/// A running proxy. It stops when this is dropped. What's being answered then
/// is still answered.
pub struct Proxy {
    addr: SocketAddr,
    shared: Arc<Shared>,
    listening: Option<JoinHandle<()>>,
}

impl Proxy {
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn stop(self) {}
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.shared.stopping.store(true, Ordering::SeqCst);
        // It only looks when someone connects.
        let woken = TcpStream::connect_timeout(&self.addr, Duration::from_secs(1)).is_ok();
        if let Some(listening) = self.listening.take()
            && woken
        {
            let _ = listening.join();
        }
    }
}

/// Starts the proxy. It only ever listens on this computer, and only talks to
/// an Ollama on this computer.
pub fn start(options: Options, sink: Arc<dyn Sink>) -> Result<Proxy> {
    for addr in [options.listen, options.ollama] {
        if !addr.ip().is_loopback() {
            bail!(
                "{addr} isn't on this computer. Grace's Ollama proxy only works on this computer."
            );
        }
    }
    if options.listen == options.ollama {
        bail!(
            "Grace's Ollama proxy can't use Ollama's own address, {}.",
            options.ollama
        );
    }
    let listener = TcpListener::bind(options.listen).with_context(|| {
        format!(
            "Grace's Ollama proxy can't use {}. Another program may be using it.",
            options.listen
        )
    })?;
    let addr = listener.local_addr()?;
    let shared = Arc::new(Shared {
        options,
        sink,
        connections: AtomicUsize::new(0),
        stopping: AtomicBool::new(false),
    });
    let listening = {
        let shared = shared.clone();
        thread::Builder::new()
            .name("ollama-proxy".into())
            .spawn(move || listen(&listener, &shared))?
    };
    Ok(Proxy {
        addr,
        shared,
        listening: Some(listening),
    })
}

fn listen(listener: &TcpListener, shared: &Arc<Shared>) {
    loop {
        let accepted = listener.accept();
        if shared.stopping.load(Ordering::SeqCst) {
            return;
        }
        let Ok((mut app, _)) = accepted else {
            // Out of file handles, for one. Some come back.
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        let place = Place::take(shared);
        if place.0.connections.load(Ordering::SeqCst) > CONNECTIONS {
            let busy = refusal(503, "Too many requests at once. Try again in a moment.");
            let _ = busy.write(&mut app);
            continue;
        }
        let worker = thread::Builder::new().name("ollama-request".into());
        // Without a thread for it, the connection closes.
        let _ = worker.spawn(move || {
            let _ = serve(&app, &place.0);
        });
    }
}

/// One of the [`CONNECTIONS`], given back when it's dropped.
struct Place(Arc<Shared>);

impl Place {
    fn take(shared: &Arc<Shared>) -> Place {
        shared.connections.fetch_add(1, Ordering::SeqCst);
        Place(shared.clone())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        self.0.connections.fetch_sub(1, Ordering::SeqCst);
    }
}

/// An answer of Grace's own: a status and why, in plain words.
#[derive(Debug, Clone)]
struct Refusal(u16, Cow<'static, str>);

const fn refusal(status: u16, why: &'static str) -> Refusal {
    Refusal(status, Cow::Borrowed(why))
}

const UNREADABLE: Refusal = refusal(400, "Grace can't read this request.");
const TO_NO_MODEL: Refusal = refusal(
    400,
    "Grace can't tell which model this request is for, so she didn't send it.",
);
const TOO_LARGE: Refusal = refusal(
    413,
    "This request is too large for Grace to check, so she didn't send it.",
);
const NO_OLLAMA: Refusal = refusal(502, "Grace couldn't reach Ollama. Is Ollama running?");
const NO_ANSWER: Refusal = refusal(502, "Ollama stopped before it answered.");
const NOWHERE: Refusal = refusal(
    502,
    "Ollama didn't say where this model runs, so Grace didn't send the request.",
);

impl Refusal {
    fn write(&self, app: &mut TcpStream) -> io::Result<()> {
        let Refusal(status, why) = self;
        let name = match status {
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            413 => "Content Too Large",
            503 => "Service Unavailable",
            _ => "Bad Gateway",
        };
        // As Ollama words its own errors.
        let body = serde_json::json!({ "error": why }).to_string();
        let length = body.len();
        write!(
            app,
            "HTTP/1.1 {status} {name}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )
    }

    /// Sends it, then reads what the app is still sending: closing before that
    /// can take the answer away again.
    fn send(self, mut app: &TcpStream, from_app: &mut impl Read) -> io::Result<()> {
        self.write(&mut app.try_clone()?)?;
        app.flush()?;
        app.shutdown(Shutdown::Write)?;
        app.set_read_timeout(Some(Duration::from_secs(1)))?;
        io::copy(&mut from_app.take(64 * 1024 * 1024), &mut io::sink())?;
        Ok(())
    }
}

/// One connection: reads a request, passes it on, and passes the answer back.
fn serve(app: &TcpStream, shared: &Arc<Shared>) -> io::Result<()> {
    app.set_nodelay(true)?;
    app.set_read_timeout(Some(APP_PAUSE))?;
    app.set_write_timeout(None)?;
    let mut from_app = BufReader::new(app);
    let head = match Head::read(&mut from_app)? {
        Some(head) => head,
        None => return UNREADABLE.send(app, &mut from_app),
    };
    let (path, length) = match allowed(&head, &shared.options.allowed_origins) {
        Ok(allowed) => allowed,
        Err(refusal) => return refusal.send(app, &mut from_app),
    };
    let empty = matches!(length, Length::Bytes(0));
    // `sha256:…`, and nothing that Ollama could read as another address.
    let blob = path.strip_prefix("/api/blobs/").is_some_and(|name| {
        name.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b':')
    });
    let asked = match empty || blob || NOT_FOR_A_MODEL.contains(&path) {
        true => None,
        false => {
            go_on(&head, app)?;
            let asked = match Asked::read(&mut from_app, length)? {
                Ok(asked) => asked,
                Err(refusal) => return refusal.send(app, &mut from_app),
            };
            let about = match About::of(&asked.model, shared.options.ollama) {
                Ok(about) => about,
                Err(refusal) => return refusal.send(app, &mut from_app),
            };
            let leaves = match about.cloud {
                true => Some(asked.model.as_str()),
                false => asked.searches_the_web().then_some(WEB_SEARCH),
            };
            if let Some(name) = leaves
                && !hold(app, shared, name)?
            {
                let why = format!(
                    "{name} runs on Ollama's computers, not on this one. Say yes to it in Grace, then try again."
                );
                return Refusal(403, why.into()).send(app, &mut from_app);
            }
            Some((asked, about.info))
        }
    };

    let Ok(ollama) = TcpStream::connect(shared.options.ollama) else {
        return NO_OLLAMA.send(app, &mut from_app);
    };
    ollama.set_nodelay(true)?;
    // Ollama can have answered before it has the whole request, so what it
    // doesn't take any more is no reason to stop.
    let gone = (&mut &ollama).write_all(&head.passed_on()).is_err();
    // The check runs beside the answer, and is told when there is one.
    let (answers, has_answer) = mpsc::channel();
    match asked {
        Some((asked, info)) => {
            let _ = (&mut &ollama).write_all(&asked.raw);
            if let Some(prompt) = Prompt::read(path, &asked.body) {
                let shared = shared.clone();
                let checker = thread::Builder::new().name("ollama-check".into());
                let _ = checker.spawn(move || {
                    let _ = panics::caught(|| {
                        check(&shared, prompt, &info, &has_answer);
                        Ok(())
                    });
                });
            }
        }
        None => {
            go_on(&head, app)?;
            let mut body = Body {
                to: &ollama,
                gone,
                copy: None,
            };
            if !body.pass_on(&mut from_app, length)? {
                return UNREADABLE.send(app, &mut from_app);
            }
        }
    }

    let done = Arc::new(AtomicBool::new(false));
    hang_up_together(app, &ollama, &done)?;
    let passed = answer(&ollama, app, &answers);
    done.store(true, Ordering::SeqCst);
    match passed? {
        true => app.shutdown(Shutdown::Write),
        false => NO_ANSWER.write(&mut app.try_clone()?),
    }
}

/// Tells an app that asks first to send the rest of its request.
fn go_on(head: &Head, mut app: &TcpStream) -> io::Result<()> {
    match head.values("expect").next() {
        Some(_) => app.write_all(b"HTTP/1.1 100 Continue\r\n\r\n"),
        None => Ok(()),
    }
}

/// What an app asks a model, all of it, before any of it goes on.
struct Asked {
    /// As it came.
    raw: Vec<u8>,
    body: Value,
    model: String,
}

impl Asked {
    fn read(from: &mut impl BufRead, length: Length) -> io::Result<Result<Asked, Refusal>> {
        let mut body = Body {
            to: Held::default(),
            gone: false,
            copy: matches!(length, Length::Chunked).then(Vec::new),
        };
        if !body.pass_on(from, length)? {
            return Ok(Err(UNREADABLE));
        }
        if body.gone {
            return Ok(Err(TOO_LARGE));
        }
        let (raw, copy) = (body.to.0, body.copy);
        let text = copy.as_ref().unwrap_or(&raw);
        let Ok(models) = serde_json::from_slice::<Models>(text) else {
            return Ok(Err(TO_NO_MODEL));
        };
        let (Some(model), Ok(body)) = (models.one(), serde_json::from_slice(text)) else {
            return Ok(Err(TO_NO_MODEL));
        };
        Ok(Ok(Asked { raw, body, model }))
    }
}

/// What the person is asked about when a model on this computer may search the
/// web. No model has a space in its name.
const WEB_SEARCH: &str = "web search";

impl Asked {
    /// Whether the app lets Ollama itself search the web. Ollama does that on
    /// its own servers, also for a model on this computer, and what it looks
    /// for comes from the prompt.
    fn searches_the_web(&self) -> bool {
        let tools = self.body["tools"].as_array().into_iter().flatten();
        let mut kinds = tools.filter_map(|tool| tool["type"].as_str());
        kinds.any(|kind| kind.to_ascii_lowercase().starts_with("web_search"))
    }
}

/// A request while Grace holds it. It takes no more than she reads.
#[derive(Default)]
struct Held(Vec<u8>);

impl Write for Held {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len() + bytes.len() > READ_BYTES {
            self.0 = Vec::new();
            return Err(ErrorKind::OutOfMemory.into());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Every model a request names. Ollama takes the last one and doesn't mind
/// its case, so a request that names two is for neither.
struct Models(Vec<Option<String>>);

impl Models {
    fn one(self) -> Option<String> {
        let mut all = self.0.into_iter();
        let first = all.next()??;
        let same = all.all(|other| other.as_ref() == Some(&first));
        (same && !first.trim().is_empty()).then_some(first)
    }
}

impl<'de> Deserialize<'de> for Models {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Models, D::Error> {
        struct Fields;
        impl<'de> Visitor<'de> for Fields {
            type Value = Models;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a request")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Models, A::Error> {
                let mut models = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if key.eq_ignore_ascii_case("model") {
                        let value: Value = map.next_value()?;
                        models.push(value.as_str().map(String::from));
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(Models(models))
            }
        }
        from.deserialize_map(Fields)
    }
}

/// What Grace has to know about a model before she sends it anything.
struct About {
    info: ModelInfo,
    /// It runs on other computers.
    cloud: bool,
}

impl About {
    fn of(model: &str, ollama: SocketAddr) -> Result<About, Refusal> {
        let asked = serde_json::json!({ "model": model }).to_string();
        let show = tell(ollama, "POST", "/api/show", &asked);
        let name = model.trim().to_lowercase();
        // Its name says so, whether Ollama has it on its list or not.
        if is_cloud(&name, &Value::Null) && !matches!(show, Err(Silence::NoOllama)) {
            let info = show.map(|show| ModelInfo::read(&show)).unwrap_or_default();
            return Ok(About { info, cloud: true });
        }
        match show {
            Ok(show) if show.is_object() => Ok(About {
                info: ModelInfo::read(&show),
                cloud: is_cloud(&name, &show),
            }),
            Err(Silence::NoOllama) => Err(NO_OLLAMA),
            Err(Silence::Status(404)) => {
                let why = format!("Ollama has no model called {model}.");
                Err(Refusal(404, why.into()))
            }
            _ => Err(NOWHERE),
        }
    }
}

/// Holds a request until the person says where it may go. False when it may
/// not leave, or when nobody said in time. An error when the app has gone.
fn hold(app: &TcpStream, shared: &Shared, model: &str) -> io::Result<bool> {
    let until = Instant::now() + shared.options.patience;
    app.set_read_timeout(Some(LOOK_PAUSE))?;
    loop {
        let leave = panics::caught(|| Ok(shared.sink.may_leave(model)));
        match leave.unwrap_or(Leave::No) {
            Leave::Yes => return Ok(true),
            Leave::No => return Ok(false),
            Leave::Ask => {}
        }
        if Instant::now() >= until || shared.stopping.load(Ordering::SeqCst) {
            return Ok(false);
        }
        // Waits a moment, and sees when the app hangs up.
        match app.peek(&mut [0]) {
            Ok(0) => return Err(ErrorKind::ConnectionAborted.into()),
            Ok(_) => thread::sleep(LOOK_PAUSE),
            Err(err) if only_waiting(&err) => {}
            Err(err) => return Err(err),
        }
    }
}

/// Nothing came in the time there was. The connection is fine.
fn only_waiting(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

/// Passes Ollama's answer back as it comes. False when there wasn't one.
fn answer(ollama: &TcpStream, mut app: &TcpStream, answers: &Sender<()>) -> io::Result<bool> {
    let mut from_ollama = BufReader::new(ollama);
    let head = loop {
        let Ok(Some(head)) = Head::read(&mut from_ollama) else {
            return Ok(false);
        };
        // "100 Continue" and the like come before the answer.
        if !head
            .first
            .split(' ')
            .nth(1)
            .is_some_and(|code| code.starts_with('1'))
        {
            break head;
        }
    };
    let _ = answers.send(());
    app.write_all(&head.passed_on())?;
    loop {
        let piece = match from_ollama.fill_buf() {
            Ok(piece) => piece,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        };
        if piece.is_empty() {
            return Ok(true);
        }
        app.write_all(piece)?;
        let length = piece.len();
        from_ollama.consume(length);
    }
}

/// Hangs up on Ollama when the app hangs up, so that it stops working on an
/// answer nobody waits for.
fn hang_up_together(app: &TcpStream, ollama: &TcpStream, done: &Arc<AtomicBool>) -> io::Result<()> {
    let (mut app, ollama, done) = (app.try_clone()?, ollama.try_clone()?, done.clone());
    app.set_read_timeout(Some(LOOK_PAUSE))?;
    let looker = thread::Builder::new().name("ollama-app".into());
    looker.spawn(move || {
        let mut ignored = [0; 1024];
        while !done.load(Ordering::SeqCst) {
            match app.read(&mut ignored) {
                Ok(0) => break,
                Ok(_) => {}
                Err(err) if only_waiting(&err) => {}
                Err(_) => break,
            }
        }
        if !done.load(Ordering::SeqCst) {
            let _ = ollama.shutdown(Shutdown::Both);
        }
    })?;
    Ok(())
}

/// The first lines of a request or an answer.
struct Head {
    /// Without its line end.
    first: String,
    /// Each header's name in lower case, and its line as it came.
    headers: Vec<(String, Vec<u8>)>,
}

impl Head {
    /// `None` when it isn't one, or could be read in more than one way.
    fn read(from: &mut impl BufRead) -> io::Result<Option<Head>> {
        let mut from = from.take(HEAD_BYTES);
        let mut line = || -> io::Result<Option<Vec<u8>>> {
            let mut line = Vec::new();
            from.read_until(b'\n', &mut line)?;
            Ok(line.ends_with(b"\r\n").then_some(line))
        };
        let Some(first) = line()? else {
            return Ok(None);
        };
        let Ok(first) = String::from_utf8(first[..first.len() - 2].to_vec()) else {
            return Ok(None);
        };
        let mut headers = Vec::new();
        loop {
            let Some(line) = line()? else {
                return Ok(None);
            };
            if line == b"\r\n" {
                return Ok(Some(Head { first, headers }));
            }
            let plain = &line[..line.len() - 2];
            let name = plain.split(|byte| *byte == b':').next().unwrap_or_default();
            let is_name =
                |byte: &u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(byte);
            if name.is_empty()
                || name.len() == plain.len()
                || !name.iter().all(is_name)
                || plain.iter().any(|byte| matches!(byte, b'\r' | 0))
            {
                return Ok(None);
            }
            let name = String::from_utf8_lossy(name).to_ascii_lowercase();
            headers.push((name, line));
        }
    }

    /// Every value of a header, without the spaces around it.
    fn values(&self, name: &str) -> impl Iterator<Item = String> {
        let named = self.headers.iter().filter(move |(own, _)| own == name);
        named.map(|(own, line)| {
            let value = String::from_utf8_lossy(&line[own.len() + 1..]);
            value.trim().to_string()
        })
    }

    /// As it came, but for one request a connection.
    fn passed_on(&self) -> Vec<u8> {
        let mut head = format!("{}\r\n", self.first).into_bytes();
        for (name, line) in &self.headers {
            if !ABOUT_THE_CONNECTION.contains(&name.as_str()) {
                head.extend_from_slice(line);
            }
        }
        head.extend_from_slice(b"Connection: close\r\n\r\n");
        head
    }
}

/// How a request says where its body ends.
#[derive(Clone, Copy)]
enum Length {
    Bytes(u64),
    Chunked,
}

/// The path a request asks for and its body's length, if it may go through.
fn allowed<'a>(head: &'a Head, origins: &[String]) -> Result<(&'a str, Length), Refusal> {
    let words: Vec<&str> = head.first.split(' ').collect();
    let &[_, target, "HTTP/1.1" | "HTTP/1.0"] = words.as_slice() else {
        return Err(UNREADABLE);
    };
    // Not another server's address, as a request to a real proxy has.
    if !target.starts_with('/') {
        return Err(UNREADABLE);
    }
    let hosts: Vec<String> = head.values("host").collect();
    if !matches!(hosts.as_slice(), [host] if is_this_computer(host)) {
        return Err(refusal(
            403,
            "Grace only answers requests sent to 127.0.0.1.",
        ));
    }
    let pages: Vec<String> = head.values("origin").collect();
    // A browser leaves the page's address out of some requests, but says so.
    let from_a_page = head
        .values("sec-fetch-site")
        .any(|site| !matches!(site.as_str(), "none" | "same-origin"));
    if pages.iter().any(|page| !origins.contains(page)) || (pages.is_empty() && from_a_page) {
        return Err(refusal(403, "This page isn't allowed to use Ollama."));
    }
    let lengths: Vec<String> = head.values("content-length").collect();
    let codings: Vec<String> = head.values("transfer-encoding").collect();
    let length = match (lengths.as_slice(), codings.as_slice()) {
        ([], []) => Length::Bytes(0),
        ([], [coding]) if coding.eq_ignore_ascii_case("chunked") => Length::Chunked,
        ([length], []) if length.bytes().all(|byte| byte.is_ascii_digit()) => {
            Length::Bytes(length.parse().map_err(|_| UNREADABLE)?)
        }
        _ => return Err(UNREADABLE),
    };
    let path = target.split('?').next().unwrap_or_default();
    Ok((path, length))
}

/// Whether a `Host` header names this computer, with or without a port.
fn is_this_computer(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => host,
    };
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|own| name.eq_ignore_ascii_case(own))
}

/// A request's body on its way to Ollama, or to where Grace holds it.
struct Body<W> {
    to: W,
    /// It doesn't take any more.
    gone: bool,
    /// The same without the marks between chunks, when Grace wants that.
    copy: Option<Vec<u8>>,
}

impl<W: Write> Body<W> {
    /// Passes the whole body on. False when it isn't made as it should be.
    fn pass_on(&mut self, from: &mut impl BufRead, length: Length) -> io::Result<bool> {
        if let Length::Bytes(length) = length {
            self.bytes(from, length)?;
            return Ok(true);
        }
        loop {
            let Some(line) = self.line(from)? else {
                return Ok(false);
            };
            let size = line.split(';').next().unwrap_or_default().trim();
            let is_size = size.bytes().all(|byte| byte.is_ascii_hexdigit());
            let Some(size) = u64::from_str_radix(size, 16).ok().filter(|_| is_size) else {
                return Ok(false);
            };
            if size == 0 {
                break;
            }
            self.bytes(from, size)?;
            if self.line(from)?.as_deref() != Some("") {
                return Ok(false);
            }
        }
        // Headers can follow the last chunk, up to an empty line.
        for _ in 0..100 {
            match self.line(from)?.as_deref() {
                Some("") => return Ok(true),
                Some(_) => {}
                None => return Ok(false),
            }
        }
        Ok(false)
    }

    /// Passes a line on, and returns it without its end.
    fn line(&mut self, from: &mut impl BufRead) -> io::Result<Option<String>> {
        let mut line = Vec::new();
        from.take(8 * 1024).read_until(b'\n', &mut line)?;
        let Some(plain) = line.strip_suffix(b"\r\n") else {
            return Ok(None);
        };
        let plain = String::from_utf8_lossy(plain).into_owned();
        self.send(&line);
        Ok(Some(plain))
    }

    fn bytes(&mut self, from: &mut impl BufRead, mut left: u64) -> io::Result<()> {
        while left > 0 {
            let piece = match from.fill_buf() {
                Ok(piece) => piece,
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(err),
            };
            if piece.is_empty() {
                return Err(ErrorKind::UnexpectedEof.into());
            }
            let length = piece.len().min(usize::try_from(left).unwrap_or(usize::MAX));
            self.send(&piece[..length]);
            if let Some(copy) = self.copy.as_mut().filter(|_| !self.gone) {
                copy.extend_from_slice(&piece[..length]);
            }
            from.consume(length);
            left -= length as u64;
        }
        Ok(())
    }

    fn send(&mut self, bytes: &[u8]) {
        self.gone = self.gone || self.to.write_all(bytes).is_err();
    }
}

/// Hands over what an app asked, with what Ollama will cut. `has_answer` says
/// when Ollama started to answer, and ends without that when it didn't.
fn check(shared: &Shared, prompt: Prompt, model: &ModelInfo, has_answer: &Receiver<()>) {
    let ollama = shared.options.ollama;
    let window = prompt.window(model).or_else(|| {
        // The model is loaded once it answers. Before that, an older load
        // with another window can still be there.
        has_answer.recv().ok()?;
        let loaded = tell(ollama, "GET", "/api/ps", "").ok()?;
        let tokens = loaded_window(&loaded, &prompt.model)?;
        Some(model.window(tokens, WindowSource::Loaded))
    });
    let seen = prompt.seen(model, window, &shared.options.redactor);
    shared.sink.request(seen);
}

/// The window of a model that's loaded (`/api/ps`).
fn loaded_window(loaded: &Value, model: &str) -> Option<usize> {
    let full = |name: &str| match name.rsplit('/').next().unwrap_or_default().contains(':') {
        true => name.to_lowercase(),
        false => format!("{}:latest", name.to_lowercase()),
    };
    let model = full(model);
    let mut all = loaded["models"].as_array()?.iter();
    let one = all.find(|one| {
        let names = [&one["name"], &one["model"]];
        names
            .iter()
            .any(|name| name.as_str().map(full).as_ref() == Some(&model))
    })?;
    tokens(&one["context_length"])
}

/// Why Ollama said nothing about a model.
enum Silence {
    NoOllama,
    Status(u16),
    Unreadable,
}

impl From<io::Error> for Silence {
    fn from(_: io::Error) -> Silence {
        Silence::Unreadable
    }
}

/// What Ollama says about its models.
fn tell(ollama: SocketAddr, method: &str, path: &str, body: &str) -> Result<Value, Silence> {
    let stream = TcpStream::connect_timeout(&ollama, SHOW_PAUSE);
    let mut stream = stream.map_err(|_| Silence::NoOllama)?;
    stream.set_read_timeout(Some(SHOW_PAUSE))?;
    stream.set_write_timeout(Some(SHOW_PAUSE))?;
    let length = body.len();
    // Version 1.0, so that the answer isn't in chunks.
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: {ollama}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    )?;
    let mut from = BufReader::new(stream);
    let head = Head::read(&mut from)?.ok_or(Silence::Unreadable)?;
    match head.first.split(' ').nth(1).map(str::parse) {
        Some(Ok(200)) => {}
        Some(Ok(status)) => return Err(Silence::Status(status)),
        _ => return Err(Silence::Unreadable),
    }
    serde_json::from_reader(from.take(SHOW_BYTES)).map_err(|_| Silence::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const RULE: &str = "- [R1] Use pnpm, never npm.";

    /// This many words, which are at least as many tokens.
    fn words(count: usize) -> String {
        "moss ".repeat(count)
    }

    fn model() -> ModelInfo {
        ModelInfo::read(&json!({
            "parameters": "stop    \"<|end|>\"\nnum_ctx                        8192",
            "model_info": { "general.architecture": "llama", "llama.context_length": 131072 }
        }))
    }

    /// What Grace makes of a request when the model's window is `tokens`.
    fn seen(path: &str, body: Value, tokens: usize) -> Seen {
        let window = Window {
            tokens,
            source: WindowSource::Loaded,
        };
        let prompt = Prompt::read(path, &body).unwrap();
        prompt.seen(&ModelInfo::default(), Some(window), &Redactor::default())
    }

    fn chat(messages: Value, tokens: usize) -> Seen {
        seen(
            "/api/chat",
            json!({ "model": "m", "messages": messages }),
            tokens,
        )
    }

    /// The rules at risk, with a `?` when it isn't certain.
    fn at_risk(seen: &Seen) -> Vec<String> {
        let name = |rule: &RuleAtRisk| match rule.certain {
            true => rule.id.clone(),
            false => format!("{}?", rule.id),
        };
        seen.rules_at_risk.iter().map(name).collect()
    }

    #[test]
    fn a_short_prompt_fits() {
        let seen = chat(json!([{ "role": "user", "content": RULE }]), 4096);
        assert_eq!(seen.fit, Fit::Fits);
        assert_eq!(seen.warning(), None);
        assert!(seen.size.low > 0 && seen.size.low < seen.size.high);
    }

    #[test]
    fn a_long_chat_drops_old_messages_but_keeps_system_ones() {
        let long = words(1500);
        let first = format!("{RULE}\n{long}");
        let seen = chat(
            json!([
                { "role": "system", "content": "- [R2] Prices are in euros." },
                { "role": "user", "content": first },
                { "role": "assistant", "content": "Done." },
                { "role": "user", "content": words(3) },
            ]),
            1000,
        );
        assert_eq!(seen.fit, Fit::TooLong);
        assert_eq!(at_risk(&seen), ["R1"]);
        assert_eq!(
            seen.warning().unwrap(),
            "m won't get R1. It holds 1,000 tokens, and this chat has at least 1,516, so Ollama cuts the start. Let the model read more at once: raise its “context length”."
        );
    }

    #[test]
    fn a_last_message_too_long_cuts_the_system_rules_from_the_front() {
        let seen = chat(
            json!([
                { "role": "system", "content": RULE },
                { "role": "user", "content": words(3000) },
            ]),
            1000,
        );
        assert_eq!(at_risk(&seen), ["R1"]);
    }

    #[test]
    fn a_rule_near_the_end_survives_a_cut_at_the_front() {
        let text = format!("{}\n{RULE}", words(3000));
        let seen = chat(json!([{ "role": "user", "content": text }]), 1000);
        assert_eq!(seen.fit, Fit::TooLong);
        assert!(seen.rules_at_risk.iter().all(|rule| !rule.certain));
    }

    #[test]
    fn a_prompt_cut_at_the_front_keeps_only_half_the_window() {
        // A real Ollama keeps 1,026 tokens of a window of 2,048.
        let text = format!("{}\n{RULE}\n{}", words(200), words(900));
        let seen = chat(json!([{ "role": "user", "content": text }]), 1000);
        assert_eq!(seen.fit, Fit::TooLong);
        assert_eq!(at_risk(&seen), ["R1"]);
    }

    #[test]
    fn a_close_call_is_not_certain_and_does_not_warn() {
        // 1,000 words are 1,000 to 1,667 tokens.
        let text = format!("{RULE}\n{}", words(1000));
        let seen = chat(json!([{ "role": "user", "content": text }]), 1200);
        assert_eq!(seen.fit, Fit::MayNotFit);
        assert_eq!(at_risk(&seen), ["R1?"]);
        assert_eq!(seen.warning(), None);
    }

    #[test]
    fn a_rule_said_again_later_is_safe() {
        let seen = chat(
            json!([
                { "role": "user", "content": format!("{RULE}\n{}", words(3000)) },
                { "role": "user", "content": RULE },
            ]),
            1000,
        );
        assert_eq!(seen.fit, Fit::TooLong);
        assert_eq!(at_risk(&seen), [""; 0]);
        assert_eq!(seen.warning(), None);
    }

    #[test]
    fn a_request_that_forbids_cutting_is_refused_instead() {
        let body = json!({
            "model": "m", "truncate": false,
            "messages": [{ "role": "user", "content": format!("{RULE}\n{}", words(3000)) }]
        });
        let seen = seen("/api/chat", body, 1000);
        assert_eq!((seen.fit, seen.refuses), (Fit::TooLong, true));
        assert_eq!(at_risk(&seen), [""; 0]);
        assert_eq!(seen.warning(), None);
    }

    #[test]
    fn without_a_window_she_does_not_guess() {
        let body = json!({ "model": "m", "prompt": words(9000) });
        let prompt = Prompt::read("/api/generate", &body).unwrap();
        let seen = prompt.seen(&ModelInfo::default(), None, &Redactor::default());
        assert_eq!(seen.fit, Fit::Unknown);
        assert_eq!(seen.warning(), None);
    }

    #[test]
    fn the_window_is_the_requests_then_the_models() {
        let prompt = |path: &str, options: Value| {
            let body = json!({ "model": "m", "options": options, "messages": [], "prompt": "" });
            Prompt::read(path, &body).unwrap()
        };
        let asked = |path: &str, num_ctx: Value, model: &ModelInfo| {
            prompt(path, json!({ "num_ctx": num_ctx }))
                .window(model)
                .map(|window| (window.tokens, window.source))
        };
        let model = model();
        assert_eq!(
            asked("/api/chat", json!(2048), &model),
            Some((2048, WindowSource::Request))
        );
        // No more than the model was made for.
        assert_eq!(
            asked("/api/chat", json!(900_000), &model),
            Some((131_072, WindowSource::Request))
        );
        assert_eq!(
            asked("/api/chat", json!(null), &model),
            Some((8192, WindowSource::Model))
        );
        // The OpenAI way has no such option.
        assert_eq!(
            asked("/v1/chat/completions", json!(2048), &model),
            Some((8192, WindowSource::Model))
        );
        let server = ModelInfo::read(&json!({ "serving_context_length": 32768 }));
        assert_eq!(
            asked("/api/chat", json!(null), &server),
            Some((32768, WindowSource::Server))
        );
        assert_eq!(asked("/api/chat", json!(null), &ModelInfo::default()), None);
    }

    #[test]
    fn the_models_own_system_message_counts_unless_the_request_has_one() {
        let info = ModelInfo::read(&json!({ "system": format!("{RULE}\n{}", words(50)) }));
        let read = |messages: Value| {
            let body = json!({ "model": "m", "messages": messages });
            let window = Window {
                tokens: 1000,
                source: WindowSource::Loaded,
            };
            let prompt = Prompt::read("/api/chat", &body).unwrap();
            prompt.seen(&info, Some(window), &Redactor::default())
        };
        let seen = read(json!([{ "role": "user", "content": words(3000) }]));
        assert_eq!(at_risk(&seen), ["R1"]);
        assert_eq!(seen.messages.len(), 1, "only what was sent is kept");
        let own = read(json!([
            { "role": "system", "content": "Hi." },
            { "role": "user", "content": words(3000) },
        ]));
        assert_eq!(at_risk(&own), [""; 0]);
    }

    #[test]
    fn reads_every_way_to_ask() {
        let texts = |path: &str, body: Value| -> Vec<String> {
            let seen = seen(path, body, 4096);
            let one = |message: &Message| format!("{}: {}", message.role, message.text);
            seen.messages.iter().map(one).collect()
        };
        let parts = json!([{ "type": "text", "text": "a" }, { "type": "text", "text": "b" }]);
        assert_eq!(
            texts("/api/generate", json!({ "system": "s", "prompt": "p" })),
            ["system: s", "user: p"]
        );
        assert_eq!(
            texts("/v1/completions", json!({ "prompt": ["p", "q"] })),
            ["user: p\nq"]
        );
        assert_eq!(
            texts(
                "/v1/chat/completions",
                json!({ "messages": [{ "role": "user", "content": parts }] })
            ),
            ["user: a\nb"]
        );
        assert_eq!(
            texts(
                "/v1/messages",
                json!({ "system": parts, "messages": [{ "role": "user", "content": "p" }] })
            ),
            ["system: a\nb", "user: p"]
        );
        assert_eq!(
            texts(
                "/v1/responses",
                json!({ "instructions": "s", "input": [
                    { "role": "user", "content": [{ "type": "input_text", "text": "p" }] },
                    { "type": "function_call_output", "output": "o" },
                ] })
            ),
            ["system: s", "user: p", "tool: o"]
        );
        assert_eq!(texts("/v1/responses", json!({ "input": "p" })), ["user: p"]);
        assert!(Prompt::read("/api/tags", &json!({})).is_none());
        assert!(Prompt::read("/api/chat", &json!([1])).is_none());
    }

    #[test]
    fn tools_pictures_and_earlier_context_take_room_too() {
        let low = |body: Value| seen("/api/generate", body, 4096).size.low;
        let high = |body: Value| seen("/api/generate", body, 4096).size.high;
        let plain = json!({ "prompt": "p" });
        assert!(low(json!({ "prompt": "p", "context": vec![1; 500] })) >= 500);
        assert!(high(json!({ "prompt": "p", "images": ["aGk="] })) > high(plain.clone()) + 500);
        let tools = json!([{ "function": { "description": words(300) } }]);
        assert!(low(json!({ "prompt": "p", "tools": tools })) >= 300);
        assert!(low(plain) < 10);
    }

    #[test]
    fn what_is_handed_over_is_redacted() {
        let key = "sk-ant-api03-AbCdEf0123456789AbCdEf0123456789";
        let seen = chat(
            json!([
                { "role": "user", "content": format!("- [R1] Log in with {key}\n{}", words(3000)) },
                { "role": "assistant", "content": "", "tool_calls": [
                    { "function": { "name": "login", "arguments": { "password": "hunter2" } } }
                ] },
                { "role": "user", "content": "Mail sam@example.com" },
            ]),
            1000,
        );
        assert_eq!(at_risk(&seen), ["R1"]);
        let all = serde_json::to_string(&seen).unwrap() + &seen.warning().unwrap();
        for secret in ["sk-ant", "hunter2", "sam@example.com"] {
            assert!(!all.contains(secret), "{secret}");
        }
    }
}
