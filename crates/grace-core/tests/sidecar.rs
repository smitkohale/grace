//! The CLI copied to `~/.grace/bin`, where Grace's hook entries in Claude
//! Code's settings run it (M2 Task 7).

use grace_core::sidecar;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

const NAME: &str = if cfg!(windows) { "grace.exe" } else { "grace" };

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|file| file.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn sidecar_installs_once_and_updates_when_different() {
    let dir = tempfile::tempdir().unwrap();
    let grace_home = dir.path().join("grace home");
    let source = dir.path().join("build").join(NAME);
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, b"grace 0.2.0").unwrap();

    let installed = sidecar::install(&source, &grace_home).unwrap();
    assert_eq!(installed, sidecar::installed_cli(&grace_home));
    assert_eq!(installed, grace_home.join("bin").join(NAME));
    assert_eq!(fs::read(&installed).unwrap(), b"grace 0.2.0");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&installed).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111, "{mode:o}");
    }

    // The same bytes: the file is left as it is.
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&installed)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    assert_eq!(sidecar::install(&source, &grace_home).unwrap(), installed);
    assert_eq!(
        fs::metadata(&installed).unwrap().modified().unwrap(),
        long_ago
    );

    // Different bytes: replaced, with nothing left beside it.
    fs::write(&source, b"grace 0.2.1").unwrap();
    sidecar::install(&source, &grace_home).unwrap();
    assert_eq!(fs::read(&installed).unwrap(), b"grace 0.2.1");
    assert_eq!(names(&grace_home.join("bin")), [NAME]);
}

/// On Windows a running program can't be overwritten, only moved. A copy of
/// cmd.exe stands in for a grace that Claude Code is running.
#[cfg(windows)]
#[test]
fn a_running_copy_is_moved_aside() {
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir().unwrap();
    let grace_home = dir.path().join("grace home");
    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let cmd = Path::new(&system).join("System32").join("cmd.exe");
    let installed = sidecar::install(&cmd, &grace_home).unwrap();
    let mut running = Command::new(&installed)
        .args(["/d", "/k"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    let source = dir.path().join(NAME);
    fs::write(&source, b"grace 0.2.1").unwrap();
    let updated = sidecar::install(&source, &grace_home);
    running.kill().unwrap();
    running.wait().unwrap();
    assert_eq!(updated.unwrap(), installed);
    assert_eq!(fs::read(&installed).unwrap(), b"grace 0.2.1");

    // The old copy goes once nothing runs it.
    sidecar::install(&source, &grace_home).unwrap();
    assert_eq!(names(&grace_home.join("bin")), [NAME]);
}

/// The desktop app carries the CLI next to its own program (Tauri's sidecar).
#[test]
fn the_bundled_cli_is_found_next_to_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let app_name = if cfg!(windows) {
        "grace-app.exe"
    } else {
        "grace-app"
    };
    let app = dir.path().join("Grace & Co").join(app_name);
    fs::create_dir_all(app.parent().unwrap()).unwrap();
    fs::write(&app, b"app").unwrap();
    assert_eq!(sidecar::bundled(&app), None);

    fs::write(app.with_file_name(NAME), b"grace").unwrap();
    assert_eq!(sidecar::bundled(&app), Some(app.with_file_name(NAME)));
}

/// After the app updates, the copy Grace's hooks run is updated too; no copy
/// is made for someone who hasn't needed one yet.
#[test]
fn refresh_updates_only_a_copy_already_there() {
    let dir = tempfile::tempdir().unwrap();
    let grace_home = dir.path().join("grace home");
    let source = dir.path().join("build").join(NAME);
    fs::create_dir_all(source.parent().unwrap()).unwrap();
    fs::write(&source, b"grace 0.2.0").unwrap();

    assert_eq!(sidecar::refresh(&source, &grace_home).unwrap(), None);
    assert!(!grace_home.exists());

    let installed = sidecar::install(&source, &grace_home).unwrap();
    fs::write(&source, b"grace 0.2.1").unwrap();
    assert_eq!(
        sidecar::refresh(&source, &grace_home).unwrap(),
        Some(installed.clone())
    );
    assert_eq!(fs::read(&installed).unwrap(), b"grace 0.2.1");

    // Something took the copy away: the settings still name it.
    fs::remove_file(&installed).unwrap();
    assert_eq!(
        sidecar::refresh(&source, &grace_home).unwrap(),
        Some(installed.clone())
    );
    assert_eq!(fs::read(&installed).unwrap(), b"grace 0.2.1");
}
