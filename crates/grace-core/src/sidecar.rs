//! Grace's CLI on disk, at `~/.grace/bin`, where Grace's hook entries in
//! the AIs' settings run it. The desktop app carries the CLI and copies
//! it there, so the hooks keep working wherever the app is installed and
//! after it updates.

use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const NAME: &str = if cfg!(windows) { "grace.exe" } else { "grace" };

type Rename<'r> = &'r dyn Fn(&Path, &Path) -> std::io::Result<()>;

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

/// Updates [`installed_cli`] from `source`, as after the app updates, and
/// returns where it is. A copy that went missing comes back. `None` when there
/// never was one: Grace makes it, and its folder, the first time a hook needs
/// it.
pub fn refresh(source: &Path, grace_home: &Path) -> Result<Option<PathBuf>> {
    if !grace_home.join("bin").is_dir() {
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
    let aside =
        (cfg!(windows) && target.exists()).then(|| bin.join(format!("grace.old-{stamp}.exe")));
    if let Err(err) = swap(&fresh, &target, aside.as_deref(), &|from, to| {
        fs::rename(from, to)
    }) {
        let _ = fs::remove_file(&fresh);
        return Err(err);
    }
    clear_leftovers(&bin);
    Ok(target)
}

/// Puts `fresh` in `target`'s place, with the one there moved `aside` first,
/// and back again when that fails: the hooks need one to run.
fn swap(fresh: &Path, target: &Path, aside: Option<&Path>, rename: Rename) -> Result<()> {
    if let Some(aside) = aside {
        patiently(|| rename(target, aside))
            .with_context(|| format!("couldn't move {} aside", target.display()))?;
    }
    let placed = patiently(|| rename(fresh, target));
    if let (Err(_), Some(aside)) = (&placed, aside) {
        let _ = patiently(|| rename(aside, target));
    }
    placed.with_context(|| format!("couldn't put {} in place", target.display()))
}

/// Tries a few times within a second: on Windows, a virus scanner can have a
/// new file open for a moment.
fn patiently(act: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
    for wait in [50, 150, 300] {
        if act().is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
    act()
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::io::ErrorKind;

    /// A swap in which putting the new copy in place fails `times` times, as
    /// when a virus scanner has it open: what it says, and what's there after.
    fn swapped(times: u32) -> (Result<()>, Option<Vec<u8>>) {
        let dir = tempfile::tempdir().unwrap();
        let [fresh, target, aside] = ["new", "grace", "old"].map(|name| dir.path().join(name));
        fs::write(&fresh, "new").unwrap();
        fs::write(&target, "old").unwrap();
        let left = Cell::new(times);
        let done = swap(&fresh, &target, Some(&aside), &|from, to| {
            if from == fresh && left.get() > 0 {
                left.set(left.get() - 1);
                return Err(ErrorKind::PermissionDenied.into());
            }
            fs::rename(from, to)
        });
        (done, fs::read(&target).ok())
    }

    #[test]
    fn a_swap_tries_again_and_else_keeps_the_old_copy() {
        let (done, there) = swapped(2);
        assert!(done.is_ok());
        assert_eq!(there.unwrap(), b"new");
        let (done, there) = swapped(u32::MAX);
        assert!(done.is_err());
        assert_eq!(there.expect("the old copy is back"), b"old");
    }
}
