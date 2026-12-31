//! Talking to AIs (spec §8.6), against a stand-in on this computer.

mod standin;

use grace_core::keys::Key;
use grace_core::providers::{
    self, Answer, Kind, Proposal, Provider, Question, Role, Trouble, Turn, prepare, send,
};
use serde_json::Value;
use standin::{Reply, StandIn, ollama, ollama_says};

const KEY: &str = "gsk_planted-key-0123456789";

fn question() -> Question {
    Question {
        system: "Answer from the notes.".into(),
        turns: vec![Turn {
            role: Role::User,
            text: "Why pnpm?".into(),
        }],
        proposals: true,
    }
}

fn provider(kind: Kind, server: &StandIn) -> Provider {
    Provider {
        id: "other".into(),
        kind,
        address: server.url(),
        model: "a-model".into(),
    }
}

/// Asks and collects the pieces.
fn ask(provider: &Provider) -> (Result<Answer, Trouble>, Vec<String>) {
    let mut pieces = Vec::new();
    let key = Key::new(KEY).unwrap();
    let answer = prepare(provider, &question()).and_then(|prepared| {
        send(&prepared, Some(&key), &mut |piece| {
            pieces.push(piece.to_string());
            true
        })
    });
    (answer, pieces)
}

fn sse(events: &[&str]) -> Vec<String> {
    events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect()
}

#[test]
fn ollama_answers_piece_by_piece_on_this_computer() {
    let server = ollama(|_| ollama_says(&["Installs were ", "slow [1]."]));
    let provider = Provider::ollama(server.addr, "small:2b");
    let models = providers::models(&provider, None).unwrap();
    assert_eq!(models[0].bytes, Some(2_700_000_000));
    assert!(!models[0].cloud && models[1].cloud);

    let prepared = prepare(&provider, &question()).unwrap();
    assert!(!prepared.cloud);
    let mut pieces = Vec::new();
    let answer = send(&prepared, None, &mut |piece| {
        pieces.push(piece.to_string());
        true
    })
    .unwrap();
    assert_eq!(pieces, ["Installs were ", "slow [1]."]);
    assert_eq!(answer.text, "Installs were slow [1].");
    assert!(!answer.cut);

    let sent = server.asked().pop().unwrap();
    assert_eq!(sent.body, prepared.body, "sent as prepared");
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["options"]["num_ctx"], 8192);
    assert_eq!(body["think"], false);
    assert_eq!(body["tools"].as_array().unwrap().len(), 3);
}

#[test]
fn an_ollama_model_that_runs_elsewhere_counts_as_leaving() {
    let server = ollama(|_| ollama_says(&["Hi"]));
    let provider = Provider::ollama(server.addr, "big:cloud");
    assert!(prepare(&provider, &question()).unwrap().cloud);
}

#[test]
fn ollama_can_propose_a_task() {
    let server = ollama(|_| {
        Reply::ok(concat!(
            r#"{"message":{"content":"","tool_calls":[{"function":{"name":"add_task","arguments":{"text":"Order tiles"}}}]},"done":false}"#,
            "\n",
            r#"{"message":{"content":""},"done":true,"done_reason":"stop"}"#,
            "\n"
        ))
    });
    let answer = ask(&Provider::ollama(server.addr, "small:2b")).0.unwrap();
    let text = "Order tiles".to_string();
    assert_eq!(answer.proposals, [Proposal::Add { text }]);
}

#[test]
fn ollama_troubles() {
    let gone = Provider::ollama("127.0.0.1:9".parse().unwrap(), "small:2b");
    assert_eq!(ask(&gone).0, Err(Trouble::NoConnection));
    assert!(
        Trouble::NoConnection
            .sentence(&gone)
            .starts_with("Ollama isn't running")
    );

    let server = ollama(|_| Reply {
        cut: true,
        ..Reply::ok("{\"message\":{\"content\":\"Half an\"},\"done\":false}\n")
    });
    assert_eq!(
        ask(&Provider::ollama(server.addr, "gone:1b")).0,
        Err(Trouble::NoModel)
    );
    let half = ask(&Provider::ollama(server.addr, "small:2b")).0.unwrap();
    assert!(half.cut);
    assert_eq!(half.text, "Half an");

    let server = ollama(|_| Reply::ok("{\"error\":\"out of memory\"}\n"));
    let told = ask(&Provider::ollama(server.addr, "small:2b")).0;
    assert_eq!(told, Err(Trouble::Other("out of memory".into())));

    // Ollama's own way of talking is for this computer only.
    let away = Provider {
        address: "http://192.0.2.1:11434".into(),
        ..gone
    };
    assert_eq!(ask(&away).0, Err(Trouble::NoConnection));
}

#[test]
fn openai_answers_and_proposes() {
    let server = StandIn::new(|_| {
        let mut parts = vec![": a comment\n\n".to_string()];
        parts.extend(sse(&[
            r#"{"choices":[{"delta":{"content":"Installs "}}]}"#,
            r#"{"choices":[{"delta":{"content":"were slow [1]."}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"finish_task","arguments":""}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"{\"note\":"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"2}"}}]}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"tool_calls"}]}"#,
            "[DONE]",
        ]));
        Reply::parts(parts)
    });
    let provider = provider(Kind::OpenAi, &server);
    assert!(prepare(&provider, &question()).unwrap().cloud);
    let (answer, pieces) = ask(&provider);
    let answer = answer.unwrap();
    assert_eq!(pieces, ["Installs ", "were slow [1]."]);
    assert_eq!(answer.proposals, [Proposal::Finish { note: 2 }]);
    assert!(!answer.cut);
    let sent = &server.asked()[0];
    assert_eq!(sent.what, "POST /chat/completions");
    assert!(sent.headers.contains(&format!("Bearer {KEY}")));
    assert!(!sent.body.contains(KEY));
    // Nothing about the person or their computer goes along.
    let agent = sent
        .headers
        .lines()
        .find(|line| line.to_lowercase().starts_with("user-agent"));
    assert_eq!(
        agent.map(str::trim).map(|line| line.ends_with(": Grace")),
        Some(true)
    );
}

#[test]
fn anthropic_answers_and_proposes() {
    let server = StandIn::new(|asked| match asked.what.as_str() {
        "GET /v1/models?limit=100" => Reply::ok(r#"{"data":[{"id":"claude-opus-5-6"}]}"#),
        _ => Reply::parts(sse(&[
            r#"{"type":"message_start","message":{}}"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Slow installs [1]."}}"#,
            r#"{"type":"content_block_start","index":2,"content_block":{"type":"tool_use","name":"reword_task","input":{}}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"note\":1,"}}"#,
            r#"{"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"\"text\":\"New\"}"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"}}"#,
            r#"{"type":"message_stop"}"#,
        ])),
    });
    let mut provider = provider(Kind::Anthropic, &server);
    provider.model = "claude-opus-5-6".into();
    let key = Key::new(KEY).unwrap();
    let models = providers::models(&provider, Some(&key)).unwrap();
    assert_eq!(models[0].id, "claude-opus-5-6");
    let (answer, pieces) = ask(&provider);
    let answer = answer.unwrap();
    assert_eq!(pieces, ["Slow installs [1]."]);
    let text = "New".to_string();
    assert_eq!(answer.proposals, [Proposal::Reword { note: 1, text }]);
    let sent = server.asked().pop().unwrap();
    assert!(sent.headers.contains(&format!("x-api-key: {KEY}")));
    assert!(sent.headers.contains("anthropic-version: 2026-10-21"));
    let body: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(body["output_config"]["effort"], "low");
    assert!(body.get("temperature").is_none() && body.get("thinking").is_none());
}

#[test]
fn a_refusal_or_a_cut_off_answer_changes_nothing() {
    let refuses = StandIn::new(|_| {
        Reply::parts(sse(&[
            r#"{"type":"message_delta","delta":{"stop_reason":"refusal"}}"#,
            r#"{"type":"message_stop"}"#,
        ]))
    });
    let told = ask(&provider(Kind::Anthropic, &refuses)).0;
    assert_eq!(told, Err(Trouble::Declined));

    let cut = StandIn::new(|_| Reply {
        cut: true,
        ..Reply::parts(sse(&[
            r#"{"choices":[{"delta":{"content":"Half"}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"add_task","arguments":"{\"text\":\"Half\"}"}}]}}]}"#,
        ]))
    });
    let half = ask(&provider(Kind::OpenAi, &cut)).0.unwrap();
    assert!(half.cut);
    assert_eq!(half.proposals, []);
}

#[test]
fn stopping_ends_the_answer_there() {
    let server = ollama(|_| ollama_says(&["one ", "two ", "three"]));
    let provider = Provider::ollama(server.addr, "small:2b");
    let prepared = prepare(&provider, &question()).unwrap();
    let mut pieces = 0;
    let stopped = send(&prepared, None, &mut |_| {
        pieces += 1;
        pieces < 2
    });
    assert_eq!((stopped, pieces), (Err(Trouble::Stopped), 2));
}

#[test]
fn a_wrong_key_a_limit_and_a_missing_model_are_told_apart() {
    let google =
        r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key."}}]"#;
    let credit = r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low"}}"#;
    for (status, body, trouble) in [
        (401, "{}", Trouble::WrongKey),
        (400, google, Trouble::WrongKey),
        (429, "{}", Trouble::Limit),
        (400, credit, Trouble::Limit),
        (404, "{}", Trouble::NoModel),
        (
            400,
            r#"{"error":{"message":"maximum context length is 8192 tokens"}}"#,
            Trouble::TooLong,
        ),
        (503, "<html>busy</html>", Trouble::Other(String::new())),
    ] {
        let server = StandIn::new(move |_| Reply::error(status, body));
        let provider = provider(Kind::OpenAi, &server);
        assert_eq!(ask(&provider).0, Err(trouble.clone()), "{status} {body}");
        let sentence = trouble.sentence(&provider);
        assert!(sentence.ends_with('.'), "{sentence}");
    }
}

#[test]
fn what_a_provider_says_never_shows_the_key() {
    let server = StandIn::new(|asked| {
        let key = asked.headers.split("Bearer ").nth(1).unwrap();
        let key = key.lines().next().unwrap();
        let said = format!(r#"{{"error":{{"message":"Something about {key}"}}}}"#);
        Reply::error(500, &said)
    });
    let told = ask(&provider(Kind::OpenAi, &server)).0.unwrap_err();
    assert!(!format!("{told:?}").contains("planted"), "{told:?}");
}

#[test]
fn a_key_never_follows_a_redirect() {
    let elsewhere = StandIn::new(|_| Reply::ok("{}"));
    let to = elsewhere.url();
    let server = StandIn::new(move |_| Reply {
        headers: format!("location: {to}/chat/completions\r\n"),
        ..Reply::error(307, "")
    });
    assert!(ask(&provider(Kind::OpenAi, &server)).0.is_err());
    assert_eq!(server.asked().len(), 1);
    assert_eq!(elsewhere.asked().len(), 0);
}

/// Really connects, with a made-up key, to see that encryption works on this
/// system. Run by hand and in CI: `cargo test --test providers -- --ignored`.
#[test]
#[ignore = "uses the internet"]
fn encryption_works_here() {
    let preset = providers::preset("anthropic").unwrap();
    let key = Key::new("made-up").unwrap();
    let told = providers::models(&Provider::from_preset(preset, "any"), Some(&key));
    assert_eq!(told, Err(Trouble::WrongKey));
}
