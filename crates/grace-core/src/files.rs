//! Writing files safely, and reading the ones that a project brings. A project
//! can come from anyone, so a link in it never makes Grace write somewhere
//! else, or open a login (R8).

use crate::{paths, timefmt};
use anyhow::{Context, Result, bail};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Writes `bytes` to a new file beside `path` and renames that into place, so
/// nobody ever sees half a file. Nobody can read it who couldn't read the file
/// it replaces. A link at `path` is replaced, not followed.
pub(crate) fn save(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let before = fs::metadata(path).ok().filter(|_| cfg!(unix));
    let (temp, mut file) = new_beside(path, before.is_some())?;
    let saved = before
        .map_or(Ok(()), |before| file.set_permissions(before.permissions()))
        .and_then(|()| file.write_all(bytes));
    // Windows renames no file that's open.
    drop(file);
    let saved = saved.and_then(|()| fs::rename(&temp, path));
    if saved.is_err() {
        let _ = fs::remove_file(&temp);
    }
    saved
}

/// A new, empty file in the folder of `path`. It's never one that was there
/// already, nor a link.
fn new_beside(path: &Path, private: bool) -> std::io::Result<(PathBuf, File)> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    loop {
        let next = NEXT.fetch_add(1, Ordering::Relaxed);
        let (id, now) = (std::process::id(), timefmt::now_ms());
        let temp = path.with_file_name(format!(".grace-{id}-{now}-{next}.tmp"));
        match options.open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
}

/// A new folder that only the person can open. Fails when it's there already,
/// so nobody can have put it there.
#[cfg(unix)]
pub(crate) fn create_private_dir(folder: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(folder)
}

/// On Windows, a person's folder for temporary files is theirs alone.
#[cfg(not(unix))]
pub(crate) fn create_private_dir(folder: &Path) -> std::io::Result<()> {
    fs::create_dir(folder)
}

/// Makes `folder`, in Grace's own, and those above it that are missing. Only
/// the person can open the new ones.
pub(crate) fn create_own_dirs(folder: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(folder)
        .with_context(|| format!("couldn't create {}", folder.display()))
}

/// Grace's own folder, made when it's missing. On Windows, a person's folder
/// keeps others out of the ones in it.
pub(crate) fn own_home(folder: &Path) -> Result<()> {
    create_own_dirs(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let rights = fs::metadata(folder).map(|meta| meta.permissions().mode() & 0o777);
        if rights.is_ok_and(|rights| rights & 0o077 != 0) {
            // Some drives have no such rights. Grace works there all the same.
            let _ = fs::set_permissions(folder, fs::Permissions::from_mode(0o700));
        }
    }
    Ok(())
}

/// Where `path` really is, links followed. `None` when nothing is there.
/// Refuses a file that can hold a login.
pub(crate) fn real(path: &Path) -> Result<Option<PathBuf>> {
    let real = match fs::canonicalize(path) {
        Ok(real) => real,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(|| format!("couldn't read {}", path.display())),
    };
    refuse_login(path, &real)?;
    Ok(Some(real))
}

/// Refuses to write `path` where logins are kept, whether it's there already
/// or not.
pub(crate) fn check_place(path: &Path) -> Result<()> {
    if real(path)?.is_some() {
        return Ok(());
    }
    // The nearest folder that's there says where a new file goes.
    let folder = path.ancestors().skip(1).find_map(|folder| {
        let rest = path.strip_prefix(folder).ok()?;
        Some(fs::canonicalize(folder).ok()?.join(rest))
    });
    folder.map_or(Ok(()), |real| refuse_login(path, &real))
}

fn refuse_login(path: &Path, real: &Path) -> Result<()> {
    if paths::holds_a_login(&real.to_string_lossy()) {
        bail!(
            "{} leads to a file that can hold a login, so Grace leaves it alone. Put a file of its own there, then try again.",
            name(path)
        );
    }
    Ok(())
}

/// A file's bytes; `None` when there's no file.
pub(crate) fn bytes(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(real) = real(path)? else {
        return Ok(None);
    };
    let failed = || format!("couldn't read {}", path.display());
    // Reading something else, such as a pipe, could go on for ever.
    if !fs::metadata(&real).with_context(failed)?.is_file() {
        bail!("couldn't read {}: it isn't a file", path.display());
    }
    fs::read(&real).map(Some).with_context(failed)
}

/// A file's text; `None` when there's no file.
pub fn text(path: &Path) -> Result<Option<String>> {
    let Some(bytes) = bytes(path)? else {
        return Ok(None);
    };
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Some(text)),
        Err(_) => bail!(
            "{} isn't saved as UTF-8 text, so Grace left it as it is. Save it as UTF-8 in your editor, then try again. It's at {}.",
            name(path),
            path.display()
        ),
    }
}

/// What can be read of a file, for looking something up in it. `None` when
/// that's nothing.
pub(crate) fn readable(path: &Path) -> Option<String> {
    let bytes = bytes(path).ok().flatten()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The same, for a file that's in place and no larger than `max`.
pub(crate) fn readable_up_to(path: &Path, max: u64) -> Option<String> {
    let small = fs::symlink_metadata(path).is_ok_and(|one| one.is_file() && one.len() <= max);
    small.then(|| readable(path))?
}

/// The text of a file that instructs the AIs, such as AGENTS.md, for showing
/// or changing it; `None` when there's none. It can be a link, as long as that
/// stays in the project's repository.
pub fn instructions(project: &Path, file: &str) -> Result<Option<String>> {
    match inside(project, file)? {
        true => text(&project.join(file)),
        false => Ok(None),
    }
}

/// Whether `file` is there. Refuses one that leads out of the project's
/// repository, or to a login.
pub(crate) fn inside(project: &Path, file: &str) -> Result<bool> {
    let Some(real) = real(&project.join(file))? else {
        return Ok(false);
    };
    let project = fs::canonicalize(project)
        .with_context(|| format!("couldn't read {}", project.display()))?;
    if !real.starts_with(repository(&project)) {
        bail!(
            "{file} leads to a file outside this project, so Grace leaves it alone. Put a copy of that file in the project instead, then try again."
        );
    }
    Ok(true)
}

/// The top folder of the repository that `folder` is in, or `folder` itself.
pub(crate) fn repository(folder: &Path) -> &Path {
    let top = folder.ancestors().find(|one| one.join(".git").exists());
    top.unwrap_or(folder)
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn a_saved_file_stays_as_private_as_it_was() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, "before").unwrap();
        for mode in [0o600, 0o640, 0o755, 0o444] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            save(&path, b"after").unwrap();
            let now = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(now & 0o777, mode);
        }
        assert_eq!(fs::read(&path).unwrap(), b"after");
    }

    #[test]
    fn a_private_folder_is_always_a_new_one() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("one");
        create_private_dir(&folder).unwrap();
        assert!(create_private_dir(&folder).is_err());
    }
}
