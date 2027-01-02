//! Starting other programs. Grace's desktop app has no console, so on
//! Windows each console program it starts (git, Grace's own CLI) would
//! flash a console window unless asked not to.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};

/// A command for `program` that opens no console window.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    hide_console_window(&mut command);
    command
}

/// Git, to run in `folder`. `None` when neither it nor a folder above it is a
/// repository, so git is never started only to say so: on a Mac without
/// Apple's developer tools, that opens a window offering to install them.
///
/// The repository can come from anyone, so git runs no hook or file watcher
/// that its settings name, changes nothing on the side and downloads nothing.
pub fn git(folder: &Path) -> Option<Command> {
    let full = folder.canonicalize().ok()?;
    if !full.ancestors().any(|dir| dir.join(".git").exists()) {
        return None;
    }
    let mut git = command("git");
    git.arg("-C")
        .arg(folder)
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "core.hooksPath=/dev/null"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    Some(git)
}

#[cfg(windows)]
fn hide_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console_window(_command: &mut Command) {}
