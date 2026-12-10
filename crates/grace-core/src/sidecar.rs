//! Grace's CLI on disk, at `~/.grace/bin`, where Grace's hook entries in
//! Claude Code's settings run it. The desktop app carries the CLI and copies
//! it there, so the hooks keep working wherever the app is installed and
//! after it updates.

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const NAME: &str = if cfg!(windows) { "grace.exe" } else { "grace" };

/// `~/.grace/bin/grace` (`grace.exe` on Windows).
pub fn installed_cli(grace_home: &Path) -> PathBuf {
    grace_home.join("bin").join(NAME)
}

/// The CLI the desktop app carries next to its own program, `app_exe`
/// (Tauri's sidecar), when it's there.
pub fn bundled(app_exe: &Path) -> Option<PathBuf> {
    let cli = app_exe.with_file_name(NAME);
    cli.is_file().then_some(cli)
}

/// Updates [`installed_cli`] from `source` when a copy is there already, as
/// after the app updates, and returns where it is. `None` when there's no
/// copy: Grace makes one the first time a hook needs it.
pub fn refresh(source: &Path, grace_home: &Path) -> Result<Option<PathBuf>> {
    if !installed_cli(grace_home).is_file() {
        return Ok(None);
    }
    install(source, grace_home).map(Some)
}

/// Copies `source` to [`installed_cli`] when that's missing or different,
/// and returns where it is. The copy is written under another name and then
/// renamed into place, so a hook starting meanwhile runs the old copy or the
/// new one, never half of one. On Windows a running program can't be
/// replaced, only moved, so the old copy is moved aside first; a later
/// install removes it once nothing runs it.
pub fn install(source: &Path, grace_home: &Path) -> Result<PathBuf> {
    let target = installed_cli(grace_home);
    let bin = grace_home.join("bin");
    fs::create_dir_all(&bin).with_context(|| format!("couldn't create {}", bin.display()))?;
    clear_leftovers(&bin);
    if same_bytes(source, &target)? {
        return Ok(target);
    }
    let stamp = format!("{}-{}", std::process::id(), crate::timefmt::now_ms());
    let fresh = bin.join(format!("grace.new-{stamp}.tmp"));
    let copied = fs::copy(source, &fresh)
        .map(|_| ())
        .and_then(|()| executable(&fresh));
    if let Err(err) = copied {
        let _ = fs::remove_file(&fresh);
        return Err(err)
            .with_context(|| format!("couldn't copy {} to {}", source.display(), bin.display()));
    }
    if cfg!(windows) && target.exists() {
        let aside = bin.join(format!("grace.old-{stamp}.exe"));
        if let Err(err) = fs::rename(&target, &aside) {
            let _ = fs::remove_file(&fresh);
            return Err(err).with_context(|| format!("couldn't move {} aside", target.display()));
        }
    }
    if let Err(err) = fs::rename(&fresh, &target) {
        let _ = fs::remove_file(&fresh);
        return Err(err).with_context(|| format!("couldn't put {} in place", target.display()));
    }
    clear_leftovers(&bin);
    Ok(target)
}

fn same_bytes(source: &Path, target: &Path) -> Result<bool> {
    let size = fs::metadata(source)
        .with_context(|| format!("couldn't read {}", source.display()))?
        .len();
    if !fs::metadata(target).is_ok_and(|meta| meta.len() == size) {
        return Ok(false);
    }
    let source = fs::read(source).with_context(|| format!("couldn't read {}", source.display()))?;
    Ok(fs::read(target).is_ok_and(|target| target == source))
}

#[cfg(unix)]
fn executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn executable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

/// Removes old copies, and copies an install left half-written over an hour
/// ago. A copy still running stays until a later install.
fn clear_leftovers(bin: &Path) {
    let Ok(found) = fs::read_dir(bin) else {
        return;
    };
    let hour_ago = SystemTime::now() - Duration::from_secs(3600);
    for file in found.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        let stale = name.starts_with("grace.new-")
            && file
                .metadata()
                .and_then(|meta| meta.modified())
                .is_ok_and(|modified| modified < hour_ago);
        if name.starts_with("grace.old-") || stale {
            let _ = fs::remove_file(file.path());
        }
    }
}
