//! The hooks that Grace 0.3.0 put in Claude Code's settings, after an update
//! has brought its copy of the program up to date. The data is 0.3.0's own
//! (`tests/fixtures/grace-0.3.0`).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn hooks_from_0_3_0_keep_working_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_string_lossy().replace('\\', "/");
    let made_in = format!("/tmp/grace-0.3.0-fixture/{}", "x".repeat(95));
    let files =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/grace-0.3.0/files.json");
    let files = fs::read_to_string(files).unwrap();
    let files: BTreeMap<String, String> = serde_json::from_str(&files).unwrap();
    for (name, text) in files {
        let mut text = text.replace(&made_in, &root);
        if cfg!(windows) {
            text = text.replace(".grace/bin/grace\\\"", ".grace/bin/grace.exe\\\"");
        }
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let home = dir.path().join("Test User");
    let bin = home.join(".grace/bin");
    fs::create_dir_all(&bin).unwrap();
    let program = bin.join(if cfg!(windows) { "grace.exe" } else { "grace" });
    fs::copy(env!("CARGO_BIN_EXE_grace"), program).unwrap();

    for (project, refused) in [("Maple & Moss", 2), ("Tea Shop", 1)] {
        let project = home.join("Projects").join(project);
        let settings = project.join(".claude/settings.local.json");
        let before = fs::read(&settings).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_grace"))
            .args(["hook", "self-test", "--project"])
            .arg(&project)
            .env("GRACE_HOME", home.join(".grace"))
            .env("GRACE_DISCOVERY_HOME", &home)
            .env("CLAUDE_CONFIG_DIR", home.join(".claude"))
            .env("CODEX_HOME", home.join(".codex"))
            .output()
            .unwrap();
        let out = String::from_utf8_lossy(&output.stdout);
        let all = if refused == 1 {
            "1 of 1 block".to_string()
        } else {
            format!("{refused} of {refused} blocks")
        };
        assert!(output.status.success() && out.contains(&all), "{out}");
        assert_eq!(fs::read(&settings).unwrap(), before);
        if refused == 2 {
            assert!(out.contains("gets the note"), "{out}");
        }
    }
}
