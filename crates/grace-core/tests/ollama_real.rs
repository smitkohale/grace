//! Grace's Ollama proxy against a real Ollama. Ignored, because it needs one
//! with a small model: `.github/workflows/ollama-real.yml` runs it. What it
//! found is in `docs/plans/ollama-real-try.md`.
//!
//! By hand, with an Ollama that has the model (nothing goes to its cloud, but
//! the web search test lets Ollama try, so cut the network first):
//! `GRACE_REAL_MODEL=qwen3:0.6b cargo test -p grace-core --test ollama_real -- --ignored --nocapture --test-threads=1`

use grace_core::Redactor;
use grace_core::ollama_proxy::{
    self, Fit, Leave, OLLAMA, Options, Proxy, Seen, Sink, WindowSource,
};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(150);
/// Small, so that a chat is soon too long for it.
const WINDOW: usize = 2048;
const R1: &str = "- [R1] Use pnpm, never npm.";
const R2: &str = "- [R2] Water the ferns on Mondays.";

fn model() -> String {
    std::env::var("GRACE_REAL_MODEL").expect("GRACE_REAL_MODEL names a model Ollama has")
}

fn ollama() -> SocketAddr {
    let addr = std::env::var("GRACE_OLLAMA_ADDR").ok();
    addr.map_or(OLLAMA, |addr| addr.parse().unwrap())
}

struct Keeps {
    seen: Mutex<Sender<Seen>>,
    asked: Mutex<Vec<String>>,
}

impl Sink for Keeps {
    fn request(&self, seen: Seen) {
        let _ = self.seen.lock().unwrap().send(seen);
    }

    fn may_leave(&self, model: &str) -> Leave {
        self.asked.lock().unwrap().push(model.into());
        Leave::No
    }
}

struct Grace {
    proxy: Proxy,
    seen: Receiver<Seen>,
    sink: Arc<Keeps>,
}

fn grace() -> Grace {
    let (sender, seen) = channel();
    let sink = Arc::new(Keeps {
        seen: Mutex::new(sender),
        asked: Mutex::default(),
    });
    let options = Options {
        listen: SocketAddr::from(([127, 0, 0, 1], 0)),
        ollama: ollama(),
        allowed_origins: Vec::new(),
        redactor: Redactor::default(),
        patience: Duration::from_secs(2),
    };
    let proxy = ollama_proxy::start(options, sink.clone()).unwrap();
    Grace { proxy, seen, sink }
}

fn send(to: SocketAddr, path: &str, body: &Value) -> TcpStream {
    let mut stream = TcpStream::connect(to).unwrap();
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let body = body.to_string();
    let length = body.len();
    // Version 1.0, so that the answer isn't in chunks.
    write!(
        stream,
        "POST {path} HTTP/1.0\r\nHost: {to}\r\nContent-Type: application/json\r\nContent-Length: {length}\r\n\r\n{body}"
    )
    .unwrap();
    stream
}

/// The status, and the body as text.
fn post(to: SocketAddr, path: &str, body: &Value) -> (u16, String) {
    let mut answer = String::new();
    send(to, path, body).read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").expect("an answer");
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, body.to_string())
}

fn chat(messages: &Value, window: usize) -> Value {
    json!({
        "model": model(),
        "messages": messages,
        "stream": false,
        "think": false,
        "options": { "num_ctx": window, "num_predict": 1, "temperature": 0 },
    })
}

fn said(role: &str, text: impl Into<String>) -> Value {
    json!({ "role": role, "content": text.into() })
}

/// Words that a model doesn't have as one long token.
fn filler(count: usize, from: usize) -> String {
    let some = [
        "the", "fern", "needs", "a", "little", "water", "and", "light",
    ];
    let words = (0..count).map(|at| some[(at + from) % some.len()]);
    words.collect::<Vec<_>>().join(" ")
}

/// Ten turns after `first`, each of some 300 words.
fn long_chat(first: Vec<Value>) -> Value {
    let mut all = first;
    for turn in 0..10 {
        all.push(said("user", format!("Turn{turn}. {}", filler(300, turn))));
        all.push(said("assistant", format!("Reply{turn}.")));
    }
    all.push(said("user", "What now?"));
    Value::from(all)
}

/// The prompt Ollama makes of a chat, as it says itself.
fn rendered(body: &Value) -> String {
    let mut body = body.clone();
    body["_debug_render_only"] = json!(true);
    let (status, answer) = post(ollama(), "/api/chat", &body);
    assert_eq!(status, 200, "{answer}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let prompt = answer["_debug_info"]["rendered_template"].as_str();
    prompt.expect("Ollama shows its prompt").to_string()
}

/// Sends a chat through Grace. Gives her report and Ollama's count of the
/// tokens the model read.
fn through(grace: &Grace, body: &Value) -> (Seen, usize) {
    let (status, answer) = post(grace.proxy.addr(), "/api/chat", body);
    assert_eq!(status, 200, "{answer}");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    let count = answer["prompt_eval_count"].as_u64().expect("a count") as usize;
    (grace.seen.recv_timeout(WAIT).unwrap(), count)
}

fn at_risk(seen: &Seen) -> Vec<(&str, bool)> {
    let rules = seen.rules_at_risk.iter();
    rules.map(|rule| (rule.id.as_str(), rule.certain)).collect()
}

fn loaded_window() -> usize {
    let mut answer = String::new();
    let mut stream = TcpStream::connect(ollama()).unwrap();
    write!(stream, "GET /api/ps HTTP/1.0\r\nHost: {}\r\n\r\n", ollama()).unwrap();
    stream.read_to_string(&mut answer).unwrap();
    let body: Value = serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap();
    println!("ollama ps: {body}");
    body["models"][0]["context_length"].as_u64().unwrap() as usize
}

#[test]
#[ignore = "needs a real Ollama"]
fn rules_in_the_first_message_of_a_long_chat_are_gone_as_grace_says() {
    let grace = grace();
    let messages = long_chat(vec![said("user", format!("My rules:\n{R1}\n{R2}"))]);
    let body = chat(&messages, WINDOW);
    let prompt = rendered(&body);
    let turns: Vec<usize> = (0..10)
        .filter(|turn| prompt.contains(&format!("Turn{turn}.")))
        .collect();
    let (seen, count) = through(&grace, &body);
    let (_, whole) = through(&grace, &chat(&messages, 16 * 1024));
    println!(
        "first message: Ollama kept turns {turns:?}, {count} of {whole} tokens; R1 is there: {}; Grace: {seen:#?}",
        prompt.contains(R1)
    );
    assert!(!prompt.contains("[R1]") && !prompt.contains("[R2]"));
    assert!(turns.contains(&9) && !turns.contains(&0));
    assert!(count <= WINDOW && WINDOW < whole);
    assert_eq!(seen.fit, Fit::TooLong);
    assert_eq!(at_risk(&seen), [("R1", true), ("R2", true)]);
    assert!(seen.size.low <= whole && whole <= seen.size.high, "{whole}");
    let window = seen.window.unwrap();
    assert_eq!(
        (window.tokens, window.source),
        (WINDOW, WindowSource::Request)
    );
}

#[test]
#[ignore = "needs a real Ollama"]
fn rules_in_the_system_message_of_a_long_chat_stay_as_grace_says() {
    let grace = grace();
    let messages = long_chat(vec![said("system", format!("My rules:\n{R1}\n{R2}"))]);
    let body = chat(&messages, WINDOW);
    let prompt = rendered(&body);
    let (seen, count) = through(&grace, &body);
    println!("system message: {count} tokens read; Grace: {seen:#?}");
    assert!(prompt.contains(R1) && prompt.contains(R2));
    assert!(!prompt.contains("Turn0."));
    assert!(count <= WINDOW);
    assert_eq!(seen.fit, Fit::TooLong);
    assert_eq!(at_risk(&seen), []);
}

/// The one guess that Ollama's code for chats doesn't answer: what goes when
/// the messages it always keeps are too long by themselves.
#[test]
#[ignore = "needs a real Ollama"]
fn a_system_message_too_long_by_itself_loses_its_front_as_grace_says() {
    let grace = grace();
    let system = format!("{R1}\n{}\n{R2}", filler(4000, 0));
    let body = chat(
        &json!([said("system", system), said("user", "What now?")]),
        WINDOW,
    );
    let (status, answer) = post(grace.proxy.addr(), "/api/chat", &body);
    let seen = grace.seen.recv_timeout(WAIT).unwrap();
    println!("system too long: {status} {answer}; Grace: {seen:#?}");
    assert_eq!(status, 200, "Ollama refuses it, and Grace says it cuts");
    let answer: Value = serde_json::from_str(&answer).unwrap();
    // Half the window, and the few tokens that Ollama always keeps in front.
    let count = answer["prompt_eval_count"].as_u64().unwrap() as usize;
    assert!((WINDOW / 2..=WINDOW / 2 + 8).contains(&count), "{count}");
    // R2 is at the very end, where her two guesses don't agree.
    assert_eq!(at_risk(&seen), [("R1", true), ("R2", false)]);

    // Which end went: a word that only one end has, and that the model can
    // only know from there. It's small, so this is shown and not checked.
    for (place, system) in [
        (
            "front",
            format!("The password is MANGO.\n{}", filler(4000, 0)),
        ),
        (
            "end",
            format!("{}\nThe password is MANGO.", filler(4000, 0)),
        ),
    ] {
        let ask = said(
            "user",
            "Answer with the password only. What is the password?",
        );
        let mut body = chat(&json!([said("system", system), ask]), WINDOW);
        body["options"]["num_predict"] = json!(12);
        let (_, answer) = post(ollama(), "/api/chat", &body);
        println!("password at the {place}: {answer}");
    }
}

#[test]
#[ignore = "needs a real Ollama"]
fn the_window_is_the_one_ollama_loaded() {
    let grace = grace();
    let messages = json!([said("user", "Hi")]);
    let (seen, _) = through(&grace, &chat(&messages, WINDOW));
    assert_eq!(loaded_window(), WINDOW);
    assert_eq!(seen.window.unwrap().tokens, WINDOW);

    // An app that doesn't say, on either kind of address.
    let mut body = chat(&messages, WINDOW);
    body["options"] = json!({ "num_predict": 1 });
    let (seen, _) = through(&grace, &body);
    println!("no num_ctx: {:?}", seen.window);
    assert_eq!(seen.window.unwrap().tokens, loaded_window());

    let body = json!({ "model": model(), "messages": messages, "max_tokens": 1 });
    let (status, answer) = post(grace.proxy.addr(), "/v1/chat/completions", &body);
    assert_eq!(status, 200, "{answer}");
    let seen = grace.seen.recv_timeout(WAIT).unwrap();
    assert_eq!(seen.window.unwrap().tokens, loaded_window());
}

#[test]
#[ignore = "needs a real Ollama"]
fn an_answer_streams_as_it_comes() {
    let grace = grace();
    let messages = json!([said("user", "Count from 1 to 40 in words.")]);
    for path in ["/api/chat", "/v1/chat/completions"] {
        let mut body = chat(&messages, WINDOW);
        body["stream"] = json!(true);
        body["max_tokens"] = json!(80);
        body["options"]["num_predict"] = json!(80);
        let mut stream = send(grace.proxy.addr(), path, &body);
        let (mut all, mut first, mut pieces) = (Vec::new(), None, 0);
        let mut buffer = [0; 16 * 1024];
        loop {
            let length = stream.read(&mut buffer).unwrap();
            if length == 0 {
                break;
            }
            all.extend_from_slice(&buffer[..length]);
            first.get_or_insert_with(Instant::now);
            pieces += 1;
        }
        let took = first.unwrap().elapsed();
        let text = String::from_utf8(all).unwrap();
        println!("{path}: {pieces} pieces over {took:?}");
        assert!(pieces > 20, "{text}");
        assert!(took > Duration::from_millis(20), "all at once: {took:?}");
        let end = ["\"done\":true", "data: [DONE]"];
        assert!(end.iter().any(|end| text.contains(end)), "{text}");
        grace.seen.recv_timeout(WAIT).unwrap();
    }
}

/// With one answer at a time (`OLLAMA_NUM_PARALLEL=1`), a short question has
/// to wait for a long answer that Ollama still works on.
#[test]
#[ignore = "needs a real Ollama"]
fn hanging_up_stops_ollama() {
    let grace = grace();
    let short = chat(&json!([said("user", "Hi")]), WINDOW);
    through(&grace, &short);
    for stream in [true, false] {
        let mut body = chat(
            &json!([said("user", "Write a very long story about a fern.")]),
            WINDOW,
        );
        body["stream"] = json!(stream);
        body["options"]["num_predict"] = json!(6000);
        // So that it can't end by itself.
        body["options"]["repeat_penalty"] = json!(1.5);
        body["options"]["stop"] = json!([]);
        let mut app = send(grace.proxy.addr(), "/api/chat", &body);
        if stream {
            app.read_exact(&mut [0; 400]).unwrap();
        } else {
            std::thread::sleep(Duration::from_secs(3));
            app.set_read_timeout(Some(Duration::from_millis(50)))
                .unwrap();
            assert!(app.read(&mut [0]).is_err(), "it was still writing");
        }
        drop(app);
        let started = Instant::now();
        post(ollama(), "/api/chat", &short);
        let waited = started.elapsed();
        println!("hung up (stream: {stream}): the next answer took {waited:?}");
        assert!(waited < Duration::from_secs(8), "{waited:?}");
    }
}

/// Ollama runs the search itself, with its own servers. There's no network
/// here, so its error shows that it tried.
#[test]
#[ignore = "needs a real Ollama, without a network"]
fn a_web_search_is_ollamas_own_only_where_grace_asks() {
    let grace = grace();
    let ask = "Use the web_search tool to find today's price of a fern in Oslo.";
    let schema = json!({ "type": "object", "properties": { "query": { "type": "string" } }, "required": ["query"] });
    let function = json!({ "type": "function", "function": { "name": "web_search", "description": "Searches the web", "parameters": schema } });
    let flat = json!({ "type": "function", "name": "web_search", "description": "Searches the web", "parameters": schema });
    let custom =
        json!({ "name": "web_search", "description": "Searches the web", "input_schema": schema });
    let builtin = json!({ "type": "web_search_20250305", "name": "web_search" });
    let messages = json!([said("user", ask)]);
    // Where, the tool, and whether Grace has to ask first.
    for (path, tool, hers) in [
        ("/v1/messages", &builtin, true),
        ("/v1/responses", &json!({ "type": "web_search" }), true),
        (
            "/v1/responses",
            &json!({ "type": "web_search_preview" }),
            true,
        ),
        ("/api/chat", &function, false),
        ("/v1/chat/completions", &function, false),
        ("/v1/responses", &flat, false),
        ("/v1/messages", &custom, false),
    ] {
        let mut body = json!({ "model": model(), "stream": false, "tools": [tool] });
        match path {
            "/v1/responses" => {
                body["input"] = json!(ask);
                body["max_output_tokens"] = json!(500);
            }
            "/api/chat" => {
                body["messages"] = messages.clone();
                body["options"] = json!({ "num_predict": 500, "temperature": 0 });
            }
            _ => {
                body["messages"] = messages.clone();
                body["max_tokens"] = json!(500);
            }
        }
        let (status, answer) = post(ollama(), path, &body);
        println!("web search, {path} {tool}\n  Ollama itself: {status} {answer}");
        grace.sink.asked.lock().unwrap().clear();
        let (status, _) = post(grace.proxy.addr(), path, &body);
        let asked = grace.sink.asked.lock().unwrap().clone();
        println!("  through Grace: {status}, she asked about {asked:?}");
        let wants: &[&str] = if hers { &["web search"] } else { &[] };
        assert_eq!(asked, wants, "{path} {tool}");
        assert_eq!(status == 403, hers, "{path} {tool}");
    }
}
