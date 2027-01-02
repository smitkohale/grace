//! Anthropic's own API. Its OpenAI-compatible address is mainly meant for
//! trying things out, so Grace doesn't use it.

use super::{Answer, Model, Prepared, Provider, Question, Replay, Trouble, http, proposal};
use crate::bisect::{Reply, Request, Usage};
use crate::evidence::ToolInput;
use crate::keys::Key;
use anyhow::{Result as Checked, bail};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const VERSION: (&str, &str) = ("anthropic-version", "2026-10-21");
/// Newer models think first, and that counts too.
const LONGEST: u32 = 8000;

pub(super) fn models(provider: &Provider, key: Option<&Key>) -> Result<Vec<Model>, Trouble> {
    let mut headers = vec![VERSION];
    headers.extend(key.map(|key| ("x-api-key", key.reveal())));
    let list = http::get(
        &format!("{}/v1/models?limit=100", provider.address),
        &headers,
    )?;
    let models = list["data"].as_array().into_iter().flatten();
    // Newest first, as they come.
    Ok(models
        .filter_map(|model| {
            Some(Model {
                id: model["id"].as_str()?.to_string(),
                cloud: true,
                bytes: None,
            })
        })
        .collect())
}

/// Whether a model takes `effort`: from version 4.6 on. Its name says which
/// it is, such as `claude-opus-5-6` or `claude-haiku-4-5-20251001`.
fn takes_effort(model: &str) -> bool {
    // Before version 4 the number came first, as in `claude-3-5-haiku`.
    let Some(family) = model
        .strip_prefix("claude-")
        .filter(|rest| !rest.starts_with(|c: char| c.is_ascii_digit()))
    else {
        return false;
    };
    let mut numbers = family
        .split('-')
        .skip(1)
        .map_while(|part| part.parse::<u32>().ok())
        .filter(|number| *number < 1000);
    match (numbers.next(), numbers.next()) {
        (Some(major), minor) => major >= 5 || (major == 4 && minor.unwrap_or(0) >= 6),
        _ => false,
    }
}

pub(super) fn body(provider: &Provider, question: &Question) -> Value {
    let mut body = json!({
        "model": provider.model,
        "max_tokens": LONGEST,
        "stream": true,
        "system": question.system,
        "messages": [{ "role": "user", "content": question.text }],
    });
    if takes_effort(&provider.model) {
        body["output_config"] = json!({ "effort": "low" });
    }
    if question.proposals {
        body["tools"] = super::tools()
            .into_iter()
            .map(|(name, description, schema)| {
                json!({ "name": name, "description": description, "input_schema": schema })
            })
            .collect();
    }
    body
}

pub(super) fn send(
    prepared: &Prepared,
    key: Option<&Key>,
    piece: &mut dyn FnMut(&str) -> bool,
) -> Result<Answer, Trouble> {
    let mut headers = vec![VERSION];
    headers.extend(key.map(|key| ("x-api-key", key.reveal())));
    let mut answer = Answer::default();
    let mut calls: BTreeMap<u64, (String, String)> = BTreeMap::new();
    let mut run_calls = false;
    let done = http::lines(
        http::post(&prepared.to, &headers, &prepared.body)?,
        &mut |line| {
            let Some(event) = http::event_in(line) else {
                return Ok(false);
            };
            let place = event["index"].as_u64().unwrap_or_default();
            match event["type"].as_str().unwrap_or_default() {
                "error" => return Err(said_no(&event)),
                "content_block_start" if event["content_block"]["type"] == "tool_use" => {
                    let name = event["content_block"]["name"].as_str().unwrap_or_default();
                    calls.insert(place, (name.to_string(), String::new()));
                }
                "content_block_delta" => {
                    let delta = &event["delta"];
                    if let Some(text) = delta["text"].as_str().filter(|text| !text.is_empty()) {
                        answer.text.push_str(text);
                        if !piece(text) {
                            return Err(Trouble::Stopped);
                        }
                    }
                    if let (Some((_, input)), Some(part)) =
                        (calls.get_mut(&place), delta["partial_json"].as_str())
                    {
                        input.push_str(part);
                    }
                }
                "message_delta" => match event["delta"]["stop_reason"].as_str() {
                    Some("refusal") => return Err(Trouble::Declined),
                    Some("max_tokens") => answer.cut = true,
                    Some("tool_use") => run_calls = true,
                    _ => {}
                },
                "message_stop" => return Ok(true),
                _ => {}
            }
            Ok(false)
        },
    )?;
    answer.cut |= !done;
    // Only a reply that stopped to make its calls has whole ones.
    if run_calls && !answer.cut {
        answer.proposals = calls
            .into_values()
            .filter_map(|(name, input)| proposal(&name, &serde_json::from_str(&input).ok()?))
            .collect();
    }
    Ok(answer)
}

/// What an error in the middle of an answer means.
fn said_no(event: &Value) -> Trouble {
    match event["error"]["type"].as_str() {
        Some("rate_limit_error" | "billing_error") => Trouble::Limit,
        _ => http::error_in(event).unwrap_or(Trouble::Other(String::new())),
    }
}

/// Tools the person's own computer runs, or that only look through the other
/// tools. Any other kind could run at Anthropic during a replay.
const RUN_HERE: [&str; 5] = [
    "bash_",
    "text_editor_",
    "memory_",
    "computer_",
    "tool_search_tool_",
];
/// Left out of a replay. The first names the person's account, and the second
/// only makes an answer faster, for more money.
const LEFT_OUT: [&str; 2] = ["metadata", "speed"];

/// A request that Claude Code made, ready to be sent again.
pub(super) fn replay(provider: &Provider, request: &Request) -> Checked<Replay> {
    let Value::Object(mut body) = request.params.clone() else {
        bail!("Its settings aren't on record.");
    };
    let tools = request.tools.as_array().into_iter().flatten();
    let run_there = tools
        .filter_map(|tool| tool["type"].as_str())
        .any(|kind| kind != "custom" && !RUN_HERE.iter().any(|here| kind.starts_with(here)));
    if run_there || body.contains_key("mcp_servers") || body.contains_key("container") {
        bail!("It has tools that run at Anthropic, and Grace never runs a tool in a replay.");
    }
    // Claude Code's settings name them beside the rest. They go in a header.
    let betas: Vec<String> = match body.remove("betas") {
        None | Some(Value::Null) => Vec::new(),
        Some(betas) => serde_json::from_value(betas)?,
    };
    let named = |beta: &String| {
        let fits = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        !beta.is_empty() && beta.chars().all(fits)
    };
    if !betas.iter().all(named) {
        bail!("Its settings have a name that Grace can't send.");
    }
    for name in LEFT_OUT {
        body.remove(name);
    }
    for (name, value) in [("system", &request.system), ("tools", &request.tools)] {
        if !value.is_null() {
            let mut value = value.clone();
            unmark(&mut value);
            body.insert(name.into(), value);
        }
    }
    let mut messages = request.messages.clone();
    for message in &mut messages {
        unmark(&mut message["content"]);
    }
    body.remove(CACHE_MARK);
    body.insert("messages".into(), messages.into());
    if let Some(longest) = request.max_output_tokens {
        body.insert("max_tokens".into(), longest.into());
    }
    body.insert("stream".into(), true.into());
    Ok(Replay {
        to: super::replay_address(provider),
        betas: betas.join(","),
        body: Value::Object(body).to_string(),
    })
}

/// Keeping a part at Anthropic costs more than sending it, and the limit
/// doesn't count that. The mark changes nothing in the answer.
const CACHE_MARK: &str = "cache_control";

/// Takes the marks off blocks, also the ones inside a tool's result.
fn unmark(blocks: &mut Value) {
    for block in blocks.as_array_mut().into_iter().flatten() {
        let result = block["type"] == "tool_result";
        if let Value::Object(block) = block {
            block.remove(CACHE_MARK);
            if let Some(inside) = block.get_mut("content").filter(|_| result) {
                unmark(inside);
            }
        }
    }
}

/// Sends it, and gives back what the AI would do next. Only a whole answer
/// counts.
pub(super) fn send_replay(
    replay: &Replay,
    key: Option<&Key>,
    stopped: &dyn Fn() -> bool,
) -> Result<Reply, Trouble> {
    let mut headers = vec![VERSION];
    headers.extend(key.map(|key| ("x-api-key", key.reveal())));
    if !replay.betas.is_empty() {
        headers.push(("anthropic-beta", &replay.betas));
    }
    let count = |usage: &Value, name: &str| usage[name].as_u64();
    let mut usage = Usage::default();
    let mut calls: BTreeMap<u64, (String, String)> = BTreeMap::new();
    let mut whole = false;
    let done = http::lines(
        http::post(&replay.to, &headers, &replay.body)?,
        &mut |line| {
            if stopped() {
                return Err(Trouble::Stopped);
            }
            let Some(event) = http::event_in(line) else {
                return Ok(false);
            };
            let place = event["index"].as_u64().unwrap_or_default();
            match event["type"].as_str().unwrap_or_default() {
                "error" => return Err(said_no(&event)),
                "message_start" => {
                    let read = &event["message"]["usage"];
                    usage.input_tokens = [
                        "input_tokens",
                        "cache_creation_input_tokens",
                        "cache_read_input_tokens",
                    ]
                    .iter()
                    .filter_map(|name| count(read, name))
                    .sum();
                }
                "content_block_start" if event["content_block"]["type"] == "tool_use" => {
                    let name = event["content_block"]["name"].as_str().unwrap_or_default();
                    calls.insert(place, (name.to_string(), String::new()));
                }
                "content_block_delta" => {
                    if let (Some((_, input)), Some(part)) = (
                        calls.get_mut(&place),
                        event["delta"]["partial_json"].as_str(),
                    ) {
                        input.push_str(part);
                    }
                }
                "message_delta" => {
                    if let Some(written) = count(&event["usage"], "output_tokens") {
                        usage.output_tokens = written;
                    }
                    match event["delta"]["stop_reason"].as_str() {
                        Some("refusal") => return Err(Trouble::Declined),
                        Some("end_turn" | "tool_use" | "stop_sequence") => whole = true,
                        _ => {}
                    }
                }
                "message_stop" => return Ok(true),
                _ => {}
            }
            Ok(false)
        },
    )?;
    let cut = || Trouble::Other("The answer stopped before its end.".into());
    if !done || !whole {
        return Err(cut());
    }
    let calls = calls.into_values().map(|(name, input)| {
        // A call without any input sends none.
        let input = match input.is_empty() {
            true => json!({}),
            false => serde_json::from_str(&input).map_err(|_| cut())?,
        };
        Ok(ToolInput { name, input })
    });
    Ok(Reply {
        calls: calls.collect::<Result<_, Trouble>>()?,
        usage,
    })
}

#[cfg(test)]
mod tests {
    use super::takes_effort;

    #[test]
    fn which_models_take_effort() {
        for yes in [
            "claude-opus-5-6",
            "claude-sonnet-5",
            "claude-sonnet-4-6",
            "claude-haiku-5-5",
        ] {
            assert!(takes_effort(yes), "{yes}");
        }
        for no in [
            "claude-haiku-4-5-20251001",
            "claude-sonnet-4-20250514",
            "claude-3-5-haiku-20241022",
            "other",
        ] {
            assert!(!takes_effort(no), "{no}");
        }
    }
}
