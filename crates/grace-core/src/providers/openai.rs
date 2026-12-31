//! OpenAI's chat requests, which many free and paid services take.

use super::{Answer, Model, Prepared, Provider, Question, Role, Trouble, http, proposal};
use crate::keys::Key;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn with_key(key: Option<&Key>) -> Option<String> {
    key.map(|key| format!("Bearer {}", key.reveal()))
}

/// Parts of the names of models that don't chat, which some services list too.
const NOT_CHAT: &[&str] = &[
    "embed",
    "tts",
    "whisper",
    "image",
    "imagen",
    "veo",
    "audio",
    "realtime",
    "moderation",
    "dall-e",
    "guard",
    "transcribe",
    "sora",
    "lyria",
    "aqa",
];

pub(super) fn models(provider: &Provider, key: Option<&Key>) -> Result<Vec<Model>, Trouble> {
    let bearer = with_key(key);
    let headers: Vec<_> = bearer
        .iter()
        .map(|b| ("authorization", b.as_str()))
        .collect();
    let list = http::get(&format!("{}/models", provider.address), &headers)?;
    let models = list["data"].as_array().into_iter().flatten();
    let mut models: Vec<Model> = models
        .filter_map(|model| {
            let id = model["id"].as_str()?;
            if NOT_CHAT.iter().any(|part| id.contains(part)) {
                return None;
            }
            Some(Model {
                // Google writes "models/" in front.
                id: id.strip_prefix("models/").unwrap_or(id).to_string(),
                cloud: true,
                bytes: None,
            })
        })
        .collect();
    // OpenRouter's free ones first, then by name.
    models.sort_by_key(|model| (!model.id.ends_with(":free"), model.id.clone()));
    Ok(models)
}

pub(super) fn body(provider: &Provider, question: &Question) -> Value {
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
    });
    if question.proposals {
        body["tools"] = super::function_tools();
    }
    body
}

pub(super) fn send(
    prepared: &Prepared,
    key: Option<&Key>,
    piece: &mut dyn FnMut(&str) -> bool,
) -> Result<Answer, Trouble> {
    let bearer = with_key(key);
    let headers: Vec<_> = bearer
        .iter()
        .map(|b| ("authorization", b.as_str()))
        .collect();
    let mut answer = Answer::default();
    // A call's name and input come in parts, by its place in the list.
    let mut calls: BTreeMap<u64, (String, String)> = BTreeMap::new();
    let mut finished = false;
    let done = http::lines(
        http::post(&prepared.to, &headers, &prepared.body)?,
        &mut |line| {
            if line
                .strip_prefix("data:")
                .is_some_and(|data| data.trim() == "[DONE]")
            {
                return Ok(true);
            }
            let Some(event) = http::event_in(line) else {
                return Ok(false);
            };
            if let Some(trouble) = http::error_in(&event) {
                return Err(trouble);
            }
            let choice = &event["choices"][0];
            for call in choice["delta"]["tool_calls"]
                .as_array()
                .into_iter()
                .flatten()
            {
                let place = call["index"].as_u64().unwrap_or(calls.len() as u64);
                let (name, input) = calls.entry(place).or_default();
                name.push_str(call["function"]["name"].as_str().unwrap_or_default());
                input.push_str(call["function"]["arguments"].as_str().unwrap_or_default());
            }
            if let Some(text) = choice["delta"]["content"]
                .as_str()
                .filter(|t| !t.is_empty())
            {
                answer.text.push_str(text);
                if !piece(text) {
                    return Err(Trouble::Stopped);
                }
            }
            match choice["finish_reason"].as_str() {
                Some("length") => (finished, answer.cut) = (true, true),
                Some("content_filter") => return Err(Trouble::Declined),
                Some(_) => finished = true,
                None => {}
            }
            Ok(false)
        },
    )?;
    answer.cut |= !(done || finished);
    // Calls count only when the whole answer came.
    if !answer.cut {
        answer.proposals = calls
            .into_values()
            .filter_map(|(name, input)| proposal(&name, &serde_json::from_str(&input).ok()?))
            .collect();
    }
    Ok(answer)
}
