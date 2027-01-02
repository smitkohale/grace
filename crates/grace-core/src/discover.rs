//! Read-only discovery of the AI tools on this machine (`grace doctor` and the
//! "Find your tools" step). It reads session files' first lines and runs
//! `--version` on known executables. It never opens credential files (R8).

use crate::adapters::{Adapter, Antigravity, ClaudeCode, Codex};
use crate::config::Config;
use crate::process;
use crate::{ToolId, listed, open_in, paths};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

/// One tool's status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ToolStatus {
    pub tool: ToolId,
    pub name: String,
    pub found: bool,
    pub version: Option<String>,
    /// The folder Grace reads (or will read) for this tool.
    pub data_dir: Option<String>,
    pub sessions: Option<u64>,
    pub executable: Option<String>,
    /// Whether this version of Grace can read the tool's sessions.
    pub readable_now: bool,
    /// Sessions that the tool has compressed, which Grace can't read yet.
    pub compressed: usize,
    /// Short plain-language facts for the CLI.
    pub notes: Vec<String>,
}

/// A tool whose sessions Grace can read, if the person lets her.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Reader {
    pub tool: ToolId,
    pub name: String,
    /// It's on this computer.
    pub found: bool,
    /// Where its sessions are.
    pub folder: String,
    /// Grace reads them.
    pub on: bool,
    /// It's here, and the person hasn't said yet whether Grace may.
    pub offer: bool,
    /// Sessions that the tool has compressed, which Grace can't read yet.
    pub compressed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DoctorReport {
    pub grace_home: String,
    pub grace_home_exists: bool,
    pub tools: Vec<ToolStatus>,
}

/// Where to look. Built from the real system, or by hand in tests.
#[derive(Debug, Clone)]
pub struct DiscoveryEnv {
    pub home: PathBuf,
    pub grace_home: PathBuf,
    pub path_dirs: Vec<PathBuf>,
    pub local_app_data: Option<PathBuf>,
    pub claude_home: PathBuf,
    pub codex_home: PathBuf,
    pub gemini_home: PathBuf,
    pub ollama_addr: SocketAddr,
    /// Whether an app opens links that start with this. In tests, only those
    /// they name, so no test opens an app.
    pub opens_links: fn(&str) -> bool,
}

impl DiscoveryEnv {
    pub fn from_system() -> Self {
        let home = paths::home_dir().unwrap_or_default();
        Self {
            grace_home: paths::grace_home(),
            path_dirs: std::env::var_os("PATH")
                .map(|path| std::env::split_paths(&path).collect())
                .unwrap_or_default(),
            local_app_data: std::env::var_os("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
                .or_else(dirs::data_local_dir),
            claude_home: paths::claude_home().unwrap_or_else(|| home.join(".claude")),
            codex_home: paths::codex_home().unwrap_or_else(|| home.join(".codex")),
            gemini_home: paths::gemini_home().unwrap_or_else(|| home.join(".gemini")),
            ollama_addr: std::env::var("GRACE_OLLAMA_ADDR")
                .ok()
                .and_then(|addr| addr.parse().ok())
                .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 11434))),
            opens_links: open_in::handles,
            home,
        }
    }

    /// The Claude Code adapter for this environment.
    pub fn claude_code(&self) -> ClaudeCode {
        ClaudeCode::new(self.claude_home.join("projects"))
    }

    /// The Codex adapter for this environment.
    pub fn codex(&self) -> Codex {
        Codex::new(self.codex_home.clone())
    }

    /// The Antigravity adapter for this environment.
    pub fn antigravity(&self) -> Antigravity {
        Antigravity::new(self.gemini_home.clone())
    }

    pub(crate) fn find_executable(&self, name: &str) -> Option<PathBuf> {
        let names: Vec<String> = if cfg!(windows) {
            vec![format!("{name}.exe"), format!("{name}.cmd")]
        } else {
            vec![name.to_string()]
        };
        self.path_dirs
            .iter()
            .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
            .find(|path| path.is_file())
    }

    /// A path under `%LOCALAPPDATA%` (Windows), if it exists.
    pub(crate) fn local(&self, parts: &[&str]) -> Option<PathBuf> {
        let mut path = self.local_app_data.clone()?;
        for part in parts {
            path.push(part);
        }
        path.exists().then_some(path)
    }
}

/// Checks every tool. Read-only and quick (a few seconds at most).
pub fn doctor(env: &DiscoveryEnv) -> DoctorReport {
    DoctorReport {
        grace_home: env.grace_home.display().to_string(),
        grace_home_exists: env.grace_home.exists(),
        tools: vec![
            claude_code(env),
            codex(env),
            antigravity(env),
            ollama(env),
            cursor(env),
        ],
    }
}

/// The tools that Grace's own switches for blocks and notes cover, and whose
/// sessions she reads on this computer. Antigravity's hooks have a switch of
/// their own (`antigravity_settings`).
pub fn reads(env: &DiscoveryEnv, config: &Config) -> Vec<ToolId> {
    let mut tools = vec![ToolId::ClaudeCode, ToolId::Codex];
    tools.retain(|tool| config.tool_enabled(*tool) && is_here(*tool, env));
    tools
}

/// The tools whose sessions Grace can read. Quicker than [`doctor`]: it runs
/// nothing and opens no session.
pub fn readers(env: &DiscoveryEnv, config: &Config) -> Vec<Reader> {
    let reader = |tool: ToolId, folder: &Path, compressed: usize| {
        let (found, on) = (is_here(tool, env), config.tool_enabled(tool));
        let decided = config.tools.contains_key(tool.as_str());
        Reader {
            tool,
            name: tool.display_name().to_string(),
            found,
            folder: folder.display().to_string(),
            on,
            offer: found && !on && !decided,
            compressed,
        }
    };
    let compressed = env.codex().discover().compressed.len();
    vec![
        reader(ToolId::ClaudeCode, env.claude_code().root(), 0),
        reader(ToolId::Codex, &env.codex_home.join("sessions"), compressed),
        reader(ToolId::Antigravity, Path::new(&antigravity_folders(env)), 0),
    ]
}

/// Whether a tool that Grace can read is on this computer: its sessions, its
/// command, or its extension for VS Code.
fn is_here(tool: ToolId, env: &DiscoveryEnv) -> bool {
    match tool {
        ToolId::ClaudeCode => {
            env.claude_code().root().is_dir() || env.find_executable("claude").is_some()
        }
        ToolId::Codex => {
            env.codex_home.join("sessions").is_dir()
                || env.find_executable("codex").is_some()
                || vscode_extension(env, "openai.chatgpt-").is_some()
        }
        ToolId::Antigravity => {
            !env.antigravity().products().is_empty() || antigravity_cli(env).is_some()
        }
        _ => false,
    }
}

fn antigravity_cli(env: &DiscoveryEnv) -> Option<PathBuf> {
    env.find_executable("agy")
        .or_else(|| env.local(&["agy", "bin", "agy.exe"]))
}

/// Where Antigravity's chats are. Each of its products has its own folder, and
/// the app's stands for them while there's none.
fn antigravity_folders(env: &DiscoveryEnv) -> String {
    let mut folders = env.antigravity().products();
    // One that isn't used has nothing in it.
    folders.retain(|folder| {
        folder
            .read_dir()
            .is_ok_and(|mut inside| inside.next().is_some())
    });
    if folders.is_empty() {
        folders.push(env.gemini_home.join("antigravity"));
    }
    let folders = folders.iter().map(|folder| folder.display().to_string());
    folders.collect::<Vec<_>>().join(", ")
}

fn status(tool: ToolId) -> ToolStatus {
    ToolStatus {
        tool,
        name: tool.display_name().to_string(),
        found: false,
        version: None,
        data_dir: None,
        sessions: None,
        executable: None,
        readable_now: matches!(
            tool,
            ToolId::ClaudeCode | ToolId::Codex | ToolId::Antigravity
        ),
        compressed: 0,
        notes: Vec::new(),
    }
}

fn claude_code(env: &DiscoveryEnv) -> ToolStatus {
    let mut s = status(ToolId::ClaudeCode);
    let adapter = env.claude_code();
    let dir = adapter.root().to_path_buf();
    s.data_dir = Some(dir.display().to_string());
    let exe = env.find_executable("claude");
    s.executable = exe.as_ref().map(|p| p.display().to_string());
    let sessions = adapter.discover().sessions;
    s.found = is_here(ToolId::ClaudeCode, env);
    if s.found {
        s.sessions = Some(sessions.len() as u64);
    }
    if let Some(newest) = sessions.first() {
        let lines = first_json_lines(&newest.path, 256 * 1024);
        s.version = lines.iter().find_map(|line| str_field(line, "version"));
        if lines
            .iter()
            .any(|line| str_field(line, "entrypoint").as_deref() == Some("claude-desktop"))
        {
            s.notes
                .push("Your chats come from the Claude desktop app.".into());
        }
    }
    if s.found && exe.is_none() {
        s.notes.push(
            "The `claude` command isn't installed. That's fine: Grace reads your chats from their files."
                .into(),
        );
    }
    s
}

fn codex(env: &DiscoveryEnv) -> ToolStatus {
    let mut s = status(ToolId::Codex);
    let dir = env.codex_home.join("sessions");
    s.data_dir = Some(dir.display().to_string());
    let exe = env.find_executable("codex");
    s.executable = exe.as_ref().map(|p| p.display().to_string());
    let extension = vscode_extension(env, "openai.chatgpt-");
    let adapter = env.codex();
    let mut chats = adapter.discover();
    chats
        .sessions
        .retain(|session| adapter.wanted(session).unwrap_or(false));
    s.found = is_here(ToolId::Codex, env);
    if s.found {
        s.sessions = Some(chats.sessions.len() as u64);
    }
    s.version = chats
        .sessions
        .first()
        .and_then(|newest| adapter.version(newest));
    if extension.is_some() {
        s.notes
            .push("Found the Codex extension for VS Code.".into());
    }
    s.compressed = chats.compressed.len();
    match s.compressed {
        0 => {}
        1 => s
            .notes
            .push("1 chat is compressed, and Grace can't read that yet.".into()),
        n => s.notes.push(format!(
            "{n} chats are compressed, and Grace can't read those yet."
        )),
    }
    s
}

fn antigravity(env: &DiscoveryEnv) -> ToolStatus {
    let mut s = status(ToolId::Antigravity);
    s.data_dir = Some(antigravity_folders(env));
    let exe = antigravity_cli(env);
    let app = env
        .local(&["Programs", "Antigravity", "Antigravity.exe"])
        .or_else(|| Some(PathBuf::from("/Applications/Antigravity.app")).filter(|p| p.exists()));
    s.executable = exe.as_ref().map(|p| p.display().to_string());
    s.found = is_here(ToolId::Antigravity, env) || app.is_some();
    // The CLI's own. The chats don't say which version wrote them.
    s.version = exe.as_deref().and_then(command_version);
    if s.found {
        s.sessions = Some(env.antigravity().discover().sessions.len() as u64);
    }
    let has = |name: &str| env.gemini_home.join(name).is_dir();
    let mut parts = Vec::new();
    for (part, here) in [
        ("app", app.is_some() || has("antigravity")),
        ("CLI", exe.is_some() || has("antigravity-cli")),
        ("IDE", has("antigravity-ide")),
    ] {
        parts.extend(here.then_some(part));
    }
    if !parts.is_empty() {
        s.notes
            .push(format!("Found Antigravity's {}.", listed(&parts)));
    }
    s
}

fn ollama(env: &DiscoveryEnv) -> ToolStatus {
    let mut s = status(ToolId::Ollama);
    s.data_dir = Some(env.home.join(".ollama").display().to_string());
    let exe = env
        .find_executable("ollama")
        .or_else(|| env.local(&["Programs", "Ollama", "ollama.exe"]))
        .or_else(|| Some(PathBuf::from("/Applications/Ollama.app")).filter(|p| p.exists()));
    s.executable = exe.as_ref().map(|p| p.display().to_string());
    let api_version = ollama_version(env.ollama_addr);
    s.found = exe.is_some() || api_version.is_some();
    match &api_version {
        Some(_) => s.notes.push(format!("Running at {}.", env.ollama_addr)),
        None if s.found => s.notes.push("Installed, but not running right now.".into()),
        None => {}
    }
    s.version = api_version;
    s
}

fn cursor(env: &DiscoveryEnv) -> ToolStatus {
    let mut s = status(ToolId::Cursor);
    let dir = env.home.join(".cursor");
    s.data_dir = Some(dir.display().to_string());
    let exe = env
        .find_executable("cursor")
        .or_else(|| env.local(&["Programs", "cursor", "Cursor.exe"]))
        .or_else(|| Some(PathBuf::from("/Applications/Cursor.app")).filter(|p| p.exists()));
    s.executable = exe.as_ref().map(|p| p.display().to_string());
    s.found = dir.is_dir() || exe.is_some();
    s
}

pub(crate) fn vscode_extension(env: &DiscoveryEnv, prefix: &str) -> Option<PathBuf> {
    let dir = env.home.join(".vscode").join("extensions");
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|entry| entry.file_name().to_string_lossy().starts_with(prefix))
        .map(|entry| entry.path())
}

/// Parses the complete JSON lines within the first `max_bytes` of a file.
fn first_json_lines(path: &Path, max_bytes: u64) -> Vec<Value> {
    if paths::is_credential_file(path) {
        return Vec::new();
    }
    let Ok(file) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let mut bytes = Vec::new();
    if file.take(max_bytes).read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let complete = text.rfind('\n').map_or("", |end| &text[..end]);
    complete
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line.trim()).ok())
        .collect()
}

fn str_field(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(String::from)
}

static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\d+\.\d+(?:\.\d+)?(?:[-+][0-9A-Za-z.-]+)?").expect("version pattern is valid")
});

/// Runs `<exe> --version` with a 4-second limit (`agy` takes about 2.3 s).
/// Only real executables, never shell scripts.
fn command_version(exe: &Path) -> Option<String> {
    let is_binary = if cfg!(windows) {
        exe.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    } else {
        true
    };
    if !is_binary {
        return None;
    }
    let mut child = process::command(exe)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut output = String::new();
    child.stdout.take()?.read_to_string(&mut output).ok()?;
    VERSION.find(&output).map(|m| m.as_str().to_string())
}

/// Asks a local Ollama for its version (`GET /api/version`), with short timeouts.
fn ollama_version(addr: SocketAddr) -> Option<String> {
    if !addr.ip().is_loopback() {
        return None;
    }
    let timeout = Duration::from_millis(700);
    let mut stream = TcpStream::connect_timeout(&addr, timeout).ok()?;
    stream.set_read_timeout(Some(timeout)).ok()?;
    stream.set_write_timeout(Some(timeout)).ok()?;
    write!(
        stream,
        "GET /api/version HTTP/1.0\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut response = String::new();
    stream.take(64 * 1024).read_to_string(&mut response).ok()?;
    let body = response.split("\r\n\r\n").nth(1)?;
    let json: Value = serde_json::from_str(body.trim()).ok()?;
    json["version"].as_str().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_versions_from_command_output() {
        assert_eq!(
            VERSION.find("agy version 1.1.5\n").map(|m| m.as_str()),
            Some("1.1.5")
        );
        assert_eq!(
            VERSION
                .find("codex-cli 0.146.0-alpha.3")
                .map(|m| m.as_str()),
            Some("0.146.0-alpha.3")
        );
    }

    #[test]
    fn remote_ollama_is_never_contacted() {
        assert_eq!(
            ollama_version(SocketAddr::from(([192, 0, 2, 1], 11434))),
            None
        );
    }
}
