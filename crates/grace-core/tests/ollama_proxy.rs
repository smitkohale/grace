//! The Ollama proxy (spec §8.7), against a stand-in for Ollama. No test needs
//! Ollama or a model.

use grace_core::Redactor;
use grace_core::ollama_proxy::{
    self, Fit, Options, Proxy, Seen, Sink, Unchecked, Window, WindowSource,
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PAGE: &str = "http://tauri.localhost";
const WAIT: Duration = Duration::from_secs(20);
const LOCAL: [u8; 4] = [127, 0, 0, 1];

/// One request as the stand-in got it, byte for byte.
#[derive(Debug, Clone)]
struct Got {
    head: String,
    body: Vec<u8>,
}

/// Answers one request. It gets the connection, to answer as it likes.
type Answer = dyn Fn(&Got, &mut TcpStream) + Send + Sync;

/// A stand-in for Ollama.
struct Ollama {
    addr: SocketAddr,
    got: Arc<Mutex<Vec<Got>>>,
}

impl Ollama {
    /// `show` and `ps` are what it says about its models. `answer` has the rest.
    fn start(
        show: Value,
        ps: Value,
        answer: impl Fn(&Got, &mut TcpStream) + Send + Sync + 'static,
    ) -> Ollama {
        let listener = TcpListener::bind(SocketAddr::from((LOCAL, 0))).unwrap();
        let addr = listener.local_addr().unwrap();
        let got = Arc::new(Mutex::new(Vec::new()));
        let (log, answer) = (got.clone(), Arc::new(answer) as Arc<Answer>);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (log, answer) = (log.clone(), answer.clone());
                let (show, ps) = (show.clone(), ps.clone());
                std::thread::spawn(move || {
                    let mut stream = stream.unwrap();
                    let Some(request) = read_request(&stream) else {
                        return;
                    };
                    let asks = |path: &str| request.head.contains(&format!(" {path} HTTP/1."));
                    if asks("/api/show") {
                        reply(&mut stream, &show.to_string());
                    } else if asks("/api/ps") {
                        reply(&mut stream, &ps.to_string());
                    } else {
                        log.lock().unwrap().push(request.clone());
                        answer(&request, &mut stream);
                    }
                });
            }
        });
        Ollama { addr, got }
    }

    fn plain() -> Ollama {
        Ollama::start(json!({}), json!({}), |_, stream| reply(stream, "{}"))
    }

    fn requests(&self) -> Vec<Got> {
        self.got.lock().unwrap().clone()
    }
}

fn reply(stream: &mut TcpStream, body: &str) {
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Made-By: stand-in\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    );
}

/// A whole request, with a chunked body left as it is. `None` when nothing
/// more comes than the connection.
fn read_request(stream: &TcpStream) -> Option<Got> {
    let mut reader = BufReader::new(stream);
    let mut head = String::new();
    while !head.ends_with("\r\n\r\n") {
        if reader.read_line(&mut head).ok()? == 0 {
            return None;
        }
    }
    let lower = head.to_lowercase();
    let mut body = Vec::new();
    if lower.contains("transfer-encoding: chunked") {
        while !body.ends_with(b"0\r\n\r\n") {
            if reader.read_until(b'\n', &mut body).ok()? == 0 {
                return None;
            }
        }
    } else if let Some((_, rest)) = lower.split_once("content-length: ") {
        let length: usize = rest.lines().next()?.parse().ok()?;
        body.resize(length, 0);
        reader.read_exact(&mut body).ok()?;
    }
    Some(Got { head, body })
}

struct Keeps(Mutex<Sender<Result<Seen, Unchecked>>>);

impl Sink for Keeps {
    fn request(&self, seen: Seen) {
        let _ = self.0.lock().unwrap().send(Ok(seen));
    }

    fn unchecked(&self, _path: &str, why: Unchecked) {
        let _ = self.0.lock().unwrap().send(Err(why));
    }
}

struct Running {
    proxy: Proxy,
    seen: Receiver<Result<Seen, Unchecked>>,
}

fn options(ollama: SocketAddr) -> Options {
    Options {
        listen: SocketAddr::from((LOCAL, 0)),
        ollama,
        allowed_origins: vec![PAGE.into()],
        redactor: Redactor::default(),
    }
}

fn run(ollama: &Ollama) -> Running {
    let (sender, seen) = channel();
    let sink = Arc::new(Keeps(Mutex::new(sender)));
    let proxy = ollama_proxy::start(options(ollama.addr), sink).unwrap();
    Running { proxy, seen }
}

impl Running {
    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(self.proxy.addr()).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        stream
    }

    /// Sends these bytes and returns the whole answer.
    fn send(&self, request: &str) -> String {
        let mut stream = self.connect();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        String::from_utf8(answer).unwrap()
    }

    fn get(&self, headers: &str) -> String {
        let addr = self.proxy.addr();
        self.send(&format!(
            "GET /api/tags HTTP/1.1\r\nHost: {addr}\r\n{headers}\r\n"
        ))
    }

    fn post(&self, path: &str, body: &Value) -> String {
        self.send(&self.posted(path, &body.to_string()))
    }

    fn posted(&self, path: &str, body: &str) -> String {
        let (addr, length) = (self.proxy.addr(), body.len());
        format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {length}\r\n\r\n{body}")
    }

    fn seen(&self) -> Seen {
        self.seen.recv_timeout(WAIT).unwrap().unwrap()
    }
}

fn status(answer: &str) -> &str {
    answer.split(' ').nth(1).unwrap_or_default()
}

// ----- passing on -----

#[test]
fn a_request_and_its_answer_go_through_unchanged() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let addr = running.proxy.addr();
    // The spaces and the order are the app's own.
    let body = "{\"stream\" : false,  \"model\":\"m\", \"prompt\":\"caf\u{e9}\"}";
    let answer = running.send(&format!(
        "POST /api/generate?a=%20b HTTP/1.1\r\nHost: {addr}\r\nauthorization: Bearer abc\r\nX-Odd:  two  spaces\r\nConnection: keep-alive\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    ));
    let got = ollama.requests().remove(0);
    assert_eq!(
        got.head,
        format!(
            "POST /api/generate?a=%20b HTTP/1.1\r\nHost: {addr}\r\nauthorization: Bearer abc\r\nX-Odd:  two  spaces\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
    );
    assert_eq!(got.body, body.as_bytes());
    assert_eq!(
        answer,
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Made-By: stand-in\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}"
    );
}

#[test]
fn an_answer_streams_as_it_comes() {
    let (go_on, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let ollama = Ollama::start(json!({}), json!({}), move |_, stream| {
        let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
        stream.write_all(head.as_bytes()).unwrap();
        stream.write_all(b"5\r\nfirst\r\n").unwrap();
        // The second part waits until the app has the first.
        wait.lock().unwrap().recv_timeout(WAIT).unwrap();
        stream.write_all(b"6\r\nsecond\r\n0\r\n\r\n").unwrap();
    });
    let running = run(&ollama);
    let mut stream = running.connect();
    let request = running.posted("/api/chat", r#"{"model":"m","messages":[]}"#);
    stream.write_all(request.as_bytes()).unwrap();
    let mut answer = Vec::new();
    while !answer.ends_with(b"5\r\nfirst\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).unwrap();
        answer.push(byte[0]);
    }
    go_on.send(()).unwrap();
    let mut rest = String::new();
    stream.read_to_string(&mut rest).unwrap();
    assert_eq!(rest, "6\r\nsecond\r\n0\r\n\r\n");
}

#[test]
fn a_chunked_request_goes_through_and_is_read() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let addr = running.proxy.addr();
    let chunks = "10;note=x\r\n{\"model\":\"m\",\"pr\r\nE\r\nompt\":\"hello\"}\r\n0\r\n\r\n";
    let answer = running.send(&format!(
        "POST /api/generate HTTP/1.1\r\nHost: {addr}\r\nTransfer-Encoding: chunked\r\n\r\n{chunks}"
    ));
    assert_eq!(status(&answer), "200");
    assert_eq!(ollama.requests()[0].body, chunks.as_bytes());
    assert_eq!(running.seen().messages[0].text, "hello");
}

#[test]
fn an_app_that_asks_before_it_sends_is_told_to_go_on() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let addr = running.proxy.addr();
    let mut stream = running.connect();
    let head = format!(
        "POST /api/show2 HTTP/1.1\r\nHost: {addr}\r\nExpect: 100-continue\r\nContent-Length: 2\r\n\r\n"
    );
    stream.write_all(head.as_bytes()).unwrap();
    let mut go_on = [0; 25];
    stream.read_exact(&mut go_on).unwrap();
    assert_eq!(&go_on, b"HTTP/1.1 100 Continue\r\n\r\n");
    stream.write_all(b"{}").unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    assert_eq!(status(&answer), "200");
    assert!(!ollama.requests()[0].head.contains("Expect"));
}

#[test]
fn when_the_app_hangs_up_ollama_is_told() {
    let (started, has_started) = channel::<()>();
    let (hung_up, has_hung_up) = channel::<bool>();
    let (started, hung_up) = (Mutex::new(started), Mutex::new(hung_up));
    let ollama = Ollama::start(json!({}), json!({}), move |_, stream| {
        // A model that thinks for a long time and says nothing.
        started.lock().unwrap().send(()).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        let gone = match stream.read(&mut [0]) {
            Ok(read) => read == 0,
            Err(err) => err.kind() == ErrorKind::ConnectionReset,
        };
        hung_up.lock().unwrap().send(gone).unwrap();
    });
    let running = run(&ollama);
    let mut stream = running.connect();
    let request = running.posted("/api/chat", r#"{"model":"m","messages":[]}"#);
    stream.write_all(request.as_bytes()).unwrap();
    has_started.recv_timeout(WAIT).unwrap();
    stream.shutdown(Shutdown::Both).unwrap();
    drop(stream);
    assert!(has_hung_up.recv_timeout(WAIT).unwrap());
}

#[test]
fn without_ollama_the_app_is_told_why() {
    // Nothing listens on this port.
    let nobody = SocketAddr::from((LOCAL, 9));
    let (sender, _seen) = channel();
    let sink = Arc::new(Keeps(Mutex::new(sender)));
    let proxy = ollama_proxy::start(options(nobody), sink).unwrap();
    let running = Running {
        proxy,
        seen: channel().1,
    };
    let answer = running.get("");
    assert_eq!(status(&answer), "502");
    assert!(answer.contains("Is Ollama running?"), "{answer}");
}

#[test]
fn it_stops_when_told() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let addr = running.proxy.addr();
    running.proxy.stop();
    // The address is free again.
    TcpListener::bind(addr).unwrap();
}

// ----- who may use it -----

#[test]
fn it_never_leaves_this_computer() {
    let sink = || Arc::new(Keeps(Mutex::new(channel().0)));
    let refused = |options: Options| {
        let error = ollama_proxy::start(options, sink()).err().unwrap();
        assert!(error.to_string().contains("this computer"), "{error}");
    };
    let here = SocketAddr::from((LOCAL, 11434));
    let elsewhere = SocketAddr::from(([192, 0, 2, 1], 11434));
    let everywhere = SocketAddr::from(([0, 0, 0, 0], 0));
    refused(options(elsewhere));
    refused(Options {
        listen: everywhere,
        ..options(here)
    });
    // Nor does it talk to itself.
    let itself = Options {
        listen: here,
        ..options(here)
    };
    assert!(ollama_proxy::start(itself, sink()).is_err());
    assert_eq!(ollama_proxy::LISTEN.to_string(), "127.0.0.1:11435");
    assert_eq!(ollama_proxy::OLLAMA.to_string(), "127.0.0.1:11434");
}

#[test]
fn a_web_page_it_does_not_know_is_refused() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    for headers in [
        "Origin: https://example.com\r\n",
        "Origin: null\r\n",
        "Origin: http://localhost:3000\r\n",
        "Sec-Fetch-Site: cross-site\r\n",
        "Sec-Fetch-Site: same-site\r\n",
        "Origin: http://tauri.localhost\r\nOrigin: https://example.com\r\n",
    ] {
        let answer = running.get(headers);
        assert_eq!(status(&answer), "403", "{headers}");
        assert!(
            !answer.to_lowercase().contains("access-control"),
            "{answer}"
        );
    }
    assert!(ollama.requests().is_empty());
    for headers in [
        "",
        "Origin: http://tauri.localhost\r\nSec-Fetch-Site: cross-site\r\n",
        "Sec-Fetch-Site: none\r\n",
    ] {
        assert_eq!(status(&running.get(headers)), "200", "{headers}");
    }
}

#[test]
fn a_refused_page_gets_its_answer_after_a_large_request() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let (addr, body) = (running.proxy.addr(), "x".repeat(300_000));
    let answer = running.send(&format!(
        "POST /api/chat HTTP/1.1\r\nHost: {addr}\r\nOrigin: https://example.com\r\nContent-Length: 300000\r\n\r\n{body}"
    ));
    assert_eq!(status(&answer), "403");
}

#[test]
fn another_host_name_is_refused() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    for host in [
        "Host: example.com\r\n",
        "Host: 127.0.0.1.example.com\r\n",
        "Host: 192.0.2.1:11435\r\n",
        "Host: localhost\r\nHost: example.com\r\n",
        "",
    ] {
        let answer = running.send(&format!("GET /api/tags HTTP/1.1\r\n{host}\r\n"));
        assert_eq!(status(&answer), "403", "{host}");
    }
    for host in ["localhost:11435", "127.0.0.1", "[::1]:11435", "LOCALHOST"] {
        let answer = running.send(&format!("GET /api/tags HTTP/1.1\r\nHost: {host}\r\n\r\n"));
        assert_eq!(status(&answer), "200", "{host}");
    }
}

#[test]
fn a_request_that_could_be_read_two_ways_is_refused() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    for (line, headers) in [
        ("GET http://example.com/ HTTP/1.1", ""),
        ("CONNECT example.com:443 HTTP/1.1", ""),
        ("GET /", ""),
        (
            "POST / HTTP/1.1",
            "Content-Length: 1\r\nContent-Length: 2\r\n",
        ),
        ("POST / HTTP/1.1", "Content-Length: +1\r\n"),
        (
            "POST / HTTP/1.1",
            "Content-Length: 1\r\nTransfer-Encoding: chunked\r\n",
        ),
        ("POST / HTTP/1.1", "Transfer-Encoding: gzip\r\n"),
        ("GET / HTTP/1.1", "X-A: 1\r\n folded\r\n"),
        ("GET / HTTP/1.1", "X-A : 1\r\n"),
    ] {
        let answer = running.send(&format!("{line}\r\nHost: localhost\r\n{headers}\r\n"));
        assert_eq!(status(&answer), "400", "{line} {headers}");
    }
    let long = format!("X-Long: {}\r\n", "x".repeat(70_000));
    assert_eq!(status(&running.get(&long)), "400");
    assert!(ollama.requests().is_empty());
}

// ----- what it sees -----

fn long_chat() -> Value {
    json!({ "model": "moss", "messages": [
        { "role": "user", "content": format!("- [R1] Never print sk-ant-api03-AbCdEf0123456789AbCdEf0123456789.\n{}", "leaf ".repeat(5000)) },
        { "role": "user", "content": "Go on." },
    ] })
}

#[test]
fn rules_cut_by_the_models_own_window_are_reported() {
    let show = json!({
        "parameters": "num_ctx 2048",
        "model_info": { "llama.context_length": 8192 }
    });
    let ollama = Ollama::start(show, json!({}), |_, stream| reply(stream, "{}"));
    let running = run(&ollama);
    running.post("/api/chat", &long_chat());
    let seen = running.seen();
    assert_eq!(seen.path, "/api/chat");
    assert_eq!(seen.model, "moss");
    assert_eq!(
        seen.window,
        Some(Window {
            tokens: 2048,
            source: WindowSource::Model
        })
    );
    assert_eq!(seen.fit, Fit::TooLong);
    assert_eq!(seen.rules_at_risk[0].id, "R1");
    assert!(seen.warning().unwrap().contains("R1"));
    assert!(!format!("{seen:?}").contains("sk-ant"), "{seen:?}");
}

#[test]
fn without_a_set_window_it_is_what_the_loaded_model_got() {
    let ps = json!({ "models": [
        { "name": "other:latest", "context_length": 1 },
        { "name": "moss:latest", "model": "moss:latest", "context_length": 4096 },
    ] });
    let ollama = Ollama::start(json!({}), ps, |_, stream| reply(stream, "{}"));
    let running = run(&ollama);
    running.post("/v1/chat/completions", &long_chat());
    let seen = running.seen();
    assert_eq!(
        seen.window,
        Some(Window {
            tokens: 4096,
            source: WindowSource::Loaded
        })
    );
    assert_eq!(seen.fit, Fit::TooLong);
}

#[test]
fn a_request_it_cannot_read_still_goes_through() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let answer = running.send(&running.posted("/api/chat", "not json"));
    assert_eq!(status(&answer), "200");
    let why = running.seen.recv_timeout(WAIT).unwrap();
    assert_eq!(why, Err(Unchecked::NotUnderstood));

    // Passing on something else than a question tells the sink nothing.
    running.post("/api/show2", &json!({ "model": "m" }));
    assert!(running.seen.try_recv().is_err());
}

#[test]
fn a_request_too_large_to_read_still_goes_through_whole() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let body = "x".repeat(33 * 1024 * 1024);
    let answer = running.send(&running.posted("/api/chat", &body));
    assert_eq!(status(&answer), "200");
    assert_eq!(ollama.requests()[0].body.len(), body.len());
    let why = running.seen.recv_timeout(WAIT).unwrap();
    assert_eq!(why, Err(Unchecked::TooLarge));
}

#[test]
fn too_many_requests_at_once_are_told_to_wait() {
    let ollama = Ollama::plain();
    let running = run(&ollama);
    let open: Vec<TcpStream> = (0..64).map(|_| running.connect()).collect();
    let mut answer = String::new();
    running.connect().read_to_string(&mut answer).unwrap();
    assert_eq!(status(&answer), "503");
    drop(open);
}

#[test]
fn a_sink_that_crashes_does_not_touch_the_answer() {
    struct Crashes;
    impl Sink for Crashes {
        fn request(&self, _seen: Seen) {
            panic!("made up");
        }
    }
    let ollama = Ollama::plain();
    let proxy = ollama_proxy::start(options(ollama.addr), Arc::new(Crashes)).unwrap();
    let running = Running {
        proxy,
        seen: channel().1,
    };
    for _ in 0..2 {
        assert_eq!(status(&running.post("/api/chat", &long_chat())), "200");
    }
}
