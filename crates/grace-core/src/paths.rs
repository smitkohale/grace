//! Where Grace and the tools it reads keep their files.
//!
//! Every location can be overridden with an environment variable, which keeps
//! tests away from the real home folder.

use std::path::{Path, PathBuf};

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// The home folder used for discovery: `$GRACE_DISCOVERY_HOME` (tests) or the OS home.
pub fn home_dir() -> Option<PathBuf> {
    env_path("GRACE_DISCOVERY_HOME").or_else(dirs::home_dir)
}

/// Whether a test gave Grace a home folder of its own. This computer's apps
/// aren't part of it, so she mustn't open them.
pub fn is_test_home() -> bool {
    env_path("GRACE_DISCOVERY_HOME").is_some()
}

/// Grace's own data folder: `$GRACE_HOME` or `~/.grace`.
pub fn grace_home() -> PathBuf {
    env_path("GRACE_HOME")
        .or_else(|| home_dir().map(|home| home.join(".grace")))
        .unwrap_or_else(|| PathBuf::from(".grace"))
}

/// Claude Code's folder: `$CLAUDE_CONFIG_DIR` or `~/.claude`.
pub fn claude_home() -> Option<PathBuf> {
    env_path("CLAUDE_CONFIG_DIR").or_else(|| home_dir().map(|home| home.join(".claude")))
}

/// Codex's folder: `$CODEX_HOME` or `~/.codex`.
pub fn codex_home() -> Option<PathBuf> {
    env_path("CODEX_HOME").or_else(|| home_dir().map(|home| home.join(".codex")))
}

/// Gemini CLI and Antigravity's folder: `~/.gemini`.
pub fn gemini_home() -> Option<PathBuf> {
    home_dir().map(|home| home.join(".gemini"))
}

/// claude-mem's folder: `$CLAUDE_MEM_DATA_DIR`, when `home` is the person's
/// own, or `.claude-mem` there.
pub fn claude_mem_home(home: &Path) -> PathBuf {
    let moved = env_path("CLAUDE_MEM_DATA_DIR");
    let own = !is_test_home() && home_dir().is_some_and(|own| own == home);
    moved
        .filter(|_| own)
        .unwrap_or_else(|| home.join(".claude-mem"))
}

const CREDENTIAL_FILES: &[&str] = &[
    "auth.json",
    ".credentials.json",
    "credentials.json",
    "oauth_creds.json",
    "google_accounts.json",
];

/// True for files Grace must never open (R8): tool logins and `.env` files.
pub fn is_credential_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    CREDENTIAL_FILES.contains(&name.as_str()) || name == ".env" || name.starts_with(".env.")
}

/// `path` written with forward slashes, without Windows' `\\?\` prefix.
pub fn forward_slashes(path: &str) -> String {
    path.trim_start_matches(r"\\?\").replace('\\', "/")
}

/// `path` relative to `folder`, with forward slashes, when it's `folder` ("")
/// or inside it. Paths that start with a drive letter ignore case, as
/// Windows does. Works on path text from any system.
pub fn relative_to(path: &str, folder: &str) -> Option<String> {
    let path = forward_slashes(path);
    let folder = forward_slashes(folder);
    let folder = folder.trim_end_matches('/');
    if folder.is_empty() {
        return None;
    }
    let windows = folder.as_bytes().get(1) == Some(&b':');
    let start = path.get(..folder.len())?;
    let same = match windows {
        true => start.eq_ignore_ascii_case(folder),
        false => start == folder,
    };
    match path.as_bytes().get(folder.len()) {
        _ if !same => None,
        None => Some(String::new()),
        Some(b'/') => Some(path[folder.len() + 1..].trim_end_matches('/').to_string()),
        Some(_) => None,
    }
}

/// `c:\Maple` as `C:\Maple`, the way Windows shows it. VS Code hands Codex
/// the small letter.
pub(crate) fn capital_drive(path: &str) -> String {
    let mut path = path.to_string();
    if path.as_bytes().get(1) == Some(&b':') {
        path[..1].make_ascii_uppercase();
    }
    path
}

/// One folder's spelling for comparing: `/` between folders, no trailing `/`,
/// and no case on Windows.
pub(crate) fn folder_key(path: &str) -> String {
    let path = path.replace('\\', "/");
    let path = path
        .strip_prefix("//?/")
        .unwrap_or(&path)
        .trim_end_matches('/');
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_credential_files() {
        for name in [
            "auth.json",
            ".credentials.json",
            "oauth_creds.json",
            ".env",
            ".env.local",
            "AUTH.JSON",
        ] {
            assert!(is_credential_file(Path::new(name)), "{name}");
        }
        for name in [
            "session.jsonl",
            "config.toml",
            "environment.md",
            "author.json",
        ] {
            assert!(!is_credential_file(Path::new(name)), "{name}");
        }
    }
}
