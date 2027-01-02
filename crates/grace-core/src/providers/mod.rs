//! The AIs that can write Grace's answers (spec §8.6): none unless the person
//! sets one up. This is the only code in Grace that calls out of the
//! computer, and it calls only the address of the provider in use (R7).
//!
//! A question is made into a [`Prepared`] request first, which holds the
//! exact text that will be sent. The preview shows that text, and [`send`]
//! sends it unchanged.

mod anthropic;
mod http;
pub(crate) mod ollama;
mod openai;

use crate::keys::Key;
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::SocketAddr;

/// How a provider is talked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Ollama,
    /// Any address that takes OpenAI's chat requests.
    OpenAi,
    Anthropic,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Ollama => "ollama",
            Kind::OpenAi => "open_ai",
            Kind::Anthropic => "anthropic",
        }
    }

    pub fn parse(text: &str) -> Option<Kind> {
        [Kind::Ollama, Kind::OpenAi, Kind::Anthropic]
            .into_iter()
            .find(|kind| kind.as_str() == text)
    }
}

/// A ready-made choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    pub address: &'static str,
    /// Where to get a key.
    pub key_page: &'static str,
    /// What it costs and what happens with what's sent, in a sentence.
    pub note: &'static str,
    /// What to know each time something is sent there.
    pub sent: Option<&'static str>,
}

pub const OLLAMA: &str = "ollama";
/// The one whose address the person types in.
pub const OTHER: &str = "other";

/// The ready-made choices, free ones first. What the notes say was read on
/// 2027-01-01 from each provider's own price, limits and terms pages.
pub const PRESETS: &[Preset] = &[
    Preset {
        id: "gemini",
        name: "Google Gemini",
        kind: Kind::OpenAi,
        address: "https://generativelanguage.googleapis.com/v1beta/openai",
        key_page: "https://aistudio.google.com/api-keys",
        note: "Has a free tier. On it, Google uses what you send to improve its products.",
        sent: Some("On the free tier, Google uses what you send to improve its products."),
    },
    Preset {
        id: "groq",
        name: "Groq",
        kind: Kind::OpenAi,
        address: "https://api.groq.com/openai/v1",
        key_page: "https://console.groq.com/keys",
        note: "Has a free tier, with a limit for each minute and day.",
        sent: None,
    },
    Preset {
        id: "openrouter",
        name: "OpenRouter",
        kind: Kind::OpenAi,
        address: "https://openrouter.ai/api/v1",
        key_page: "https://openrouter.ai/settings/keys",
        note: "Passes your question on to other companies' AIs. Models that end in \":free\" cost nothing.",
        sent: Some("OpenRouter passes it on to the company that runs the model."),
    },
    Preset {
        id: "anthropic",
        name: "Anthropic",
        kind: Kind::Anthropic,
        address: "https://api.anthropic.com",
        key_page: "https://platform.claude.com/settings/keys",
        note: "Paid for what you use. A Claude plan isn't an API key.",
        sent: None,
    },
    Preset {
        id: "openai",
        name: "OpenAI",
        kind: Kind::OpenAi,
        address: "https://api.openai.com/v1",
        key_page: "https://platform.openai.com/api-keys",
        note: "Paid for what you use. A ChatGPT plan isn't an API key.",
        sent: None,
    },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|preset| preset.id == id)
}

/// A provider the person set up. Its key isn't here: it's in the keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provider {
    /// A preset's ID, `ollama` or `other`.
    pub id: String,
    pub kind: Kind,
    /// Without a slash at the end.
    pub address: String,
    pub model: String,
    /// It needs no key, so the keychain is left alone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keyless: bool,
}

impl Provider {
    pub fn ollama(addr: SocketAddr, model: &str) -> Provider {
        Provider {
            id: OLLAMA.into(),
            kind: Kind::Ollama,
            address: format!("http://{addr}"),
            model: model.into(),
            keyless: true,
        }
    }

    pub fn from_preset(preset: &Preset, model: &str) -> Provider {
        Provider {
            id: preset.id.into(),
            kind: preset.kind,
            address: preset.address.into(),
            model: model.into(),
            keyless: false,
        }
    }

    /// The name people know it by.
    pub fn name(&self) -> String {
        match preset(&self.id) {
            Some(preset) => preset.name.into(),
            None if self.kind == Kind::Ollama => "Ollama".into(),
            None => host(&self.address).unwrap_or(&self.address).into(),
        }
    }
}

/// The host in an address, without its port.
fn host(address: &str) -> Option<&str> {
    let (_, rest) = address.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next(),
        None => host.split(':').next(),
    }
}

/// Whether an address is this computer.
pub(crate) fn is_here(address: &str) -> bool {
    host(address).is_some_and(|host| {
        host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback())
    })
}

/// An address someone typed, made ready to use. It has to be encrypted,
/// unless it's this computer.
pub fn checked_address(typed: &str) -> Result<String> {
    let address = typed.trim().trim_end_matches('/');
    // People paste the whole path from a provider's example.
    let address = address
        .strip_suffix("/chat/completions")
        .unwrap_or(address)
        .trim_end_matches('/');
    let bad = "Type the address your provider gives for OpenAI-compatible apps, such as https://api.example.com/v1";
    if address.contains(|c: char| c.is_whitespace() || c.is_control() || "@?#\\\"<>".contains(c))
        || host(address).is_none_or(str::is_empty)
    {
        bail!("{bad}");
    }
    let lower = address.to_ascii_lowercase();
    if lower.starts_with("https://") || (lower.starts_with("http://") && is_here(address)) {
        return Ok(address.to_string());
    }
    if lower.starts_with("http://") {
        bail!(
            "That address isn't encrypted, so others could read your key. Use one that starts with https://"
        );
    }
    bail!("{bad}");
}

/// What to ask, before it's put the way a provider wants it.
#[derive(Debug, Clone)]
pub struct Question {
    pub system: String,
    pub text: String,
    /// Whether the model may propose changes to tasks.
    pub proposals: bool,
}

/// A request exactly as it will be sent. The key isn't in it: it goes in a
/// header, and only when it's sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prepared {
    pub provider: Provider,
    /// The address it goes to.
    pub to: String,
    pub body: String,
    /// Whether it leaves this computer.
    pub cloud: bool,
}

/// A change to the person's tasks that a model proposes. It's never made
/// without the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "change")]
pub enum Proposal {
    Add { text: String },
    Finish { note: u32 },
    Reword { note: u32, text: String },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub proposals: Vec<Proposal>,
    /// It ends before the model was done.
    pub cut: bool,
}

/// Why there's no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    NoConnection,
    WrongKey,
    /// Asked too often, or out of credit.
    Limit,
    NoModel,
    TooLong,
    Declined,
    Stopped,
    TookTooLong,
    Other(String),
}

impl Trouble {
    pub fn as_str(&self) -> &'static str {
        match self {
            Trouble::NoConnection => "no_connection",
            Trouble::WrongKey => "wrong_key",
            Trouble::Limit => "limit",
            Trouble::NoModel => "no_model",
            Trouble::TooLong => "too_long",
            Trouble::Declined => "declined",
            Trouble::Stopped => "stopped",
            Trouble::TookTooLong => "took_too_long",
            Trouble::Other(_) => "other",
        }
    }

    /// What happened and what to do, in plain words.
    pub fn sentence(&self, provider: &Provider) -> String {
        let name = provider.name();
        match self {
            Trouble::NoConnection if provider.kind == Kind::Ollama => {
                "Ollama isn't running. Start it, then ask again.".into()
            }
            Trouble::NoConnection => {
                format!("I couldn't reach {name}. Check your internet connection, then ask again.")
            }
            Trouble::WrongKey => {
                format!("{name} didn't accept the key. Change it on Connections.")
            }
            Trouble::Limit => format!(
                "{name} says you've reached a limit. Wait a little and ask again, or pick another AI."
            ),
            Trouble::NoModel => format!(
                "{name} doesn't have the model {}. Pick another one on Connections.",
                provider.model
            ),
            Trouble::TooLong => {
                format!(
                    "That was too much for {} to read at once. Try a shorter question.",
                    provider.model
                )
            }
            Trouble::Declined => format!("{} chose not to answer that.", provider.model),
            Trouble::Stopped => "Stopped.".into(),
            Trouble::TookTooLong => format!(
                "{} took too long. Try again, or pick a smaller model.",
                provider.model
            ),
            Trouble::Other(what) if what.is_empty() => format!("{name} couldn't answer."),
            Trouble::Other(what) => format!("{name} couldn't answer. It says: {what}"),
        }
    }
}

/// A model a provider offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Model {
    pub id: String,
    /// It runs on another company's computers. Only ever false for Ollama.
    pub cloud: bool,
    /// How much room it takes on this computer, for Ollama's.
    pub bytes: Option<u64>,
}

/// The models to choose from. This also shows that the address and key work.
pub fn models(provider: &Provider, key: Option<&Key>) -> Result<Vec<Model>, Trouble> {
    let models = match provider.kind {
        Kind::Ollama => ollama::models(provider),
        Kind::OpenAi => openai::models(provider, key),
        Kind::Anthropic => anthropic::models(provider, key),
    };
    models.map_err(|trouble| without_key(trouble, key))
}

/// A provider can repeat the key in what it says went wrong.
fn without_key(trouble: Trouble, key: Option<&Key>) -> Trouble {
    match (&trouble, key) {
        (Trouble::Other(said), Some(key)) if said.contains(key.reveal()) => {
            Trouble::Other(String::new())
        }
        _ => trouble,
    }
}

/// Puts a question the way the provider wants it. Only Ollama is asked
/// something first: what the model can do, and whether it runs elsewhere.
pub fn prepare(provider: &Provider, question: &Question) -> Result<Prepared, Trouble> {
    let (path, body, cloud) = match provider.kind {
        Kind::Ollama => {
            let about = ollama::about(provider)?;
            let body = ollama::body(provider, question, &about);
            ("/api/chat", body, about.cloud)
        }
        // An address on this computer can be a door to another company's AI,
        // and nothing there says so. So it counts as going out.
        Kind::OpenAi => ("/chat/completions", openai::body(provider, question), true),
        Kind::Anthropic => ("/v1/messages", anthropic::body(provider, question), true),
    };
    Ok(Prepared {
        to: format!("{}{path}", provider.address),
        provider: provider.clone(),
        body: serde_json::to_string_pretty(&body).unwrap_or_default(),
        cloud,
    })
}

/// Sends a prepared request, unchanged. `piece` gets the answer's words as
/// they come; when it returns false, the answer stops there.
pub fn send(
    prepared: &Prepared,
    key: Option<&Key>,
    piece: &mut dyn FnMut(&str) -> bool,
) -> Result<Answer, Trouble> {
    let mut answer = match prepared.provider.kind {
        Kind::Ollama => ollama::send(prepared, piece),
        Kind::OpenAi => openai::send(prepared, key, piece),
        Kind::Anthropic => anthropic::send(prepared, key, piece),
    }
    .map_err(|trouble| without_key(trouble, key))?;
    answer.text = answer.text.trim().to_string();
    if answer.text.is_empty() && answer.proposals.is_empty() {
        return Err(Trouble::Other(String::new()));
    }
    Ok(answer)
}

/// A request that Claude Code made, exactly as Grace will send it again (Find
/// the moment). It holds the person's whole chat, unredacted, so it can't be
/// printed or stored by accident. The key isn't in it.
pub struct Replay {
    /// The address it goes to.
    pub to: String,
    /// The features it turns on, for the `anthropic-beta` header.
    pub betas: String,
    pub body: String,
}

/// Where a recorded request goes when it's sent again.
pub fn replay_address(provider: &Provider) -> String {
    format!("{}/v1/messages", provider.address)
}

/// Puts a recorded request the way it was sent. Only Anthropic's own API takes
/// Claude Code's requests. The model is the request's, not the provider's.
pub fn replay(provider: &Provider, request: &crate::bisect::Request) -> Result<Replay> {
    match provider.kind {
        Kind::Anthropic => anthropic::replay(provider, request),
        _ => bail!(
            "Only Anthropic can be asked again, not {}.",
            provider.name()
        ),
    }
}

/// Sends a recorded request again, unchanged. Nothing the model asks for is
/// run. `stopped` is asked before it's sent and as the answer comes.
pub fn send_replay(
    replay: &Replay,
    key: Option<&Key>,
    stopped: &dyn Fn() -> bool,
) -> Result<crate::bisect::Reply, Trouble> {
    if stopped() {
        return Err(Trouble::Stopped);
    }
    anthropic::send_replay(replay, key, stopped).map_err(|trouble| without_key(trouble, key))
}

/// The three things a model can propose: name, what it's for, and its fields.
fn tools() -> [(&'static str, &'static str, Value); 3] {
    let note =
        json!({ "type": "integer", "description": "The number of the note that shows the task" });
    let text = json!({ "type": "string", "description": "The task, in a few words" });
    let fields = |fields: Value, required: Value| {
        json!({
            "type": "object", "properties": fields, "required": required,
            "additionalProperties": false,
        })
    };
    [
        (
            "add_task",
            "Propose a new task, only when the person asks for one.",
            fields(json!({ "text": text }), json!(["text"])),
        ),
        (
            "finish_task",
            "Propose marking a task from the notes as done, only when the person asks.",
            fields(json!({ "note": note }), json!(["note"])),
        ),
        (
            "reword_task",
            "Propose new words for a task from the notes, only when the person asks.",
            fields(
                json!({ "note": note, "text": text }),
                json!(["note", "text"]),
            ),
        ),
    ]
}

/// The same tools the way OpenAI and Ollama take them.
fn function_tools() -> Value {
    tools()
        .into_iter()
        .map(|(name, description, parameters)| {
            json!({ "type": "function", "function": {
                "name": name, "description": description, "parameters": parameters,
            }})
        })
        .collect()
}

/// A model's call as a proposal. `None` when it doesn't make sense.
fn proposal(name: &str, input: &Value) -> Option<Proposal> {
    let text = || {
        let text = input["text"].as_str()?.trim();
        (!text.is_empty()).then(|| text.to_string())
    };
    // Small models write numbers as text.
    let note = || {
        let note = &input["note"];
        note.as_u64()
            .or_else(|| note.as_str()?.trim().parse().ok())
            .and_then(|note| u32::try_from(note).ok())
    };
    match name {
        "add_task" => Some(Proposal::Add { text: text()? }),
        "finish_task" => Some(Proposal::Finish { note: note()? }),
        "reword_task" => Some(Proposal::Reword {
            note: note()?,
            text: text()?,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_addresses() {
        for (typed, ready) in [
            (
                " https://api.example.com/v1/ ",
                "https://api.example.com/v1",
            ),
            (
                "https://api.example.com/v1/chat/completions",
                "https://api.example.com/v1",
            ),
            ("http://localhost:1234/v1", "http://localhost:1234/v1"),
            ("http://[::1]:8080", "http://[::1]:8080"),
        ] {
            assert_eq!(checked_address(typed).unwrap(), ready);
        }
        for bad in [
            "",
            "api.example.com",
            "http://api.example.com/v1",
            "http://localhost.example.com",
            "http://127.0.0.1@example.com",
            "https://user:pass@example.com",
            "https://exa mple.com",
            "https:///v1",
            "file:///etc/passwd",
        ] {
            assert!(checked_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_call_that_makes_no_sense_is_no_proposal() {
        assert_eq!(
            proposal("finish_task", &json!({ "note": "2" })),
            Some(Proposal::Finish { note: 2 })
        );
        for (name, input) in [
            ("delete_everything", json!({})),
            ("add_task", json!({ "text": " " })),
            ("finish_task", json!({ "note": -1 })),
            ("reword_task", json!({ "text": "New words" })),
        ] {
            assert_eq!(proposal(name, &input), None, "{name}");
        }
    }
}
