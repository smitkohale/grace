//! The Windows uninstaller takes Grace's hook entries out with this CLI
//! (`app/src-tauri/windows/hooks.nsh`). It first makes sure the app is
//! closed: someone who cancels there keeps Grace, so their blocks must still
//! be on.

use std::fs;
use std::path::Path;

#[test]
fn the_uninstaller_asks_to_close_grace_before_taking_hooks_out() {
    let hooks = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app/src-tauri/windows/hooks.nsh"),
    )
    .unwrap();
    let line = |needle: &str| {
        hooks
            .lines()
            .position(|line| !line.trim_start().starts_with(';') && line.contains(needle))
            .unwrap_or_else(|| panic!("hooks.nsh has no {needle}"))
    };
    let check = line("!insertmacro CheckIfAppIsRunning");
    let remove = line("hook remove --all --yes");
    assert!(
        check < remove,
        "the running-app check comes after the hooks are taken out"
    );
}
