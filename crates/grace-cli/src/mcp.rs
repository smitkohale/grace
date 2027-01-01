//! `grace mcp`: Claude Code and Codex start it with a chat and talk to it over
//! stdin and stdout. What they can ask is in `grace_core::mcp`.

use crate::hook;
use anyhow::{Context, Result};
use grace_core::discover::DiscoveryEnv;
use grace_core::mcp::Server;
use std::env;
use std::ffi::OsStr;
use std::io::{self, BufRead, Write};
use std::path::PathBuf;

/// Answers until the AI closes stdin.
pub fn serve(ai: &str) -> Result<()> {
    let ai = hook::ai(OsStr::new(ai)).context("Name the AI: claude-code, codex or antigravity.")?;
    let set = |name: &str| env::var_os(name).filter(|value| !value.is_empty());
    let folder = match set("CLAUDE_PROJECT_DIR") {
        Some(folder) => PathBuf::from(folder),
        None => env::current_dir()?,
    };
    let server = Server {
        env: DiscoveryEnv::from_system(),
        ai,
        folder,
        session_id: set("CLAUDE_CODE_SESSION_ID").and_then(|id| id.into_string().ok()),
    };
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? > 0 {
        if let Some(answer) = server.answer(&String::from_utf8_lossy(&line)) {
            writeln!(output, "{answer}")?;
            output.flush()?;
        }
        line.clear();
    }
    Ok(())
}
