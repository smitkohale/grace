//! One request to one address. No redirects are followed, so a key never
//! goes anywhere but the address it was saved for.

use super::{Trouble, is_here};
use crate::{Redactor, one_line, truncate_chars};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::sync::OnceLock;
use std::time::Duration;
use ureq::{Agent, Body, http::Response};

/// A model on this computer first has to be read from disk, and then reads
/// the whole question, before its first word comes.
const FIRST_WORD: Duration = Duration::from_secs(300);
const CONNECT: Duration = Duration::from_secs(10);
/// The longest line of an answer, and the longest answer. Both are far more
/// than a real one, so nothing can fill the memory.
const LINE: u64 = 1 << 20;
const ANSWER: u64 = 16 << 20;

/// Requests to this computer never go through a proxy.
fn agent(here: bool) -> &'static Agent {
    static HERE: OnceLock<Agent> = OnceLock::new();
    static OUT: OnceLock<Agent> = OnceLock::new();
    let agent = if here { &HERE } else { &OUT };
    agent.get_or_init(|| {
        let config = Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .https_only(!here)
            .user_agent("Grace")
            .timeout_connect(Some(CONNECT))
            .timeout_recv_response(Some(FIRST_WORD))
            .timeout_per_read(Some(FIRST_WORD))
            .tls_config(tls());
        let config = match here {
            true => config.proxy(None),
            false => config,
        };
        config.build().into()
    })
}

/// The system's own encryption and its list of trusted certificates.
#[cfg(not(target_os = "linux"))]
fn tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::NativeTls)
        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
        .build()
}

/// Built in on Linux, so nothing in Grace needs an OpenSSL that may be missing.
///
/// `ring` has no post-quantum key exchange yet, which rustls marks as
/// deprecated. Its usual encryption is sound, and the alternative, `aws-lc-rs`,
/// is a new dependency.
#[cfg(target_os = "linux")]
#[allow(deprecated)]
fn tls() -> ureq::tls::TlsConfig {
    // Fails only when it's set already.
    let _ = rustls::crypto::ring::default_provider().install_default();
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .build()
}

pub fn get(address: &str, headers: &[(&str, &str)]) -> Result<Value, Trouble> {
    let mut request = agent(is_here(address)).get(address);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    json(answered(request.call())?)
}

pub fn post(
    address: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> Result<Response<Body>, Trouble> {
    let mut request = agent(is_here(address))
        .post(address)
        .header("content-type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    answered(request.send(body))
}

pub fn json(answer: Response<Body>) -> Result<Value, Trouble> {
    let reader = answer.into_body().into_reader().take(ANSWER);
    serde_json::from_reader(reader).map_err(|_| Trouble::Other(String::new()))
}

fn answered(sent: Result<Response<Body>, ureq::Error>) -> Result<Response<Body>, Trouble> {
    let answer = sent.map_err(|err| match err {
        ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => {
            Trouble::NoConnection
        }
        ureq::Error::Timeout(_) => Trouble::TookTooLong,
        // Anything else that goes wrong on the way.
        _ => Trouble::NoConnection,
    })?;
    let status = answer.status().as_u16();
    if status == 200 {
        return Ok(answer);
    }
    let mut text = String::new();
    let _ = answer
        .into_body()
        .into_reader()
        .take(64 << 10)
        .read_to_string(&mut text);
    Err(refused(status, &said(&text)))
}

/// What a provider says went wrong, on one short line without secrets.
fn said(text: &str) -> String {
    let error = serde_json::from_str::<Value>(text).unwrap_or_default();
    // Google wraps its answer in a list.
    let error = error.get(0).unwrap_or(&error);
    let said = error["error"]["message"]
        .as_str()
        .or_else(|| error["error"].as_str())
        .unwrap_or_default();
    truncate_chars(&one_line(&Redactor::default().redact(said)), 200)
}

fn refused(status: u16, said: &str) -> Trouble {
    let lower = said.to_ascii_lowercase();
    let about = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    match status {
        401 | 403 => Trouble::WrongKey,
        // Google and others say 400 for a key they don't know.
        400 if about(&["api key", "api_key"]) => Trouble::WrongKey,
        402 | 429 => Trouble::Limit,
        400 if about(&["credit balance"]) => Trouble::Limit,
        404 => Trouble::NoModel,
        413 => Trouble::TooLong,
        400 if about(&[
            "context length",
            "context window",
            "too long",
            "too many tokens",
        ]) =>
        {
            Trouble::TooLong
        }
        _ => Trouble::Other(said.to_string()),
    }
}

/// An error that comes in the middle of an answer.
pub fn error_in(event: &Value) -> Option<Trouble> {
    let error = event.get("error").filter(|error| !error.is_null())?;
    let status = error["code"].as_u64().unwrap_or(500) as u16;
    Some(refused(
        status,
        &said(&serde_json::json!({ "error": error }).to_string()),
    ))
}

/// Goes through an answer line by line as it comes, until `line` says that's
/// all. Returns whether it did: if not, the answer was cut off.
pub fn lines(
    answer: Response<Body>,
    line: &mut dyn FnMut(&str) -> Result<bool, Trouble>,
) -> Result<bool, Trouble> {
    let mut reader = BufReader::new(answer.into_body().into_reader().take(ANSWER));
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match (&mut reader).take(LINE).read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => return Ok(false),
            Ok(_) => {}
        }
        if line(String::from_utf8_lossy(&buf).trim())? {
            return Ok(true);
        }
    }
}

/// The JSON in a server-sent event's line, for the two that send those.
pub fn event_in(line: &str) -> Option<Value> {
    serde_json::from_str(line.strip_prefix("data:")?.trim()).ok()
}
