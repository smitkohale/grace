//! Anthropic's own API. Its OpenAI-compatible address is mainly meant for
//! trying things out, so Grace doesn't use it.

use super::{Answer, Model, Prepared, Provider, Question, Role, Trouble, http, proposal};
use crate::keys::Key;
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
    let messages: Vec<Value> = question
        .turns
        .iter()
        .map(|turn| {
            let role = match turn.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            json!({ "role": role, "content": turn.text })
        })
        .collect();
    let mut body = json!({
        "model": provider.model,
        "max_tokens": LONGEST,
        "stream": true,
        "system": question.system,
        "messages": messages,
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
                "error" => {
                    return Err(match event["error"]["type"].as_str() {
                        Some("rate_limit_error" | "billing_error") => Trouble::Limit,
                        _ => http::error_in(&event).unwrap_or(Trouble::Other(String::new())),
                    });
                }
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
