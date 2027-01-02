//! Sending a recorded Claude Code request again, to a stand-in server on this
//! computer. No test here or elsewhere asks a real provider.

use grace_core::bisect::{Request, Usage};
use grace_core::keys::Key;
use grace_core::providers::{self, Kind, Provider, Replay, Trouble};
use serde_json::{Value, json};
use standin::{Reply, StandIn, claude_calls};

mod standin;

const KEY: &str = "sk-ant-made-up-key-for-tests-0123456789";

fn provider(server: &StandIn, kind: Kind) -> Provider {
    Provider {
        id: "other".into(),
        kind,
        address: server.url(),
        model: "another-model".into(),
        keyless: false,
    }
}

/// As Claude Code sends it, with the AI's thinking signed and without text.
fn request() -> Request {
    Request {
        params: json!({
            "model": "claude-opus-5-6",
            "betas": ["one-2026-01-01", "two-2026-02-02"],
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": "high" },
            "metadata": { "user_id": "the person's account" },
            "speed": "fast",
        }),
        system: json!([{ "type": "text", "text": "You are Claude Code." }]),
        tools: json!([{ "name": "Bash", "input_schema": { "type": "object" } }]),
        messages: vec![
            json!({ "role": "user", "content": "Add a dish" }),
            json!({ "role": "assistant", "content": [
                { "type": "thinking", "thinking": "", "signature": "c2lnbmVk" },
                { "type": "tool_use", "id": "c1", "name": "Bash", "input": { "command": "ls" } },
            ] }),
            json!({ "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "c1", "content": "menu" },
            ] }),
        ],
        max_output_tokens: Some(32_000),
    }
}

fn asked(server: &StandIn) -> Result<grace_core::bisect::Reply, Trouble> {
    let replay = providers::replay(&provider(server, Kind::Anthropic), &request()).unwrap();
    providers::send_replay(&replay, Some(&Key::new(KEY).unwrap()), &|| false)
}

fn says(event: &str) -> Reply {
    let start = r#"{"type":"message_start","message":{"usage":{"input_tokens":5}}}"#;
    Reply::parts(vec![format!("data: {start}\n\ndata: {event}\n\n")])
}

#[test]
fn sends_the_request_as_it_was_to_the_same_model() {
    let server = StandIn::new(|_| claude_calls(&[], (1, 1)));
    let replay = providers::replay(&provider(&server, Kind::Anthropic), &request()).unwrap();
    let Replay {
        to, betas, body, ..
    } = &replay;
    assert_eq!(*to, format!("{}/v1/messages", server.url()));
    assert_eq!(betas, "one-2026-01-01,two-2026-02-02");
    let key = Key::new(KEY).unwrap();
    providers::send_replay(&replay, Some(&key), &|| false).unwrap();

    let sent = server.asked();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].what, "POST /v1/messages");
    assert_eq!(&sent[0].body, body, "exactly what was prepared");
    let headers = &sent[0].headers;
    assert!(headers.contains("anthropic-beta: one-2026-01-01,two-2026-02-02"));
    assert!(headers.contains(&format!("x-api-key: {KEY}")));
    assert!(!body.contains(KEY));
    // Without what names the person, and what only makes it dearer.
    let was = request();
    assert_eq!(
        serde_json::from_str::<Value>(body).unwrap(),
        json!({
            "model": "claude-opus-5-6",
            "thinking": { "type": "adaptive" },
            "output_config": { "effort": "high" },
            "system": was.system, "tools": was.tools, "messages": was.messages,
            "max_tokens": 32_000, "stream": true,
        })
    );
}

#[test]
fn what_was_marked_to_be_kept_there_isnt_marked_again() {
    let server = StandIn::new(|_| claude_calls(&[], (1, 1)));
    let plain = providers::replay(&provider(&server, Kind::Anthropic), &request()).unwrap();
    let mut marked = request();
    let mark = json!({ "type": "ephemeral", "ttl": "1h" });
    marked.params["cache_control"] = mark.clone();
    marked.system[0]["cache_control"] = mark.clone();
    marked.tools[0]["cache_control"] = mark.clone();
    marked.messages[2]["content"][0]["cache_control"] = mark;
    let replay = providers::replay(&provider(&server, Kind::Anthropic), &marked).unwrap();
    let body = |replay: &Replay| serde_json::from_str::<Value>(&replay.body).unwrap();
    assert_eq!(body(&replay), body(&plain));
}

#[test]
fn gives_back_every_call_by_its_name_and_what_it_took() {
    let calls = [
        ("Read", json!({ "file_path": "/home/test/é.md" })),
        ("Bash", json!({ "command": "npm install" })),
    ];
    let server = StandIn::new(move |_| {
        let mut reply = claude_calls(&calls, (100, 40));
        reply.parts[0] = reply.parts[0].replace(
            r#""input_tokens":100"#,
            r#""input_tokens":100,"cache_creation_input_tokens":20,"cache_read_input_tokens":3"#,
        );
        reply
    });
    let reply = asked(&server).unwrap();
    let names: Vec<_> = reply.calls.iter().map(|call| call.name.as_str()).collect();
    assert_eq!(names, ["Read", "Bash"]);
    assert_eq!(reply.calls[0].input["file_path"], "/home/test/é.md");
    assert_eq!(reply.calls[1].input["command"], "npm install");
    let usage = Usage {
        input_tokens: 123,
        output_tokens: 40,
    };
    assert_eq!(reply.usage, usage);
}

#[test]
fn an_answer_that_only_says_something_has_no_calls() {
    let server = StandIn::new(|_| claude_calls(&[], (1, 1)));
    assert_eq!(asked(&server).unwrap().calls, []);
}

#[test]
fn an_answer_that_isnt_whole_cant_be_judged() {
    let whole = claude_calls(&[("Bash", json!({ "command": "ls" }))], (1, 1));
    let text = whole.parts.concat();
    let replaced = |from: &str, to: &str| {
        assert!(text.contains(from), "{from}");
        text.replace(from, to)
    };
    for (body, what) in [
        (replaced("tool_use\"}", "max_tokens\"}"), "too long"),
        (replaced("tool_use\"}", "something_new\"}"), "unknown end"),
        (replaced("message_stop", "ping"), "no end"),
        (replaced("message_delta", "ping"), "no reason"),
        (replaced("ls", "ls\\\""), "broken input"),
    ] {
        let server = StandIn::new(move |_| Reply::ok(body.clone()));
        assert!(asked(&server).is_err(), "{what}");
    }
    let refuses = StandIn::new(|_| {
        says(r#"{"type":"message_delta","delta":{"stop_reason":"refusal"},"usage":{}}"#)
    });
    assert_eq!(asked(&refuses), Err(Trouble::Declined));
    let busy = StandIn::new(|_| {
        says(r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#)
    });
    assert_eq!(asked(&busy), Err(Trouble::Other("Overloaded".into())));
}

#[test]
fn stopping_hangs_up() {
    let server = StandIn::new(|_| claude_calls(&[], (1, 1)));
    let replay = providers::replay(&provider(&server, Kind::Anthropic), &request()).unwrap();
    let stopped = providers::send_replay(&replay, None, &|| true);
    assert_eq!(stopped, Err(Trouble::Stopped));
    assert!(server.asked().is_empty(), "stopped before it was sent");
}

#[test]
fn a_key_that_the_provider_repeats_isnt_passed_on() {
    let error = json!({ "error": { "message": format!("bad request with {KEY}") } });
    let server = StandIn::new(move |_| Reply::error(400, &error.to_string()));
    let trouble = asked(&server).unwrap_err();
    assert!(!format!("{trouble:?}").contains(KEY));
}

#[test]
fn only_anthropic_can_be_asked_again() {
    let server = StandIn::new(|_| claude_calls(&[], (1, 1)));
    for kind in [Kind::OpenAi, Kind::Ollama] {
        assert!(providers::replay(&provider(&server, kind), &request()).is_err());
    }
}

/// Nothing an AI asks for in a replay may run, here or there.
#[test]
fn a_request_whose_tools_run_at_the_provider_isnt_sent() {
    let server = StandIn::new(|_| claude_calls(&[], (1, 1)));
    let provider = provider(&server, Kind::Anthropic);
    for kind in [
        "web_search_20260318",
        "web_fetch_20260318",
        "code_execution_20260521",
        "advisor_20260301",
        "mcp_toolset",
        "something_new",
    ] {
        let mut request = request();
        request.tools = json!([{ "type": kind, "name": "x" }]);
        let refused = providers::replay(&provider, &request).err().unwrap();
        assert!(refused.to_string().contains("Anthropic"), "{kind}");
    }
    let mut with_servers = request();
    with_servers.params["mcp_servers"] = json!([{ "url": "https://example.com" }]);
    assert!(providers::replay(&provider, &with_servers).is_err());
    // These run on the person's computer, or only look through the tools.
    for kind in ["custom", "bash_20250124", "tool_search_tool_regex_20251119"] {
        let mut request = request();
        request.tools = json!([{ "type": kind, "name": "x" }]);
        assert!(providers::replay(&provider, &request).is_ok(), "{kind}");
    }
}

#[test]
fn a_beta_that_isnt_a_name_isnt_sent() {
    let server = StandIn::new(|_| claude_calls(&[], (1, 1)));
    let mut request = request();
    request.params["betas"] = json!(["one\r\nx-api-key: other"]);
    assert!(providers::replay(&provider(&server, Kind::Anthropic), &request).is_err());
}
