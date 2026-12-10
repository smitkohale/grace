//! Starting other programs. Grace's desktop app has no console, so on
//! Windows each console program it starts (git, Grace's own CLI) would
//! flash a console window unless asked not to.

use std::ffi::OsStr;
use std::process::Command;

/// A command for `program` that opens no console window.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    hide_console_window(&mut command);
    command
}

#[cfg(windows)]
fn hide_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console_window(_command: &mut Command) {}
