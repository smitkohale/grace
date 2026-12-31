//! Ollama, over its own API. Grace sets the context window herself on every
//! request: by default Ollama uses 4,096 tokens on a small computer and cuts
//! what doesn't fit from the front, without a word.

use super::{Answer, Model, Prepared, Provider, Question, Role, Trouble, http, proposal};
use serde_json::{Value, json};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

/// Room for the question, its notes and the answer.
pub const WINDOW: u32 = 8192;
/// The longest answer, in tokens.
const ANSWER: u32 = 1024;

/// What Ollama says about a model.
pub(super) struct About {
    pub cloud: bool,
    tools: bool,
    /// Whether it thinks first and can be asked not to.
    can_skip_thinking: bool,
}

/// Ollama's cloud models are reached through this computer but run on
/// Ollama's. It says so, and their names do too.
fn is_cloud(name: &str, about: &Value) -> bool {
    let told = |field: &str| about[field].as_str().is_some_and(|text| !text.is_empty());
    told("remote_host") || told("remote_model") || name.ends_with("cloud")
}

/// Ollama's way of talking is for this computer only. A quick look first
/// says at once when it isn't running, which Windows takes seconds to tell.
fn reach(provider: &Provider) -> Result<(), Trouble> {
    let addr = provider.address.strip_prefix("http://");
    let addr = addr.and_then(|addr| addr.parse::<SocketAddr>().ok());
    addr.filter(|addr| addr.ip().is_loopback())
        .and_then(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(400)).ok())
        .map(drop)
        .ok_or(Trouble::NoConnection)
}

pub(super) fn models(provider: &Provider) -> Result<Vec<Model>, Trouble> {
    reach(provider)?;
    let list = http::get(&format!("{}/api/tags", provider.address), &[])?;
    let models = list["models"].as_array().into_iter().flatten();
    Ok(models
        .filter_map(|model| {
            let id = model["name"].as_str()?.to_string();
            Some(Model {
                cloud: is_cloud(&id, model),
                bytes: model["size"].as_u64(),
                id,
            })
        })
        .collect())
}

pub(super) fn about(provider: &Provider) -> Result<About, Trouble> {
    reach(provider)?;
    let ask = json!({ "model": provider.model }).to_string();
    let about = http::json(http::post(
        &format!("{}/api/show", provider.address),
        &[],
        &ask,
    )?)?;
    let can = |what: &str| {
        let list = about["capabilities"].as_array();
        list.is_some_and(|list| list.iter().any(|one| one == what))
    };
    // Newer versions list what `think` takes.
    let choices = about["thinking"]["values"].as_array();
    Ok(About {
        cloud: is_cloud(&provider.model, &about),
        tools: can("tools"),
        can_skip_thinking: can("thinking")
            && choices.is_none_or(|values| values.contains(&Value::Bool(false))),
    })
}

pub(super) fn body(provider: &Provider, question: &Question, about: &About) -> Value {
    let mut messages = vec![json!({ "role": "system", "content": question.system })];
    messages.extend(question.turns.iter().map(|turn| {
        let role = match turn.role {
            Role::User => "user",
            Role::Assistant => "assistant",
        };
        json!({ "role": role, "content": turn.text })
    }));
    let mut body = json!({
        "model": provider.model,
        "messages": messages,
        "stream": true,
        "options": { "num_ctx": WINDOW, "num_predict": ANSWER, "temperature": 0.2 },
    });
    if about.can_skip_thinking {
        body["think"] = false.into();
    }
    if question.proposals && about.tools {
        body["tools"] = super::function_tools();
    }
    body
}

pub(super) fn send(
    prepared: &Prepared,
    piece: &mut dyn FnMut(&str) -> bool,
) -> Result<Answer, Trouble> {
    reach(&prepared.provider)?;
    let mut answer = Answer::default();
    let done = http::lines(
        http::post(&prepared.to, &[], &prepared.body)?,
        &mut |line| {
            let Ok(event) = serde_json::from_str::<Value>(line) else {
                return Ok(false);
            };
            if let Some(trouble) = http::error_in(&event) {
                return Err(trouble);
            }
            let message = &event["message"];
            for call in message["tool_calls"].as_array().into_iter().flatten() {
                let call = &call["function"];
                let name = call["name"].as_str().unwrap_or_default();
                answer.proposals.extend(proposal(name, &call["arguments"]));
            }
            if let Some(text) = message["content"].as_str().filter(|text| !text.is_empty()) {
                answer.text.push_str(text);
                if !piece(text) {
                    return Err(Trouble::Stopped);
                }
            }
            if event["done"] == true {
                answer.cut = event["done_reason"] == "length";
                return Ok(true);
            }
            Ok(false)
        },
    )?;
    answer.cut |= !done;
    Ok(answer)
}
