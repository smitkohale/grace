//! A stand-in for an AI provider, on this computer. It answers what a test
//! tells it to and keeps every request, so tests can see what was sent.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct Asked {
    /// Such as `POST /v1/messages`.
    pub what: String,
    /// The headers as they came, one per line.
    pub headers: String,
    pub body: String,
}

/// What the stand-in answers with.
#[derive(Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: String,
    /// Sent one after the other.
    pub parts: Vec<String>,
    /// Close the connection before the end.
    pub cut: bool,
}

impl Reply {
    pub fn ok(body: impl Into<String>) -> Reply {
        Reply::parts(vec![body.into()])
    }

    pub fn parts(parts: Vec<String>) -> Reply {
        Reply {
            status: 200,
            headers: String::new(),
            parts,
            cut: false,
        }
    }

    pub fn error(status: u16, body: &str) -> Reply {
        Reply {
            status,
            ..Reply::ok(body)
        }
    }
}

pub struct StandIn {
    pub addr: SocketAddr,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl StandIn {
    pub fn new(answer: impl Fn(&Asked) -> Reply + Send + 'static) -> StandIn {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let Some(request) = read(&stream) else {
                    continue;
                };
                let reply = answer(&request);
                seen.lock().unwrap().push(request);
                // The asker may have hung up already.
                let _ = write(stream, &reply);
            }
        });
        StandIn { addr, asked }
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

fn read(stream: &TcpStream) -> Option<Asked> {
    let mut reader = BufReader::new(stream);
    let mut first = String::new();
    reader.read_line(&mut first).ok()?;
    let mut headers = String::new();
    let mut length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        if line.trim().is_empty() {
            break;
        }
        if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().ok()?;
        }
        headers.push_str(&line);
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let mut first = first.split(' ');
    Some(Asked {
        what: format!("{} {}", first.next()?, first.next()?),
        headers,
        body: String::from_utf8(body).ok()?,
    })
}

fn write(mut stream: TcpStream, reply: &Reply) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {} Reply\r\n{}connection: close\r\ntransfer-encoding: chunked\r\n\r\n",
        reply.status, reply.headers
    )?;
    for part in reply.parts.iter().filter(|part| !part.is_empty()) {
        write!(stream, "{:x}\r\n{part}\r\n", part.len())?;
        stream.flush()?;
    }
    if !reply.cut {
        write!(stream, "0\r\n\r\n")?;
    }
    stream.flush()
}

/// A stand-in Ollama with one model that runs here and one that doesn't.
/// `answer` makes what the model says from the request's body.
pub fn ollama(answer: impl Fn(&str) -> Reply + Send + 'static) -> StandIn {
    StandIn::new(move |asked| match asked.what.as_str() {
        "GET /api/tags" => Reply::ok(
            r#"{"models":[{"name":"small:2b","size":2700000000},{"name":"big:cloud","size":300,"remote_model":"big","remote_host":"https://ollama.com:443"}]}"#,
        ),
        "POST /api/show" if asked.body.contains("big:cloud") => Reply::ok(
            r#"{"capabilities":["completion","tools"],"remote_host":"https://ollama.com:443"}"#,
        ),
        "POST /api/show" if asked.body.contains("small:2b") => Reply::ok(
            r#"{"capabilities":["completion","tools","thinking"],"thinking":{"values":[true,false]}}"#,
        ),
        "POST /api/chat" => answer(&asked.body),
        _ => Reply::error(404, r#"{"error":"model not found"}"#),
    })
}

/// What Ollama sends when a model says these pieces.
pub fn ollama_says(pieces: &[&str]) -> Reply {
    let mut parts: Vec<String> = pieces
        .iter()
        .map(|piece| {
            let piece = serde_json::json!({ "message": { "role": "assistant", "content": piece }, "done": false });
            format!("{piece}\n")
        })
        .collect();
    parts.push("{\"message\":{\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\"}\n".into());
    Reply::parts(parts)
}

/// What Anthropic sends when a model ends with these tool calls, each a name
/// and its input. It read `tokens.0` tokens and wrote `tokens.1`.
pub fn claude_calls(calls: &[(&str, serde_json::Value)], tokens: (u64, u64)) -> Reply {
    let event = |event: serde_json::Value| format!("data: {event}\n\n");
    let mut parts = vec![event(serde_json::json!({
        "type": "message_start",
        "message": { "usage": { "input_tokens": tokens.0, "output_tokens": 1 } },
    }))];
    for (index, (name, input)) in calls.iter().enumerate() {
        parts.push(event(serde_json::json!({
            "type": "content_block_start", "index": index,
            "content_block": { "type": "tool_use", "id": "c", "name": name, "input": {} },
        })));
        // In two halves, as real ones come in pieces.
        let input = input.to_string();
        let half = (0..=input.len() / 2)
            .rev()
            .find(|at| input.is_char_boundary(*at))
            .unwrap_or(0);
        for part in [&input[..half], &input[half..]] {
            parts.push(event(serde_json::json!({
                "type": "content_block_delta", "index": index,
                "delta": { "type": "input_json_delta", "partial_json": part },
            })));
        }
    }
    let why = if calls.is_empty() {
        "end_turn"
    } else {
        "tool_use"
    };
    parts.push(event(serde_json::json!({
        "type": "message_delta", "delta": { "stop_reason": why },
        "usage": { "output_tokens": tokens.1 },
    })));
    parts.push(event(serde_json::json!({ "type": "message_stop" })));
    Reply::parts(parts)
}
