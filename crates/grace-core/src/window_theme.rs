//! Whether the desktop app's window was last light or dark, in
//! `~/.grace/window-theme`. The app paints its next window that way from the
//! first frame: the web view takes a second to start, and the system's theme
//! can't be read before there's a window.

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

fn note(grace_home: &Path) -> PathBuf {
    grace_home.join("window-theme")
}

/// True when the window was last dark, false when it was light. `None` before
/// the first window, or when the note can't be read.
pub fn was_dark(grace_home: &Path) -> Option<bool> {
    match fs::read_to_string(note(grace_home)).ok()?.trim() {
        "dark" => Some(true),
        "light" => Some(false),
        _ => None,
    }
}

/// Remembers the window's theme for the next start.
pub fn remember(grace_home: &Path, dark: bool) -> Result<()> {
    if was_dark(grace_home) == Some(dark) {
        return Ok(());
    }
    fs::create_dir_all(grace_home)
        .with_context(|| format!("couldn't create {}", grace_home.display()))?;
    let note = note(grace_home);
    fs::write(&note, if dark { "dark" } else { "light" })
        .with_context(|| format!("couldn't write {}", note.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_remembered_before_the_first_window() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(was_dark(home.path()), None);
    }

    #[test]
    fn remembers_the_last_theme() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("new home");
        remember(&home, true).unwrap();
        assert_eq!(was_dark(&home), Some(true));
        remember(&home, false).unwrap();
        assert_eq!(was_dark(&home), Some(false));
    }

    #[test]
    fn a_damaged_note_counts_as_none() {
        let home = tempfile::tempdir().unwrap();
        remember(home.path(), true).unwrap();
        let note = std::fs::read_dir(home.path()).unwrap().next().unwrap();
        std::fs::write(note.unwrap().path(), "purple").unwrap();
        assert_eq!(was_dark(home.path()), None);
    }
}
